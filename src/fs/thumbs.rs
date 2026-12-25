//! Pictures of files: the desktop's shared thumbnails when it has them, otherwise made with the
//! thumbnailers other programs install, in a sandbox, and kept in this program's own cache.

use std::collections::HashMap;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::desktop;
use super::mime::Cat;

/// Pictures bigger than this on disk aren't opened just to draw a tile.
const IMAGE_LIMIT: u64 = 60 << 20;
const SIDE: u32 = 512;

/// Whether a file could have a picture.
pub fn wants(cat: Cat, mime: &str, size: u64) -> bool {
    match cat {
        Cat::Image => size > 0 && size < 400 << 20,
        Cat::Video | Cat::Pdf | Cat::Font => size > 0,
        Cat::Folder | Cat::Code | Cat::Other => false,
        _ => size > 0 && thumbnailers().contains_key(mime),
    }
}

/// Image types the interface decodes by itself.
pub fn decodes(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/svg+xml" | "image/vnd.microsoft.icon" | "image/x-icon")
}

/// A picture file for `path`: itself, a cached thumbnail, or a new one. May take seconds; run
/// it on a worker thread.
pub fn source(path: &Path, mime: &str, cat: Cat, size: u64, modified: i64) -> Option<PathBuf> {
    if mime == "image/svg+xml" && size < 2 << 20 {
        return Some(path.to_path_buf());
    }
    if let Some(p) = shared(path, modified) {
        return Some(p);
    }
    if decodes(mime) && size < IMAGE_LIMIT {
        return Some(path.to_path_buf());
    }
    let dir = super::cache_home().join("strata-files/thumbnails");
    let id = super::hash::md5_hex(format!("{}\n{modified}\n{size}", super::path_to_uri(path)).as_bytes());
    let made = dir.join(format!("{id}.png"));
    if made.is_file() {
        return Some(made);
    }
    let failed = dir.join(format!("{id}.none"));
    if failed.exists() {
        return None;
    }
    fs::create_dir_all(&dir).ok()?;
    // The sandbox can write to this folder only, so a hostile file can't touch the cache.
    let work = dir.join(format!("work-{}-{id}", std::process::id()));
    fs::create_dir_all(&work).ok()?;
    let out = work.join("out.png");
    let ok = make(path, mime, cat, &work, &out) && is_png(&out) && fs::rename(&out, &made).is_ok();
    let _ = super::ops::remove(&work);
    if ok {
        return Some(made);
    }
    let _ = fs::File::create(failed);
    None
}

fn is_png(p: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 8];
    p.symlink_metadata().is_ok_and(|m| m.is_file()) && fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"\x89PNG\r\n\x1a\n"
}

/// The thumbnail other file managers already made, if it's newer than the file.
fn shared(path: &Path, modified: i64) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let id = super::hash::md5_hex(super::path_to_uri(path).as_bytes());
    let root = super::cache_home().join("thumbnails");
    ["x-large", "large", "xx-large"].iter().map(|s| root.join(s).join(format!("{id}.png"))).find(|p| p.metadata().is_ok_and(|m| m.mtime() >= modified && m.len() > 0))
}

struct Thumbnailer {
    exec: Vec<String>,
}

/// Reads which programs make thumbnails ahead of the first question about it, which comes from
/// the window's thread.
pub fn warm() {
    thumbnailers();
}

fn thumbnailers() -> &'static HashMap<String, Thumbnailer> {
    static T: OnceLock<HashMap<String, Thumbnailer>> = OnceLock::new();
    T.get_or_init(|| {
        let mut map = HashMap::new();
        for dir in super::data_dirs() {
            for item in fs::read_dir(dir.join("thumbnailers")).into_iter().flatten().flatten() {
                let Ok(text) = fs::read_to_string(item.path()) else { continue };
                const G: &str = "Thumbnailer Entry";
                let Some(exec) = desktop::value(&text, G, "Exec").map(desktop::split_exec) else { continue };
                if exec.first().is_none_or(|p| !desktop::runnable(p)) {
                    continue;
                }
                for m in desktop::value(&text, G, "MimeType").unwrap_or("").split(';').filter(|m| !m.is_empty()) {
                    map.entry(m.to_owned()).or_insert_with(|| Thumbnailer { exec: exec.clone() });
                }
            }
        }
        map
    })
}

fn make(path: &Path, mime: &str, cat: Cat, work: &Path, out: &Path) -> bool {
    let side = SIDE.to_string();
    if cat == Cat::Video && desktop::runnable("ffmpeg") {
        // A few seconds in, past black openings; from the start when it's shorter than that.
        for at in ["4", "0"] {
            let mut c = sandboxed("ffmpeg", path, work);
            c.args(["-v", "error", "-nostdin", "-threads", "2", "-ss", at, "-i"]).arg(path);
            c.args(["-map", "0:v:0", "-frames:v", "1", "-vf", &format!("scale={side}:{side}:force_original_aspect_ratio=decrease"), "-y"]).arg(out);
            if finished(c, Duration::from_secs(12)) && out.is_file() {
                return true;
            }
        }
        return false;
    }
    if mime == "application/pdf" && desktop::runnable("pdftoppm") {
        let mut c = sandboxed("pdftoppm", path, work);
        c.args(["-png", "-singlefile", "-f", "1", "-scale-to", &side]).arg(path).arg(out.with_extension(""));
        return finished(c, Duration::from_secs(12));
    }
    let Some(t) = thumbnailers().get(mime) else { return false };
    let mut c = sandboxed(&t.exec[0], path, work);
    for a in &t.exec[1..] {
        match a.as_str() {
            "%s" => c.arg(&side),
            "%i" => c.arg(path),
            "%u" => c.arg(super::path_to_uri(path)),
            "%o" => c.arg(out),
            other => c.arg(other.replace("%%", "%")),
        };
    }
    finished(c, Duration::from_secs(12))
}

/// `program` in a sandbox that sees the system read-only, one file, and `work`: no network, no
/// home folder. Runs it plainly where sandboxes aren't available, as other file managers do.
fn sandboxed(program: &str, file: &Path, work: &Path) -> Command {
    static WORKS: OnceLock<bool> = OnceLock::new();
    let works = *WORKS.get_or_init(|| {
        let mut c = Command::new("bwrap");
        c.args(["--ro-bind", "/", "/", "--unshare-all", "true"]);
        finished(c, Duration::from_secs(3))
    });
    if !works {
        return Command::new(program);
    }
    let mut c = Command::new("bwrap");
    c.args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--tmpfs", "/run", "--tmpfs"]).arg(super::home());
    c.arg("--ro-bind").arg(file).arg(file).arg("--bind").arg(work).arg(work);
    c.args(["--setenv", "HOME", "/tmp", "--unsetenv", "XDG_CACHE_HOME", "--unshare-all", "--die-with-parent", "--new-session", program]);
    c
}

/// Runs a command to its end, or kills it after `limit`.
fn finished(mut c: Command, limit: Duration) -> bool {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let Ok(mut child) = c.spawn() else { return false };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if start.elapsed() > limit => {
                unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                let _ = child.wait();
                return false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => return false,
        }
    }
}

/// Deletes this program's thumbnails that nothing has used for `days`.
pub fn prune(days: u64) {
    let Ok(read) = fs::read_dir(super::cache_home().join("strata-files/thumbnails")) else { return };
    for item in read.flatten() {
        let old = item.metadata().and_then(|m| m.accessed()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(days * 86_400)));
        if old {
            let _ = super::ops::remove(&item.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    #[test]
    fn pictures_stand_for_themselves() {
        let t = Temp::new();
        let p = t.file("a.png", "x");
        assert_eq!(source(&p, "image/png", Cat::Image, 1, 0), Some(p.clone()));
        assert!(wants(Cat::Image, "image/png", 1) && !wants(Cat::Image, "image/png", 0));
        assert!(!wants(Cat::Folder, "inode/directory", 0));
    }

    #[test]
    fn slow_tools_are_stopped() {
        let mut c = Command::new("sleep");
        c.arg("20");
        let t = Instant::now();
        assert!(!finished(c, Duration::from_millis(100)));
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
