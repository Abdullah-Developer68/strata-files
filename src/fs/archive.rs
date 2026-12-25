//! Making and opening archives with the system's own tools (`tar`, `7z`, `unzip`, `zip`).
//! Everything is written beside its destination under a temporary name and moved into place
//! once complete.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use super::desktop::runnable;
use super::ops::{Progress, Report, Step};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    TarXz,
    TarGz,
    TarZst,
    SevenZ,
}

impl Format {
    pub const ALL: [Format; 5] = [Format::Zip, Format::TarXz, Format::TarGz, Format::TarZst, Format::SevenZ];

    pub fn ext(self) -> &'static str {
        match self {
            Format::Zip => ".zip",
            Format::TarXz => ".tar.xz",
            Format::TarGz => ".tar.gz",
            Format::TarZst => ".tar.zst",
            Format::SevenZ => ".7z",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Format::Zip => "Opens on every system",
            Format::TarXz => "Smaller, keeps Linux permissions",
            Format::TarGz => "Quick, keeps Linux permissions",
            Format::TarZst => "Quickest, keeps Linux permissions",
            Format::SevenZ => "Smallest",
        }
    }

    pub fn takes_password(self) -> bool {
        matches!(self, Format::Zip | Format::SevenZ)
    }
}

/// Extracting stopped because the archive has a password, or the one given is wrong.
pub const NEEDS_PASSWORD: &str = "needs-password";

static N: AtomicU64 = AtomicU64::new(0);

fn spare(dir: &Path) -> PathBuf {
    dir.join(format!(".strata-{}-a{}.part", std::process::id(), N.fetch_add(1, Relaxed)))
}

/// Compresses items that share a folder into `dest`, which must not exist.
pub fn compress(items: &[PathBuf], dest: &Path, format: Format, password: Option<&str>, p: &Progress) -> Report {
    let mut r = Report::default();
    match make(items, dest, format, password, p) {
        Ok(()) => {
            r.steps.push(Step::Made(dest.to_path_buf()));
            r.landed.push(dest.to_path_buf());
        }
        Err(_) if p.cancelled() => r.cancelled = true,
        Err(e) => r.errors.push((dest.to_path_buf(), super::explain(&e))),
    }
    r
}

fn make(items: &[PathBuf], dest: &Path, format: Format, password: Option<&str>, p: &Progress) -> io::Result<()> {
    let base = items.first().and_then(|i| i.parent()).ok_or(io::ErrorKind::InvalidInput)?;
    if dest.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    // `./name`, so a file called `-rf` or `@list` is always a file.
    let names: Vec<PathBuf> = items.iter().map(|i| Path::new(".").join(i.file_name().unwrap_or_default())).collect();
    let (_, count) = super::ops::measure(items, &|| p.cancelled());
    p.items.store(count, Relaxed);
    let part = spare(dest.parent().unwrap_or(base));
    let seven = runnable("7z");
    let mut c;
    match format {
        Format::TarXz | Format::TarGz | Format::TarZst => {
            c = Command::new("tar");
            c.args(["--create", "--verbose", "--file"]).arg(&part);
            c.arg(match format {
                Format::TarXz => "--xz",
                Format::TarGz => "--gzip",
                _ => "--zstd",
            });
            c.env("XZ_OPT", "-T0 -3").arg("--");
        }
        Format::Zip if !seven && password.is_none() => {
            c = Command::new("zip");
            c.args(["--recurse-paths", "--symlinks"]).arg(&part).arg("--");
        }
        Format::Zip | Format::SevenZ => {
            c = Command::new("7z");
            c.args(["a", if format == Format::Zip { "-tzip" } else { "-t7z" }, "-snl", "-bb1", "-bd"]);
            if password.is_some() {
                c.arg("-p");
                if format == Format::SevenZ {
                    c.arg("-mhe=on");
                }
            }
            c.arg(&part).arg("--");
        }
    }
    c.args(&names).current_dir(base);
    let done = run(c, password.map(|w| format!("{w}\n{w}\n")), p, |line| {
        // One line for each file: tar's name, 7z's `+ name`, zip's `  adding: name`.
        let name = line.strip_prefix("+ ").or_else(|| line.trim_start().strip_prefix("adding: ")).unwrap_or(line);
        if name.len() < line.len() || line.starts_with("./") {
            p.items_done.fetch_add(1, Relaxed);
            note(p, name);
        }
    });
    let done = done.and_then(|()| super::ops::rename_new(&part, dest));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

fn note(p: &Progress, name: &str) {
    if let Ok(mut n) = p.name.lock() {
        *n = name.trim_end_matches('/').rsplit('/').next().unwrap_or(name).to_owned();
    }
}

/// Runs a tool, sending each output line to `line`, and stops it when the operation is
/// cancelled.
fn run(mut c: Command, input: Option<String>, p: &Progress, mut line: impl FnMut(&str)) -> io::Result<()> {
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = c.spawn().map_err(|e| missing(e, &c))?;
    if let (Some(text), Some(mut to)) = (input, child.stdin.take()) {
        let _ = to.write_all(text.as_bytes());
    }
    let err = drain(child.stderr.take());
    let _guard = Guard::watch(&child, p);
    if let Some(mut out) = child.stdout.take() {
        let mut held: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        while let Ok(n) = out.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if matches!(b, b'\n' | b'\r' | 8) {
                    if !held.is_empty() {
                        line(&String::from_utf8_lossy(&held));
                        held.clear();
                    }
                } else {
                    held.push(b);
                }
            }
        }
    }
    finish(child, err, p)
}

fn missing(e: io::Error, c: &Command) -> io::Error {
    if e.kind() == io::ErrorKind::NotFound {
        return io::Error::other(format!("“{}” isn't installed", c.get_program().to_string_lossy()));
    }
    e
}

fn drain(from: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut s = Vec::new();
        if let Some(mut f) = from {
            let _ = f.read_to_end(&mut s);
        }
        String::from_utf8_lossy(&s).into_owned()
    })
}

fn finish(mut child: Child, err: std::thread::JoinHandle<String>, p: &Progress) -> io::Result<()> {
    let status = child.wait()?;
    let err = err.join().unwrap_or_default();
    if p.cancelled() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    if status.success() {
        return Ok(());
    }
    if err.contains("Wrong password") || err.contains("Break signaled") || err.contains("password") || err.contains("encrypted") {
        return Err(io::Error::other(NEEDS_PASSWORD));
    }
    let why = err.lines().rev().map(str::trim).find(|l| !l.is_empty() && !l.contains("Exiting with failure")).unwrap_or("The archive tool failed");
    Err(io::Error::other(why.rsplit(": ").next().unwrap_or(why).to_owned()))
}

/// Ends a tool's whole process group as soon as the operation is cancelled, even while the
/// tool prints nothing. Stops looking once dropped.
struct Guard(Arc<AtomicBool>);

impl Guard {
    fn watch(child: &Child, p: &Progress) -> Guard {
        let done = Arc::new(AtomicBool::new(false));
        let (flag, cancel, pid) = (done.clone(), p.cancel.clone(), child.id() as i32);
        std::thread::spawn(move || {
            while !flag.load(Relaxed) {
                if cancel.load(Relaxed) {
                    unsafe { libc::kill(-pid, libc::SIGKILL) };
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
        });
        Guard(done)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// The compression a tar file's name says it has, or `None` when it isn't a tar.
fn tar_flag(name: &str) -> Option<&'static str> {
    let n = name.to_lowercase();
    let is = |v: &[&str]| v.iter().any(|e| n.ends_with(e));
    if is(&[".tar"]) {
        Some("")
    } else if is(&[".tar.gz", ".tgz"]) {
        Some("--gzip")
    } else if is(&[".tar.xz", ".txz"]) {
        Some("--xz")
    } else if is(&[".tar.bz2", ".tbz", ".tbz2"]) {
        Some("--bzip2")
    } else if is(&[".tar.zst", ".tzst"]) {
        Some("--zstd")
    } else {
        None
    }
}

/// Extracts an archive into `dir`. One item inside lands as itself; several land in a folder
/// named after the archive.
pub fn extract(archive: &Path, dir: &Path, password: Option<&str>, p: &Progress) -> Report {
    let mut r = Report::default();
    let part = spare(dir);
    let done = fs::create_dir(&part).and_then(|()| unpack(archive, &part, password, p)).and_then(|()| settle(archive, &part, dir));
    match done {
        Ok(to) => {
            r.steps.push(Step::Made(to.clone()));
            r.landed.push(to);
        }
        Err(e) => {
            let _ = super::ops::remove(&part);
            if p.cancelled() {
                r.cancelled = true;
            } else {
                r.errors.push((archive.to_path_buf(), super::explain(&e)));
            }
        }
    }
    r
}

fn unpack(archive: &Path, into: &Path, password: Option<&str>, p: &Progress) -> io::Result<()> {
    let name = super::display_name(archive);
    if let Some(flag) = tar_flag(&name) {
        return untar(archive, into, flag, p);
    }
    let lower = name.to_lowercase();
    // A single compressed file, not an archive of several.
    if let Some((tool, ext)) = [("gzip", ".gz"), ("xz", ".xz"), ("bzip2", ".bz2"), ("zstd", ".zst")].into_iter().find(|(_, e)| lower.ends_with(e)) {
        let out = fs::File::create(into.join(&name[..name.len() - ext.len()]))?;
        let mut c = Command::new(tool);
        c.args(["-d", "-c"]).stdin(fs::File::open(archive)?).stdout(out).stderr(Stdio::piped()).process_group(0);
        let mut child = c.spawn().map_err(|e| missing(e, &c))?;
        let err = drain(child.stderr.take());
        let _guard = Guard::watch(&child, p);
        return finish(child, err, p);
    }
    if runnable("7z") {
        let mut c = Command::new("7z");
        let mut out = std::ffi::OsString::from("-o");
        out.push(into);
        // Without `-p` the tool asks, and reads the answer from its input.
        c.args(["x", "-y", "-bso0", "-bsp1", "-snld"]).arg(out).arg("--").arg(archive);
        p.items.store(100, Relaxed);
        return run(c, password.map(|w| format!("{w}\n")), p, |line| {
            let line = line.trim();
            if let Some((n, rest)) = line.split_once('%')
                && let Ok(n) = n.trim().parse::<u64>()
            {
                p.items_done.store(n, Relaxed);
                if let Some(file) = rest.rsplit(" - ").next().filter(|f| !f.trim().is_empty()) {
                    note(p, file.trim());
                }
            }
        });
    }
    let mut c = Command::new("unzip");
    c.args(["-o", "-q"]);
    if let Some(w) = password {
        c.arg("-P").arg(w);
    }
    c.arg(archive).arg("-d").arg(into);
    run(c, None, p, |_| {})
}

/// Feeds a tar through its tool, so progress follows the bytes read.
fn untar(archive: &Path, into: &Path, flag: &str, p: &Progress) -> io::Result<()> {
    let mut file = fs::File::open(archive)?;
    p.total.store(file.metadata()?.len(), Relaxed);
    let mut c = Command::new("tar");
    c.args(["--extract", "--no-same-owner", "--file", "-", "--directory"]).arg(into);
    if !flag.is_empty() {
        c.arg(flag);
    }
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).process_group(0);
    let mut child = c.spawn().map_err(|e| missing(e, &c))?;
    let err = drain(child.stderr.take());
    let _guard = Guard::watch(&child, p);
    if let Some(mut to) = child.stdin.take() {
        let mut buf = vec![0u8; 256 << 10];
        loop {
            let n = file.read(&mut buf)?;
            // The tool stopping early shows in its exit status below.
            if n == 0 || to.write_all(&buf[..n]).is_err() {
                break;
            }
            p.done.fetch_add(n as u64, Relaxed);
            if p.check().is_err() {
                break;
            }
        }
    }
    finish(child, err, p)
}

/// Moves what was unpacked out of the temporary folder to its real name.
fn settle(archive: &Path, part: &Path, dir: &Path) -> io::Result<PathBuf> {
    let items: Vec<_> = fs::read_dir(part)?.flatten().collect();
    if let [only] = items.as_slice() {
        let to = super::unique_path(dir, &only.file_name());
        // A read-only folder can't be moved until its owner can write to it.
        super::ops::rename_new(&only.path(), &to)?;
        fs::remove_dir(part)?;
        return Ok(to);
    }
    let name = super::display_name(archive);
    let (stem, _) = super::split_ext(&name);
    let mut to = super::unique_path(dir, std::ffi::OsStr::new(stem));
    if to == archive {
        to = super::unique_path(dir, std::ffi::OsStr::new(&format!("{stem} files")));
    }
    super::ops::rename_new(part, &to)?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    #[test]
    fn every_format_round_trips() {
        for f in Format::ALL {
            let t = Temp::new();
            t.file("in/folder/deep.txt", "deep");
            t.file("in/-rf", "odd name");
            std::os::unix::fs::symlink("-rf", t.0.join("in/link")).unwrap();
            let items = [t.0.join("in/folder"), t.0.join("in/-rf"), t.0.join("in/link")];
            let dest = t.0.join(format!("out{}", f.ext()));
            let p = Progress::default();
            let r = compress(&items, &dest, f, None, &p);
            assert!(r.errors.is_empty(), "{f:?} {:?}", r.errors);
            assert!(p.items_done.load(Relaxed) >= 3, "{f:?} counts files");
            let r = extract(&dest, &t.0, None, &Progress::default());
            assert!(r.errors.is_empty(), "{f:?} {:?}", r.errors);
            assert_eq!(r.landed, [t.0.join("out")]);
            assert_eq!(fs::read_to_string(t.0.join("out/folder/deep.txt")).unwrap(), "deep");
            assert_eq!(fs::read_to_string(t.0.join("out/-rf")).unwrap(), "odd name");
            assert_eq!(fs::read_link(t.0.join("out/link")).unwrap(), Path::new("-rf"), "{f:?}");
            assert_eq!(fs::read_dir(&t.0).unwrap().count(), 3, "{f:?} leaves nothing behind");
        }
    }

    #[test]
    fn passwords_are_asked_for_and_checked() {
        for f in [Format::Zip, Format::SevenZ] {
            let t = Temp::new();
            let a = t.file("a.txt", "secret");
            let dest = t.0.join(format!("x{}", f.ext()));
            assert!(compress(std::slice::from_ref(&a), &dest, f, Some("open sesame"), &Progress::default()).errors.is_empty());
            for wrong in [None, Some("nope")] {
                let r = extract(&dest, &t.0, wrong, &Progress::default());
                assert_eq!(r.errors[0].1, NEEDS_PASSWORD, "{f:?} {wrong:?}");
            }
            let r = extract(&dest, &t.0, Some("open sesame"), &Progress::default());
            assert_eq!(fs::read_to_string(&r.landed[0]).unwrap(), "secret");
            assert_eq!(fs::read_dir(&t.0).unwrap().count(), 3);
        }
    }

    #[test]
    fn a_single_item_lands_as_itself() {
        let t = Temp::new();
        let a = t.file("notes.txt", "hello");
        let dest = t.0.join("bundle.tar.gz");
        compress(&[a], &dest, Format::TarGz, None, &Progress::default());
        let r = extract(&dest, &t.0, None, &Progress::default());
        assert_eq!(r.landed, [t.0.join("notes (2).txt")]);
    }

    #[test]
    fn broken_archives_leave_nothing() {
        let t = Temp::new();
        for name in ["bad.zip", "bad.tar.gz", "bad.gz"] {
            let a = t.file(name, "not an archive");
            let r = extract(&a, &t.0, None, &Progress::default());
            assert_eq!(r.errors.len(), 1, "{name}");
        }
        assert_eq!(fs::read_dir(&t.0).unwrap().count(), 3);
    }
}
