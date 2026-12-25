//! The desktop's trash, shared with every other file manager: the freedesktop.org Trash
//! specification 1.0, for the home trash and the trash folder on each other disk.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use super::entry::Entry;

/// One trashed item: where it lives now and where it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Trashed {
    pub file: PathBuf,
    pub info: PathBuf,
    pub origin: PathBuf,
    pub deleted: i64,
}

pub fn home_trash() -> PathBuf {
    super::data_home().join("Trash")
}

/// Every trash folder that exists: home's, then each mounted disk's.
pub fn roots() -> Vec<PathBuf> {
    let uid = unsafe { libc::getuid() };
    let mut out = vec![home_trash()];
    for top in super::places::mount_points() {
        for dir in [top.join(".Trash").join(uid.to_string()), top.join(format!(".Trash-{uid}"))] {
            if dir.join("files").is_dir() && !out.contains(&dir) {
                out.push(dir);
            }
        }
    }
    out
}

/// The trash folder for a file, on the file's own disk so nothing is copied.
fn trash_for(path: &Path) -> io::Result<(PathBuf, Option<PathBuf>)> {
    let dev = path.symlink_metadata()?.dev();
    let home = home_trash();
    let home_dev = existing(&home).metadata()?.dev();
    if dev == home_dev {
        return Ok((home, None));
    }
    let uid = unsafe { libc::getuid() };
    let mut top = path.parent().unwrap_or(Path::new("/")).to_path_buf();
    while let Some(up) = top.parent() {
        if up.metadata()?.dev() != dev {
            break;
        }
        top = up.to_path_buf();
    }
    // An administrator's shared `.Trash` counts only as a real, sticky folder.
    let shared = top.join(".Trash");
    if let Ok(m) = shared.symlink_metadata()
        && m.is_dir()
        && m.mode() & 0o1000 != 0
    {
        return Ok((shared.join(uid.to_string()), Some(top)));
    }
    Ok((top.join(format!(".Trash-{uid}")), Some(top)))
}

fn existing(path: &Path) -> &Path {
    path.ancestors().find(|p| p.exists()).unwrap_or(Path::new("/"))
}

/// Moves one file or folder to the trash. The info file is written first, exclusively, so two
/// programs trashing the same name can't take each other's place.
pub fn trash(path: &Path) -> io::Result<Trashed> {
    let path = std::path::absolute(path)?;
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
    let (root, top) = trash_for(&path)?;
    let (files, infos) = (root.join("files"), root.join("info"));
    for d in [&files, &infos] {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?;
    }
    if path.starts_with(&root) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "It's already in the trash"));
    }
    let stored = match &top {
        Some(top) => path.strip_prefix(top).unwrap_or(&path).to_path_buf(),
        None => path.clone(),
    };
    let now = super::entry::now();
    let l = rune::LocalTime::at(now * 1000);
    let body = format!(
        "[Trash Info]\nPath={}\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:{:02}\n",
        super::percent_encode(stored.as_os_str().as_bytes()), l.year, l.month, l.day, l.hour, l.minute, l.second
    );
    let mut n = 1u32;
    loop {
        let mut target = name.clone();
        if n > 1 {
            target.push(format!(".{n}"));
        }
        let mut info_name = target.clone();
        info_name.push(".trashinfo");
        let info = infos.join(&info_name);
        let file = files.join(&target);
        match OpenOptions::new().write(true).create_new(true).open(&info) {
            Ok(_) if file.symlink_metadata().is_ok() => {
                let _ = fs::remove_file(&info);
            }
            Ok(mut f) => {
                let done = f.write_all(body.as_bytes()).and_then(|()| super::ops::rename_new(&path, &file));
                if let Err(e) = done {
                    let _ = fs::remove_file(&info);
                    return Err(e);
                }
                return Ok(Trashed { file, info, origin: path, deleted: now });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        n += 1;
    }
}

/// Everything in every trash.
pub fn items() -> Vec<Trashed> {
    roots().iter().flat_map(|r| items_in(r)).collect()
}

fn items_in(root: &Path) -> Vec<Trashed> {
    let mut out = Vec::new();
    let Ok(dir) = fs::read_dir(root.join("files")) else { return out };
    let top = if root == home_trash() { None } else { disk_of(root) };
    for item in dir.flatten() {
        out.push(record(root, item.path(), &item.file_name(), top.as_deref()));
    }
    out
}

/// What the trash at `root` noted about one of its files. `top` is the folder that paths in it
/// start from, on disks other than home's.
fn record(root: &Path, file: PathBuf, name: &OsStr, top: Option<&Path>) -> Trashed {
    let mut info_name = name.to_owned();
    info_name.push(".trashinfo");
    let info = root.join("info").join(info_name);
    let (origin, deleted) = fs::read_to_string(&info).map(|t| parse_info(&t)).unwrap_or_default();
    let origin = match (origin, top) {
        (Some(p), Some(top)) if p.is_relative() => top.join(p),
        (Some(p), _) => p,
        (None, _) => file.clone(),
    };
    Trashed { file, info, origin, deleted }
}

/// The top folder of the disk a `.Trash-1000` or `.Trash/1000` belongs to.
fn disk_of(root: &Path) -> Option<PathBuf> {
    let parent = root.parent()?;
    if parent.file_name().is_some_and(|n| n == ".Trash") { parent.parent().map(Path::to_path_buf) } else { Some(parent.to_path_buf()) }
}

fn parse_info(text: &str) -> (Option<PathBuf>, i64) {
    let mut path = None;
    let mut at = 0;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("Path=") {
            path = Some(PathBuf::from(std::ffi::OsString::from_vec(super::percent_decode(p))));
        } else if let Some(d) = line.strip_prefix("DeletionDate=") {
            at = parse_local(d).unwrap_or(0);
        }
    }
    (path, at)
}

/// `2024-03-12T14:32:05` in the local time zone, as seconds since 1970.
fn parse_local(s: &str) -> Option<i64> {
    let mut n = s.trim().split(['-', 'T', ':']).map(|p| p.parse::<i32>());
    let mut next = || n.next()?.ok();
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = next()? - 1900;
    tm.tm_mon = next()? - 1;
    tm.tm_mday = next()?;
    tm.tm_hour = next()?;
    tm.tm_min = next()?;
    tm.tm_sec = next()?;
    tm.tm_isdst = -1;
    let t = unsafe { libc::mktime(&mut tm) };
    (t != -1).then_some(t)
}

/// The trash as a list of entries, named as they were before.
pub fn list() -> Vec<Entry> {
    items()
        .into_iter()
        .filter_map(|t| {
            let meta = t.file.symlink_metadata().ok()?;
            let mut e = Entry::from_meta(t.file, super::display_name(&t.origin), &meta);
            e.hidden = false;
            e.origin = Some(t.origin);
            e.stamp = t.deleted;
            Some(e)
        })
        .collect()
}

/// The trash record for a file inside a trash folder.
pub fn find(file: &Path) -> Option<Trashed> {
    let files = file.parent().filter(|p| p.file_name() == Some(OsStr::new("files")))?;
    let root = files.parent()?;
    file.symlink_metadata().ok()?;
    let top = if root == home_trash() { None } else { disk_of(root) };
    Some(record(root, file.to_path_buf(), file.file_name()?, top.as_deref()))
}

pub fn is_in_trash(path: &Path) -> bool {
    // Asked about every file in view. Each of the folders below has this in its name.
    if !path.as_os_str().as_bytes().windows(5).any(|w| w == b"Trash") {
        return false;
    }
    path.starts_with(home_trash()) || {
        let uid = unsafe { libc::getuid() };
        let (own, uid) = (format!(".Trash-{uid}"), uid.to_string());
        let mut parts = path.components().map(|c| c.as_os_str());
        parts.any(|c| c == own.as_str() || (c == ".Trash" && path.to_string_lossy().contains(&format!("/.Trash/{uid}/"))))
    }
}

/// Puts an item back. Never replaces something that took its name since: the restored one is
/// numbered instead. Returns where it landed.
pub fn restore(t: &Trashed) -> io::Result<PathBuf> {
    let dir = t.origin.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let target = super::unique_path(dir, t.origin.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    super::ops::relocate(&t.file, &target, &Default::default())?;
    let _ = fs::remove_file(&t.info);
    Ok(target)
}

/// Deletes one trashed item for good.
pub fn purge(t: &Trashed) -> io::Result<()> {
    super::ops::remove(&t.file)?;
    let _ = fs::remove_file(&t.info);
    Ok(())
}

pub fn is_empty() -> bool {
    roots().iter().all(|r| fs::read_dir(r.join("files")).map_or(true, |mut d| d.next().is_none()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_files_parse() {
        let (p, t) = parse_info("[Trash Info]\nPath=/home/a/b%20c.txt\nDeletionDate=2024-03-12T14:32:05\n");
        assert_eq!(p, Some(PathBuf::from("/home/a/b c.txt")));
        let l = rune::LocalTime::at(t * 1000);
        assert_eq!((l.year, l.month, l.day, l.hour, l.minute, l.second), (2024, 3, 12, 14, 32, 5));
    }

    #[test]
    fn disk_of_both_layouts() {
        assert_eq!(disk_of(Path::new("/media/x/.Trash-1000")), Some(PathBuf::from("/media/x")));
        assert_eq!(disk_of(Path::new("/media/x/.Trash/1000")), Some(PathBuf::from("/media/x")));
    }
}
