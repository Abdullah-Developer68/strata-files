//! Everything that touches the disk. Nothing in here knows about the interface: each module
//! takes paths, runs on a worker thread, and returns plain values.

pub mod apps;
pub mod archive;
pub mod desktop;
pub mod entry;
pub mod hash;
pub mod meta;
pub mod mime;
pub mod ops;
pub mod places;
pub mod props;
pub mod recent;
pub mod rename;
pub mod search;
pub mod thumbs;
pub mod trash;

use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// The user's home folder.
pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from("/"))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(fallback))
}

pub fn data_home() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share")
}

pub fn config_home() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}

pub fn cache_home() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache")
}

/// `$XDG_DATA_HOME` followed by `$XDG_DATA_DIRS`, the order the desktop specs look files up in.
pub fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![data_home()];
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let system = if system.is_empty() { "/usr/local/share:/usr/share" } else { &system };
    for d in system.split(':').filter(|d| !d.is_empty()) {
        let d = PathBuf::from(d);
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

/// Percent-encodes a path as the desktop specs do in `file://` URIs and `.trashinfo` files.
pub fn percent_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 8);
    for &b in bytes {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(char::from_digit((b >> 4) as u32, 16).unwrap().to_ascii_uppercase());
            out.push(char::from_digit((b & 15) as u32, 16).unwrap().to_ascii_uppercase());
        }
    }
    out
}

pub fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex))
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

pub fn path_to_uri(path: &Path) -> String {
    format!("file://{}", percent_encode(path.as_os_str().as_bytes()))
}

/// A `file://` URI, or a bare absolute path, as a path.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let uri = uri.trim();
    if let Some(rest) = uri.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        return rest.starts_with('/').then(|| PathBuf::from(std::ffi::OsString::from_vec(percent_decode(rest))));
    }
    uri.starts_with('/').then(|| PathBuf::from(uri))
}

/// Asked now and then by long work, from any thread: whether nobody wants its answer any more.
pub type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

/// What `f` makes of each item, in order, worked out on several threads. Every thread has a
/// buffer of its own for `f` to use again and again.
pub fn spread<T: Sync, R: Send>(items: &[T], f: impl Fn(&T, &mut Vec<u8>) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(6).min(items.len());
    if threads < 2 {
        let mut buf = Vec::new();
        return items.iter().map(|i| f(i, &mut buf)).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let (mut buf, mut out) = (Vec::new(), Vec::new());
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(item) = items.get(i) else { return out };
            out.push((i, f(item, &mut buf)));
        }
    };
    let mut all = std::thread::scope(|s| {
        // A thread the system won't start is one fewer to share with.
        let others: Vec<_> = (1..threads).filter_map(|_| std::thread::Builder::new().spawn_scoped(s, work).ok()).collect();
        let mut all = work();
        for o in others {
            all.extend(o.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        }
        all
    });
    all.sort_unstable_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, r)| r).collect()
}

/// The last component of a path for showing to people; `/` for the root.
pub fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

/// `~`-relative form of a path for subtitles.
pub fn tilde(path: &Path) -> String {
    let home = home();
    match path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.to_string_lossy()),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

/// Expands a leading `~` and resolves a typed path against `base`.
pub fn expand(text: &str, base: &Path) -> PathBuf {
    let text = text.trim();
    if let Some(p) = uri_to_path(text) {
        return p;
    }
    if text == "~" {
        return home();
    }
    match text.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => base.join(text),
    }
}

/// Splits `archive.tar.gz` into (`archive`, `.tar.gz`), so a copy keeps its type.
pub fn split_ext(name: &str) -> (&str, &str) {
    let from = usize::from(name.starts_with('.'));
    let Some(dot) = name[from..].rfind('.').map(|d| d + from) else { return (name, "") };
    if dot == 0 || dot + 1 == name.len() || name[dot..].contains(' ') || name.len() - dot > 12 {
        return (name, "");
    }
    let stem = &name[..dot];
    if let Some(tar) = stem.strip_suffix(".tar")
        && !tar.is_empty()
    {
        return (tar, &name[tar.len()..]);
    }
    (stem, &name[dot..])
}

/// A path in `dir` for `name` that nothing uses yet: `name`, `name (2)`, `name (3)`…
pub fn unique_path(dir: &Path, name: &OsStr) -> PathBuf {
    let first = dir.join(name);
    if first.symlink_metadata().is_err() {
        return first;
    }
    let text = name.to_string_lossy();
    let (stem, ext) = if first.is_dir() { (text.as_ref(), "") } else { split_ext(&text) };
    let (stem, mut n) = numbered(stem);
    loop {
        let candidate = dir.join(format!("{stem} ({n}){ext}"));
        if candidate.symlink_metadata().is_err() {
            return candidate;
        }
        n += 1;
    }
}

/// `report (4)` continues as (`report`, 5); anything else starts at 2.
fn numbered(stem: &str) -> (&str, u32) {
    if let Some(open) = stem.rfind(" (")
        && let Some(n) = stem[open + 2..].strip_suffix(')').and_then(|d| d.parse::<u32>().ok())
        && open > 0
        && n < 100_000
    {
        return (&stem[..open], n + 1);
    }
    (stem, 2)
}

/// Why `name` can't name a file, or `None` when it can.
pub fn name_problem(name: &str) -> Option<&'static str> {
    match name {
        "" => Some("Enter a name"),
        "." | ".." => Some("That name is reserved"),
        n if n.contains('/') => Some("Names can't contain “/”"),
        n if n.contains('\0') => Some("Names can't contain a null character"),
        n if n.len() > 255 => Some("That name is too long"),
        _ => None,
    }
}

/// A short sentence for an I/O error, without the raw errno text.
pub fn explain(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => "It no longer exists".into(),
        K::PermissionDenied => "You don't have permission".into(),
        K::AlreadyExists => "Something with that name already exists".into(),
        K::StorageFull => "There isn't enough free space".into(),
        K::ReadOnlyFilesystem => "The disk is read-only".into(),
        K::DirectoryNotEmpty => "The folder isn't empty".into(),
        K::NotADirectory => "It isn't a folder".into(),
        K::ResourceBusy => "It's in use by another program".into(),
        K::InvalidFilename => "The disk doesn't allow that name".into(),
        K::Interrupted => "Cancelled".into(),
        _ => {
            let text = e.to_string();
            text.split(" (os error").next().unwrap_or(&text).to_owned()
        }
    }
}

#[cfg(test)]
pub mod testing {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of its own under the system temp folder, removed when dropped.
    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new() -> Temp {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("strata-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        pub fn file(&self, rel: &str, body: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, body).unwrap();
            p
        }

        pub fn dir(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(&p).unwrap();
            p
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_round_trip() {
        let p = PathBuf::from("/tmp/a b/ü#?%.txt");
        assert_eq!(uri_to_path(&path_to_uri(&p)), Some(p));
        assert_eq!(uri_to_path("https://example.com"), None);
    }

    #[test]
    fn extensions_keep_tar_pairs() {
        assert_eq!(split_ext("a.tar.gz"), ("a", ".tar.gz"));
        assert_eq!(split_ext("photo.jpeg"), ("photo", ".jpeg"));
        assert_eq!(split_ext(".bashrc"), (".bashrc", ""));
        assert_eq!(split_ext("v1. notes"), ("v1. notes", ""));
        assert_eq!(split_ext("README"), ("README", ""));
    }

    #[test]
    fn unique_names_count_up() {
        let t = testing::Temp::new();
        t.file("a.txt", "");
        t.file("a (2).txt", "");
        assert_eq!(unique_path(&t.0, OsStr::new("a.txt")), t.0.join("a (3).txt"));
        assert_eq!(unique_path(&t.0, OsStr::new("a (2).txt")), t.0.join("a (3).txt"));
        assert_eq!(unique_path(&t.0, OsStr::new("b.txt")), t.0.join("b.txt"));
        t.dir("v1.2");
        assert_eq!(unique_path(&t.0, OsStr::new("v1.2")), t.0.join("v1.2 (2)"));
    }

    #[test]
    fn names_are_checked() {
        assert!(name_problem("a/b").is_some());
        assert!(name_problem("..").is_some());
        assert!(name_problem("ok.txt").is_none());
    }
}
