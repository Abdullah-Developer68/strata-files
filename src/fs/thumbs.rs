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
/// Pictures smaller than this open as quickly as a reduced copy of them would.
const COPY_FROM: u64 = 300 << 10;
/// How large the pictures kept by this program are, along their longer side.
pub const SIDE: u32 = 512;
/// The most this program's own thumbnails take on disk. The ones used longest ago go first.
const ROOM: u64 = 400 << 20;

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

/// A picture file for `path`: itself, a cached thumbnail, or a new one. A large photo takes long
/// to open however small it's drawn, so a reduced copy is kept of it. May take seconds; run it on
/// a worker thread.
pub fn source(path: &Path, mime: &str, cat: Cat, size: u64, modified: i64) -> Option<PathBuf> {
    if mime == "image/svg+xml" && size < 2 << 20 {
        return Some(path.to_path_buf());
    }
    if let Some(p) = shared(path, modified) {
        return Some(p);
    }
    kept_in(&dir(), path, mime, cat, size, modified)
}

/// [`source`] for a picture that no other program has made smaller yet, with `dir` to keep it in.
fn kept_in(dir: &Path, path: &Path, mime: &str, cat: Cat, size: u64, modified: i64) -> Option<PathBuf> {
    let own = decodes(mime) && size < IMAGE_LIMIT;
    // The copies are pictures too, and looking at them mustn't make more.
    if own && (size < COPY_FROM || path.starts_with(dir)) {
        return Some(path.to_path_buf());
    }
    let id = super::hash::md5_hex(format!("{}\n{modified}\n{size}", super::path_to_uri(path)).as_bytes());
    let made = dir.join(format!("{id}.png"));
    if made.is_file() {
        return Some(made);
    }
    let small = dir.join(format!("{id}.jpg"));
    if own && small.is_file() {
        return Some(small);
    }
    // Anything in the way of a copy leaves the picture to stand for itself.
    let itself = || own.then(|| path.to_path_buf());
    let failed = dir.join(format!("{id}.none"));
    if failed.exists() {
        return itself();
    }
    // The sandbox can write to this folder only, so a hostile file can't touch the cache.
    let work = dir.join(format!("work-{}-{id}", std::process::id()));
    if private(dir).and_then(|()| private(&work)).is_err() {
        return itself();
    }
    let out = work.join("out.png");
    let kept = if own {
        let colours = if mime == "image/jpeg" { plain(path) } else { None };
        let quick = colours.filter(|_| make(path, mime, cat, &work, &out) && is_png(&out));
        let from = if quick.is_some() { &out } else { path };
        reduced(from, &quick.unwrap_or_default()).and_then(|(bytes, clear)| {
            let to = if clear { made } else { small };
            (fs::write(&out, bytes).is_ok() && fs::rename(&out, &to).is_ok()).then_some(to)
        })
    } else {
        (make(path, mime, cat, &work, &out) && is_png(&out) && fs::rename(&out, &made).is_ok()).then_some(made)
    };
    let _ = super::ops::remove(&work);
    if kept.is_none() {
        let _ = fs::File::create(failed);
    }
    kept.or_else(itself)
}

/// Where this program keeps the pictures it makes.
fn dir() -> PathBuf {
    super::cache_home().join("strata-files/thumbnails")
}

/// Whether `picture` is one of this program's own, which are [`SIDE`] pixels large unless what
/// they show is smaller.
pub fn is_kept(picture: &Path) -> bool {
    picture.starts_with(dir())
}

/// Makes a folder only this user can look into: it holds copies of their pictures.
fn private(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// Whether a JPEG can go through the desktop's own thumbnailer, which reads one in a third of the
/// time but is slower at those stored in passes. It also loses the colour profile, so the parts
/// of the file that hold it are returned for the copy, and there are none in most.
fn plain(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut head = Vec::new();
    fs::File::open(path).and_then(|f| f.take(4 << 20).read_to_end(&mut head)).ok()?;
    let (mut at, mut profile) = (2, Vec::new());
    while let [0xff, mark, a, b] = *head.get(at..at + 4)? {
        let end = at + 2 + u16::from_be_bytes([a, b]) as usize;
        let part = head.get(at + 4..end)?;
        match mark {
            // One brightness or three colours; four are for print.
            0xc0 => return part.get(5).is_some_and(|n| *n < 4).then_some(profile),
            0xc1..=0xc3 | 0xda => return None,
            0xe2 if part.starts_with(b"ICC_PROFILE\0") => {
                // The first of its pieces says what kind of colours it describes.
                if part.get(12) == Some(&1) && part.get(30..34) != Some(b"RGB ") {
                    return None;
                }
                profile.extend(&head[at..end]);
            }
            _ => {}
        }
        at = end;
    }
    None
}

/// A picture at [`SIDE`] pixels at most, as a file's bytes, and whether parts of it are clear. The
/// opaque ones are JPEGs, a tenth of the size, with `profile` put back in. `None` for one that
/// can't be read, and for one with colours beyond sRGB, which would be lost.
fn reduced(path: &Path, profile: &[u8]) -> Option<(Vec<u8>, bool)> {
    let image = rune::ImageCache::new(std::sync::Arc::new(|| {})).file_scaled(path, SIDE as f32, 1.0);
    image.wait().ok()?;
    if image.gamut() != rune::ColorGamut::Srgb {
        return None;
    }
    let (w, h, rgba) = image.pixels().to_rgba()?;
    if rgba.chunks_exact(4).any(|p| p[3] != 255) {
        return Some((rune::encode_png_rgba8(w, h, &rgba).ok()?, true));
    }
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut jpeg = rune::encode_jpeg_rgb8(w, h, &rgb, 90).ok()?;
    jpeg.splice(2..2, profile.iter().copied());
    Some((jpeg, false))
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
        // The first complete frame from there is much the quickest to reach, if there is one.
        for (frames, at) in [("nokey", "4"), ("default", "4"), ("default", "0")] {
            let mut c = sandboxed("ffmpeg", path, work);
            c.args(["-v", "error", "-nostdin", "-threads", "2", "-skip_frame", frames, "-ss", at, "-i"]).arg(path);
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
    ended(child.id(), limit);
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

/// Sleeps until a child process ends or `limit` passes. Returns at once where the kernel can't
/// tell, which is why [`finished`] looks for itself afterwards.
fn ended(pid: u32, limit: Duration) {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as i32;
    if fd < 0 {
        return;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut p, 1, limit.as_millis() as i32) };
}

/// Deletes this program's thumbnails that nothing has used for `days`, and those used longest
/// ago while the rest take more than [`ROOM`].
pub fn prune(days: u64) {
    use std::os::unix::fs::PermissionsExt;
    let dir = dir();
    // Versions before this one left it open to others.
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    tidy(&dir, Duration::from_secs(days * 86_400), ROOM);
}

fn tidy(dir: &Path, age: Duration, room: u64) {
    let Ok(read) = fs::read_dir(dir) else { return };
    let mut all: Vec<_> = read.flatten().filter_map(|i| i.metadata().ok().and_then(|m| Some((m.accessed().ok()?, m.len(), i.path())))).collect();
    all.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let mut kept = 0;
    for (used, size, path) in all {
        kept += size;
        if kept > room || used.elapsed().is_ok_and(|e| e > age) {
            let _ = super::ops::remove(&path);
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
    fn large_pictures_are_copied_once() {
        let t = Temp::new();
        let cache = t.dir("cache");
        // Noise, which doesn't compress to less than what's worth a copy.
        let noise = |n: usize| {
            let next = |x: &u64| Some(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
            std::iter::successors(Some(1), next).map(|x| (x >> 56) as u8).take(n).collect::<Vec<u8>>()
        };
        let (photo, drawing, junk) = (t.file("photo.jpg", ""), t.file("drawing.png", ""), t.file("junk.png", ""));
        fs::write(&photo, rune::encode_jpeg_rgb8(1200, 900, &noise(1200 * 900 * 3), 95).unwrap()).unwrap();
        fs::write(&drawing, rune::encode_png_rgba8(600, 900, &noise(600 * 900 * 4)).unwrap()).unwrap();
        fs::write(&junk, noise(400 << 10)).unwrap();
        let find = |p: &Path, mime: &str| kept_in(&cache, p, mime, Cat::Image, p.metadata().unwrap().len(), 1).unwrap();
        let size = |p: &Path| *rune::ImageCache::new(std::sync::Arc::new(|| {})).file_scaled(p, 4096.0, 1.0).wait().as_ref().unwrap();
        let copy = find(&photo, "image/jpeg");
        assert_eq!((copy.extension().unwrap().to_str(), size(&copy)), (Some("jpg"), [512, 384]));
        let clear = find(&drawing, "image/png");
        assert_eq!((clear.extension().unwrap().to_str(), size(&clear)), (Some("png"), [341, 512]));
        assert_eq!(find(&junk, "image/png"), junk);
        let made = |p: &Path| p.metadata().unwrap().modified().unwrap();
        let before = (made(&copy), made(&clear));
        assert_eq!((find(&photo, "image/jpeg"), find(&drawing, "image/png"), find(&junk, "image/png")), (copy.clone(), clear.clone(), junk));
        assert_eq!((made(&copy), made(&clear)), before);
        // One of the copies stands for itself, however large it is.
        assert_eq!(find(&clear, "image/png"), clear);
        assert!(fs::read_dir(&cache).unwrap().flatten().all(|f| f.path().is_file()));
    }

    #[test]
    fn only_plain_photos_take_the_short_way() {
        let t = Temp::new();
        let file = |name: &str, parts: &[(u8, &[u8])]| {
            let mut b = vec![0xff, 0xd8];
            for (mark, body) in parts {
                b.extend([0xff, *mark]);
                b.extend((body.len() as u16 + 2).to_be_bytes());
                b.extend(*body);
            }
            let p = t.0.join(name);
            fs::write(&p, b).unwrap();
            plain(&p).map(|p| p.len())
        };
        let profile = |kind: &str| [b"ICC_PROFILE\0\x01\x01", &[0; 16][..], kind.as_bytes()].concat();
        assert_eq!(file("a.jpg", &[(0xe0, b"JFIF"), (0xc0, &[8, 0, 9, 0, 9, 3])]), Some(0));
        assert_eq!(file("b.jpg", &[(0xe0, b"JFIF"), (0xc2, &[8, 0, 9, 0, 9, 3])]), None);
        assert_eq!(file("c.jpg", &[(0xc0, &[8, 0, 9, 0, 9, 4])]), None);
        assert_eq!(file("d.jpg", &[(0xe2, &profile("RGB ")), (0xc0, &[8, 0, 9, 0, 9, 3])]), Some(38));
        assert_eq!(file("e.jpg", &[(0xe2, &profile("CMYK")), (0xc0, &[8, 0, 9, 0, 9, 3])]), None);
        assert_eq!(file("f.jpg", &[(0xe0, b"cut short")]), None);
        assert_eq!(plain(&t.file("g.jpg", "")), None);
    }

    #[test]
    fn the_cache_keeps_to_its_room() {
        let t = Temp::new();
        for (name, age) in [("new", 10), ("older", 1000), ("ancient", 100_000)] {
            let p = t.file(name, "12345");
            let at = std::time::SystemTime::now() - Duration::from_secs(age);
            fs::File::open(&p).unwrap().set_times(fs::FileTimes::new().set_accessed(at)).unwrap();
        }
        let left = || ["new", "older", "ancient"].map(|n| t.0.join(n).exists());
        tidy(&t.0, Duration::from_secs(50_000), 100);
        assert_eq!(left(), [true, true, false]);
        tidy(&t.0, Duration::from_secs(50_000), 9);
        assert_eq!(left(), [true, false, false]);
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
