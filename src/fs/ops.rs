//! Copying, moving, deleting and undoing. Each operation runs on a worker thread, reports into a
//! [`Progress`] the interface reads, stops when asked, and returns the steps that reverse it.

use std::collections::HashSet;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use super::Stop;
use super::trash::{self, Trashed};

/// How far an operation has got, shared between its thread and the interface.
#[derive(Default)]
pub struct Progress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub items: AtomicU64,
    pub items_done: AtomicU64,
    /// Shared on its own, for the thread that stops an outside tool.
    pub cancel: Arc<AtomicBool>,
    pub pause: AtomicBool,
    pub name: Mutex<String>,
}

impl Progress {
    /// Waits while paused; an `Interrupted` error once cancelled.
    pub fn check(&self) -> io::Result<()> {
        while self.pause.load(Relaxed) && !self.cancel.load(Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        if self.cancel.load(Relaxed) { Err(io::ErrorKind::Interrupted.into()) } else { Ok(()) }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }

    fn at(&self, path: &Path) {
        if let Ok(mut n) = self.name.lock() {
            *n = super::display_name(path);
        }
    }

    /// 0 to 1, by bytes when they're known and by items otherwise.
    pub fn fraction(&self) -> f32 {
        let part = |done: &AtomicU64, total: &AtomicU64| {
            let t = total.load(Relaxed);
            if t == 0 { 0.0 } else { (done.load(Relaxed) as f64 / t as f64).min(1.0) as f32 }
        };
        if self.total.load(Relaxed) > 0 { part(&self.done, &self.total) } else { part(&self.items_done, &self.items) }
    }
}

/// Something is already where an item wants to go.
#[derive(Clone, Debug)]
pub struct Conflict {
    pub from: PathBuf,
    pub to: PathBuf,
    /// Both are folders, so their contents can be merged.
    pub merge: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Replace a file, or merge two folders. The replaced file goes to the trash.
    Replace,
    KeepBoth,
    Skip,
    Cancel,
}

/// One reversible change on disk.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Move { from: PathBuf, to: PathBuf },
    Made(PathBuf),
    Trashed(Trashed),
    Mode { path: PathBuf, old: u32, new: u32 },
}

/// What an operation did.
#[derive(Default, Debug)]
pub struct Report {
    pub steps: Vec<Step>,
    /// The items to select afterwards.
    pub landed: Vec<PathBuf>,
    pub skipped: usize,
    pub errors: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}

impl Report {
    fn fail(&mut self, path: &Path, e: &io::Error) {
        if e.kind() == io::ErrorKind::Interrupted {
            self.cancelled = true;
        } else {
            self.errors.push((path.to_path_buf(), super::explain(e)));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Copy,
    Move,
    Link,
}

/// Renames `from` to `to`, failing when something is there already.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
    let (a, b) = (c(from)?, c(to)?);
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        // Some file systems (FUSE mounts among them) don't know the flag.
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP) => {
            if to.symlink_metadata().is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        _ => Err(e),
    }
}

/// Moves `from` to `to`, copying when they're on different disks. `to` must be free.
pub fn relocate(from: &Path, to: &Path, p: &Progress) -> io::Result<()> {
    match rename_new(from, to) {
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            let mut errors = Vec::new();
            if let Err(e) = copy_tree(from, to, p, &mut errors) {
                let _ = remove(to);
                return Err(e);
            }
            if let Some((path, why)) = errors.into_iter().next() {
                // Part of it didn't copy: keep the original whole and drop the partial copy.
                let _ = remove(to);
                return Err(io::Error::other(format!("{}: {why}", super::display_name(&path))));
            }
            remove(from)
        }
        r => r,
    }
}

/// Deletes a file, a link (never what it points at) or a whole folder.
pub fn remove(path: &Path) -> io::Result<()> {
    remove_counted(path, None, None)
}

/// `kind` is what the item is, when that's known without asking.
fn remove_counted(path: &Path, kind: Option<fs::FileType>, p: Option<&Progress>) -> io::Result<()> {
    if let Some(p) = p {
        p.check()?;
        p.at(path);
    }
    let kind = kind.map_or_else(|| path.symlink_metadata().map(|m| m.file_type()), Ok)?;
    if kind.is_dir() {
        let read = match fs::read_dir(path) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
                fs::read_dir(path)?
            }
            r => r?,
        };
        let mut unlocked = false;
        for item in read {
            let item = item?;
            let (child, kind) = (item.path(), item.file_type().ok());
            match remove_counted(&child, kind, p) {
                // A read-only folder we own (a build cache, say) can't lose its contents until
                // it's writable again.
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied && !unlocked => {
                    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
                    unlocked = true;
                    remove_counted(&child, kind, p)?;
                }
                r => r?,
            }
        }
        fs::remove_dir(path)?;
    } else {
        fs::remove_file(path)?;
    }
    if let Some(p) = p {
        p.items_done.fetch_add(1, Relaxed);
    }
    Ok(())
}

/// Adds up a selection: (bytes, files and folders). Links count as themselves.
pub fn measure(paths: &[PathBuf], stop: Stop) -> (u64, u64) {
    let (mut bytes, mut items) = (0, 0);
    let mut level: Vec<PathBuf> = Vec::new();
    for p in paths {
        let Ok(m) = p.symlink_metadata() else { continue };
        items += 1;
        bytes += if m.is_file() { m.len() } else { 0 };
        if m.is_dir() {
            level.push(p.clone());
        }
    }
    // Folders at the same depth are read side by side.
    while !level.is_empty() && !stop() {
        let parts = super::spread(&level, |dir, _| {
            let (mut bytes, mut items, mut inner) = (0, 0, Vec::new());
            for item in fs::read_dir(dir).into_iter().flatten().flatten() {
                if stop() {
                    break;
                }
                // Asked of the open folder, which spares the system a walk down the whole path.
                let Ok(m) = item.metadata() else { continue };
                items += 1;
                bytes += if m.is_file() { m.len() } else { 0 };
                if m.is_dir() {
                    inner.push(item.path());
                }
            }
            (bytes, items, inner)
        });
        level.clear();
        for (b, n, inner) in parts {
            bytes += b;
            items += n;
            level.extend(inner);
        }
    }
    (bytes, items)
}

/// Bytes free for the user on the disk holding `path`, and the disk's size.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let at = path.ancestors().find(|p| p.exists())?;
    let c = CString::new(at.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize))
}

/// Copies, moves or links `sources` into the folder `dest`.
pub fn transfer(verb: Verb, sources: &[PathBuf], dest: &Path, p: &Progress, ask: &mut dyn FnMut(&Conflict) -> (Answer, bool)) -> Report {
    let mut r = Report::default();
    let stop = || p.cancelled();
    let dest_dev = match dest.metadata() {
        Ok(m) => m.dev(),
        Err(e) => {
            r.fail(dest, &e);
            return r;
        }
    };
    // Only what has to be copied has bytes to count; a move on the same disk is instant.
    let copied: Vec<PathBuf> = match verb {
        Verb::Copy => sources.to_vec(),
        Verb::Move => sources.iter().filter(|s| s.symlink_metadata().is_ok_and(|m| m.dev() != dest_dev)).cloned().collect(),
        Verb::Link => Vec::new(),
    };
    let (bytes, _) = measure(&copied, &stop);
    p.total.store(bytes, Relaxed);
    p.items.store(sources.len() as u64, Relaxed);
    if let Some((free, _)) = space(dest)
        && bytes > free
    {
        r.errors.push((
            dest.to_path_buf(),
            format!("This needs {} and only {} is free", super::entry::human_size(bytes), super::entry::human_size(free)),
        ));
        return r;
    }
    let mut remembered = Remembered::default();
    for src in sources {
        if p.check().is_err() {
            r.cancelled = true;
            break;
        }
        one(verb, src, dest, p, ask, &mut remembered, &mut r, true);
        p.items_done.fetch_add(1, Relaxed);
        if r.cancelled {
            break;
        }
    }
    r
}

/// Answers given with "apply to all", kept apart for files and folders.
#[derive(Default)]
struct Remembered {
    files: Option<Answer>,
    folders: Option<Answer>,
}

#[allow(clippy::too_many_arguments)]
fn one(
    verb: Verb,
    src: &Path,
    dest: &Path,
    p: &Progress,
    ask: &mut dyn FnMut(&Conflict) -> (Answer, bool),
    remembered: &mut Remembered,
    r: &mut Report,
    top: bool,
) {
    let meta = match src.symlink_metadata() {
        Ok(m) => m,
        Err(e) => return r.fail(src, &e),
    };
    let Some(name) = src.file_name() else {
        return r.errors.push((src.to_path_buf(), "The whole disk can't be moved or copied".into()));
    };
    p.at(src);
    let mut to = dest.join(name);
    let same = src.parent().is_some_and(|d| same_file(d, dest));
    if same {
        match verb {
            Verb::Move => return,
            Verb::Copy => to = copy_name(dest, name),
            Verb::Link => to = link_name(dest, name),
        }
    } else if meta.is_dir() && verb != Verb::Link && is_inside(dest, src) {
        let what = if verb == Verb::Copy { "copied" } else { "moved" };
        return r.errors.push((src.to_path_buf(), format!("A folder can't be {what} into itself")));
    }
    let mut replace = false;
    if let Ok(there) = to.symlink_metadata() {
        // Replacing a folder with something inside it would take the source away first.
        if there.is_dir() && is_inside(src, &to) {
            return r.errors.push((src.to_path_buf(), "It would replace the folder it's in".into()));
        }
        let merge = meta.is_dir() && there.is_dir() && verb != Verb::Link;
        let slot = if merge { &mut remembered.folders } else { &mut remembered.files };
        let answer = match *slot {
            Some(a) => a,
            None => {
                let (a, all) = ask(&Conflict { from: src.to_path_buf(), to: to.clone(), merge });
                if all {
                    *slot = Some(a);
                }
                a
            }
        };
        match answer {
            Answer::Cancel => {
                r.cancelled = true;
                return;
            }
            Answer::Skip => {
                r.skipped += 1;
                return;
            }
            Answer::KeepBoth => to = super::unique_path(dest, name),
            Answer::Replace if merge => return merge_dirs(verb, src, &to, p, ask, remembered, r, top),
            Answer::Replace => replace = true,
        }
    }
    let done = place(verb, src, &meta, &to, replace, p, r);
    match done {
        Ok(()) => {
            r.steps.push(match verb {
                Verb::Move => Step::Move { from: src.to_path_buf(), to: to.clone() },
                Verb::Copy | Verb::Link => Step::Made(to.clone()),
            });
            if top {
                r.landed.push(to);
            }
        }
        Err(e) => r.fail(src, &e),
    }
}

/// Puts `src` at `to`. When replacing, the new item is complete before the old one leaves.
fn place(verb: Verb, src: &Path, meta: &fs::Metadata, to: &Path, replace: bool, p: &Progress, r: &mut Report) -> io::Result<()> {
    let clear = |r: &mut Report| -> io::Result<()> {
        if replace {
            match trash::trash(to) {
                Ok(t) => r.steps.push(Step::Trashed(t)),
                // A disk with no trash of its own: replacing is what was asked for.
                Err(_) => remove(to)?,
            }
        }
        Ok(())
    };
    match verb {
        Verb::Link => {
            clear(r)?;
            std::os::unix::fs::symlink(src, to)
        }
        Verb::Move if meta.dev() == to.parent().and_then(|d| d.metadata().ok()).map_or(0, |m| m.dev()) => {
            clear(r)?;
            rename_new(src, to)
        }
        Verb::Move | Verb::Copy => {
            let part = part_name(to);
            let mut errors = Vec::new();
            let copied = copy_tree(src, &part, p, &mut errors).and_then(|()| {
                clear(r)?;
                rename_new(&part, to)
            });
            if let Err(e) = copied {
                let _ = remove(&part);
                return Err(e);
            }
            if errors.is_empty() {
                return if verb == Verb::Move { remove(src) } else { Ok(()) };
            }
            r.errors.append(&mut errors);
            if verb == Verb::Move {
                // The copy is missing something, so both stay and the copy is what was made.
                r.steps.push(Step::Made(to.to_path_buf()));
                return Err(io::Error::other("Parts of it couldn't be copied, so the original was kept"));
            }
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn merge_dirs(
    verb: Verb,
    src: &Path,
    to: &Path,
    p: &Progress,
    ask: &mut dyn FnMut(&Conflict) -> (Answer, bool),
    remembered: &mut Remembered,
    r: &mut Report,
    top: bool,
) {
    let children: Vec<PathBuf> = match fs::read_dir(src) {
        Ok(d) => d.flatten().map(|i| i.path()).collect(),
        Err(e) => return r.fail(src, &e),
    };
    for c in &children {
        if p.check().is_err() {
            r.cancelled = true;
            return;
        }
        one(verb, c, to, p, ask, remembered, r, false);
        if r.cancelled {
            return;
        }
    }
    if verb == Verb::Move {
        // Only goes once everything in it has moved.
        let _ = fs::remove_dir(src);
    }
    if top {
        r.landed.push(to.to_path_buf());
    }
}

/// A name beside `to` that a half-written copy can use, so nothing incomplete ever has the real
/// name.
fn part_name(to: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = to.parent().unwrap_or(Path::new("/"));
    dir.join(format!(".strata-{}-{}.part", std::process::id(), N.fetch_add(1, Relaxed)))
}

/// `report (copy).pdf`, then `report (copy 2).pdf`.
pub fn copy_name(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    marked(dir, name, "copy")
}

fn link_name(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    marked(dir, name, "link")
}

fn marked(dir: &Path, name: &std::ffi::OsStr, mark: &str) -> PathBuf {
    let text = name.to_string_lossy();
    let (stem, ext) = if dir.join(name).is_dir() { (text.as_ref(), "") } else { super::split_ext(&text) };
    let mut base = stem;
    if let Some(open) = stem.rfind(&format!(" ({mark}"))
        && stem.ends_with(')')
    {
        base = &stem[..open];
    }
    let mut n = 1;
    loop {
        let tail = if n == 1 { format!(" ({mark}){ext}") } else { format!(" ({mark} {n}){ext}") };
        let to = dir.join(format!("{base}{tail}"));
        if to.symlink_metadata().is_err() {
            return to;
        }
        n += 1;
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.metadata(), b.metadata()) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => a == b,
    }
}

/// Whether `path` is `dir` or below it, whatever links the paths go through.
fn is_inside(path: &Path, dir: &Path) -> bool {
    match (path.canonicalize(), dir.canonicalize()) {
        (Ok(p), Ok(d)) => p.starts_with(d),
        _ => path.starts_with(dir),
    }
}

/// Copies one item and everything in it to `to`, which must be free. Problems inside a folder
/// are noted in `errors` and the rest still copies; a cancel or a problem with the top item
/// returns `Err`.
fn copy_tree(from: &Path, to: &Path, p: &Progress, errors: &mut Vec<(PathBuf, String)>) -> io::Result<()> {
    p.check()?;
    let meta = from.symlink_metadata()?;
    if !meta.is_dir() {
        return copy_leaf(from, to, &meta, p);
    }
    let t = Tree { p, left: Mutex::new(Left { busy: 1, ..Left::default() }), more: Condvar::new(), large: Mutex::new(()) };
    let read = t.open(from, to, meta)?;
    std::thread::scope(|s| {
        let others = std::thread::available_parallelism().map_or(1, usize::from).min(Tree::THREADS) - 1;
        for _ in 0..others {
            // A thread the system won't start is one fewer to share with.
            let _ = std::thread::Builder::new().spawn_scoped(s, || t.work());
        }
        t.done(t.fill(read, from, to));
        t.work();
    });
    let mut left = t.left.into_inner().unwrap();
    left.errors.sort();
    errors.append(&mut left.errors);
    if let Some(e) = left.end {
        return Err(e);
    }
    // Only now, as a folder has to be writable while things go into it, which also changes its
    // times. Those inside others come first, as the others may shut them away.
    for (dir, meta) in left.made.iter().rev() {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(meta.mode() & 0o7777));
        set_times(dir, meta);
    }
    Ok(())
}

/// Copies anything but a folder.
fn copy_leaf(from: &Path, to: &Path, meta: &fs::Metadata, p: &Progress) -> io::Result<()> {
    let kind = meta.file_type();
    if kind.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    if kind.is_file() {
        return copy_file(from, to, meta, p);
    }
    Err(io::Error::other("Devices, pipes and sockets can't be copied"))
}

/// A folder being copied by several threads. With small files most of the time goes on making
/// and naming them, one after another in any one folder, so each thread has a folder to itself.
struct Tree<'a> {
    p: &'a Progress,
    left: Mutex<Left>,
    /// Signalled when there's more to do, and when it's all done.
    more: Condvar,
    /// Held while copying a large file. Those go one at a time: the disk is what they wait for.
    large: Mutex<()>,
}

#[derive(Default)]
struct Left {
    /// Folders to copy, and where to.
    dirs: Vec<(PathBuf, PathBuf, fs::Metadata)>,
    /// Threads in the middle of a folder, where they may find more.
    busy: usize,
    /// The folders made so far, each after the one it's in.
    made: Vec<(PathBuf, fs::Metadata)>,
    errors: Vec<(PathBuf, String)>,
    /// What stopped the whole copy.
    end: Option<io::Error>,
}

impl Tree<'_> {
    const THREADS: usize = 4;
    const LARGE: u64 = 1 << 20;

    fn left(&self) -> MutexGuard<'_, Left> {
        self.left.lock().unwrap()
    }

    /// Copies folders until there are none left.
    fn work(&self) {
        let mut left = self.left();
        while left.end.is_none() {
            if let Some((from, to, meta)) = left.dirs.pop() {
                left.busy += 1;
                drop(left);
                self.done(match self.open(&from, &to, meta) {
                    Ok(read) => self.fill(read, &from, &to),
                    Err(e) => self.note(from, e),
                });
                left = self.left();
            } else if left.busy > 0 {
                left = self.more.wait(left).unwrap();
            } else {
                break;
            }
        }
    }

    /// Notes that this thread is through with a folder.
    fn done(&self, r: io::Result<()>) {
        let mut left = self.left();
        left.busy -= 1;
        if let Err(e) = r {
            left.end.get_or_insert(e);
        }
        if left.busy == 0 || left.end.is_some() {
            self.more.notify_all();
        }
    }

    /// Makes the copy of a folder, with nothing in it yet.
    fn open(&self, from: &Path, to: &Path, meta: fs::Metadata) -> io::Result<fs::ReadDir> {
        let read = fs::read_dir(from)?;
        fs::DirBuilder::new().mode(0o700).create(to)?;
        self.left().made.push((to.to_path_buf(), meta));
        Ok(read)
    }

    /// Copies what's in a folder. The folders in it are left for whoever is free first.
    fn fill(&self, read: fs::ReadDir, from: &Path, to: &Path) -> io::Result<()> {
        for item in read {
            self.p.check()?;
            if self.left().end.is_some() {
                return Ok(());
            }
            let item = match item {
                Ok(item) => item,
                Err(e) => return self.note(from.to_path_buf(), e),
            };
            let (child, to) = (item.path(), to.join(item.file_name()));
            let copied = item.metadata().and_then(|meta| {
                if meta.is_dir() {
                    self.left().dirs.push((child.clone(), to, meta));
                    self.more.notify_one();
                    return Ok(());
                }
                let _one = (meta.len() >= Self::LARGE).then(|| self.large.lock().unwrap());
                copy_leaf(&child, &to, &meta, self.p)
            });
            if let Err(e) = copied {
                self.note(child, e)?;
            }
        }
        Ok(())
    }

    /// Notes a problem with one item, or passes it on when there's no going on after it: a
    /// cancel, or a full disk.
    fn note(&self, path: PathBuf, e: io::Error) -> io::Result<()> {
        if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::StorageFull) {
            return Err(e);
        }
        self.left().errors.push((path, super::explain(&e)));
        Ok(())
    }
}

/// The most one kernel copy call moves, so progress and cancel stay quick on a slow disk.
const CHUNK: usize = 16 << 20;

fn copy_file(from: &Path, to: &Path, meta: &fs::Metadata, p: &Progress) -> io::Result<()> {
    p.at(from);
    let mut src = File::open(from)?;
    let mut dst = OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
    let done = copy_bytes(&mut src, &mut dst, meta.len(), p);
    if let Err(e) = done {
        drop(dst);
        let _ = fs::remove_file(to);
        return Err(e);
    }
    copy_attrs(&src, &dst);
    let _ = dst.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o7777));
    drop(dst);
    set_times(to, meta);
    Ok(())
}

fn copy_bytes(src: &mut File, dst: &mut File, len: u64, p: &Progress) -> io::Result<()> {
    const FICLONE: libc::c_ulong = 0x4004_9409;
    // Shares the blocks on file systems that can (Btrfs, XFS): done at once, using no space.
    if len > 0 && unsafe { libc::ioctl(dst.as_raw_fd(), FICLONE, src.as_raw_fd()) } == 0 {
        p.done.fetch_add(len, Relaxed);
        return Ok(());
    }
    let mut moved = 0u64;
    loop {
        p.check()?;
        let n = unsafe { libc::copy_file_range(src.as_raw_fd(), std::ptr::null_mut(), dst.as_raw_fd(), std::ptr::null_mut(), CHUNK, 0) };
        match n {
            0 if moved > 0 || len == 0 => return Ok(()),
            // Nothing from a file that says it has bytes, as in /proc: read it instead.
            0 => break,
            n if n > 0 => {
                moved += n as u64;
                p.done.fetch_add(n as u64, Relaxed);
            }
            _ => {
                let e = io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(libc::EXDEV | libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP | libc::EPERM | libc::EBADF) if moved == 0 => break,
                    Some(libc::EINTR) => {}
                    _ => return Err(e),
                }
            }
        }
    }
    let mut buf = vec![0u8; 1 << 20];
    loop {
        p.check()?;
        let n = match src.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.raw_os_error() == Some(libc::EINTR) => continue,
            Err(e) => return Err(e),
        };
        dst.write_all(&buf[..n])?;
        p.done.fetch_add(n as u64, Relaxed);
    }
}

/// Copies the user's own extended attributes (where a download came from, tags other programs
/// keep). A disk that has none just doesn't get them.
fn copy_attrs(src: &File, dst: &File) {
    let (a, b) = (src.as_raw_fd(), dst.as_raw_fd());
    let len = unsafe { libc::flistxattr(a, std::ptr::null_mut(), 0) };
    if len <= 0 {
        return;
    }
    let mut names = vec![0u8; len as usize];
    let len = unsafe { libc::flistxattr(a, names.as_mut_ptr().cast(), names.len()) };
    if len <= 0 {
        return;
    }
    for name in names[..len as usize].split(|b| *b == 0).filter(|n| n.starts_with(b"user.")) {
        let Ok(name) = CString::new(name) else { continue };
        let n = unsafe { libc::fgetxattr(a, name.as_ptr(), std::ptr::null_mut(), 0) };
        if n < 0 {
            continue;
        }
        let mut value = vec![0u8; n as usize];
        let n = unsafe { libc::fgetxattr(a, name.as_ptr(), value.as_mut_ptr().cast(), value.len()) };
        if n >= 0 {
            unsafe { libc::fsetxattr(b, name.as_ptr(), value.as_ptr().cast(), n as usize, 0) };
        }
    }
}

fn set_times(path: &Path, meta: &fs::Metadata) {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else { return };
    let times = [
        libc::timespec { tv_sec: meta.atime(), tv_nsec: meta.atime_nsec() },
        libc::timespec { tv_sec: meta.mtime(), tv_nsec: meta.mtime_nsec() },
    ];
    unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) };
}

/// Moves items to the trash.
pub fn trash_all(paths: &[PathBuf], p: &Progress) -> Report {
    let mut r = Report::default();
    p.items.store(paths.len() as u64, Relaxed);
    for path in paths {
        if p.check().is_err() {
            r.cancelled = true;
            break;
        }
        p.at(path);
        match trash::trash(path) {
            Ok(t) => r.steps.push(Step::Trashed(t)),
            Err(e) => r.fail(path, &e),
        }
        p.items_done.fetch_add(1, Relaxed);
    }
    r
}

/// Deletes items for good. Items inside a trash folder take their info files with them.
pub fn delete_all(paths: &[PathBuf], p: &Progress) -> Report {
    let mut r = Report::default();
    let (_, items) = measure(paths, &|| p.cancelled());
    p.items.store(items, Relaxed);
    for path in paths {
        let info = trash::is_in_trash(path).then(|| trash::find(path)).flatten().map(|t| t.info);
        match remove_counted(path, None, Some(p)) {
            Ok(()) => {
                if let Some(info) = info {
                    let _ = fs::remove_file(info);
                }
            }
            Err(e) => r.fail(path, &e),
        }
        if r.cancelled {
            break;
        }
    }
    r
}

/// Puts trashed files (paths inside a trash folder) back where they were.
pub fn restore_all(files: &[PathBuf], p: &Progress) -> Report {
    let mut r = Report::default();
    p.items.store(files.len() as u64, Relaxed);
    for file in files {
        if p.check().is_err() {
            r.cancelled = true;
            break;
        }
        match trash::find(file) {
            Some(t) => match trash::restore(&t) {
                Ok(to) => {
                    r.steps.push(Step::Made(to.clone()));
                    r.landed.push(to);
                }
                Err(e) => r.fail(&t.origin, &e),
            },
            None => r.errors.push((file.clone(), "Its original place isn't known".into())),
        }
        p.items_done.fetch_add(1, Relaxed);
    }
    r
}

pub fn make_dir(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let to = dir.join(name);
    fs::create_dir(&to)?;
    Ok(to)
}

/// A new file in `dir`, empty or copied from a template.
pub fn make_file(dir: &Path, name: &str, template: Option<&Path>) -> io::Result<PathBuf> {
    let to = dir.join(name);
    let mut f = OpenOptions::new().write(true).create_new(true).open(&to)?;
    if let Some(t) = template {
        let copied = File::open(t).and_then(|mut src| io::copy(&mut src, &mut f));
        if let Err(e) = copied {
            let _ = fs::remove_file(&to);
            return Err(e);
        }
    }
    Ok(to)
}

/// Renames many items as one change. Names can trade places: every item steps aside first when
/// a target is another item's current name.
pub fn rename_all(pairs: &[(PathBuf, PathBuf)]) -> Report {
    let mut r = Report::default();
    let pairs: Vec<_> = pairs.iter().filter(|(a, b)| a != b).collect();
    let from: HashSet<&Path> = pairs.iter().map(|(from, _)| from.as_path()).collect();
    let clash = pairs.iter().any(|(_, to)| from.contains(to.as_path()));
    if !clash {
        for (from, to) in pairs {
            match rename_new(from, to) {
                Ok(()) => {
                    r.steps.push(Step::Move { from: from.clone(), to: to.clone() });
                    r.landed.push(to.clone());
                }
                Err(e) => r.fail(from, &e),
            }
        }
        return r;
    }
    let mut aside = Vec::new();
    for (from, to) in pairs {
        let tmp = part_name(from);
        match rename_new(from, &tmp) {
            Ok(()) => aside.push((from, tmp, to)),
            Err(e) => r.fail(from, &e),
        }
    }
    // Undone as two moves through the same spare names, so a swap swaps back.
    let mut second = Vec::new();
    for (from, tmp, to) in aside {
        match rename_new(&tmp, to) {
            Ok(()) => {
                r.steps.push(Step::Move { from: from.clone(), to: tmp.clone() });
                second.push(Step::Move { from: tmp, to: to.clone() });
                r.landed.push(to.clone());
            }
            Err(e) => {
                r.fail(from, &e);
                let _ = rename_new(&tmp, from);
            }
        }
    }
    r.steps.append(&mut second);
    r
}

/// Changes permission bits, noting the old ones. `mask` picks the bits `mode` sets; with
/// `recursive`, folders also keep the execute bit wherever they gain read.
pub fn set_mode(path: &Path, mode: u32, mask: u32, recursive: bool, p: &Progress) -> Report {
    let mut r = Report::default();
    let mut stack = vec![path.to_path_buf()];
    while let Some(at) = stack.pop() {
        if p.check().is_err() {
            r.cancelled = true;
            break;
        }
        let Ok(meta) = at.symlink_metadata() else { continue };
        if meta.file_type().is_symlink() && at != path {
            continue;
        }
        let old = at.metadata().map_or(meta.mode(), |m| m.mode()) & 0o7777;
        let mut new = old & !mask | mode & mask;
        if recursive && meta.is_dir() {
            new |= (new & 0o444) >> 2;
        }
        if new != old {
            match fs::set_permissions(&at, fs::Permissions::from_mode(new)) {
                Ok(()) => r.steps.push(Step::Mode { path: at.clone(), old, new }),
                Err(e) => r.fail(&at, &e),
            }
        }
        if recursive
            && meta.is_dir()
            && let Ok(d) = fs::read_dir(&at)
        {
            stack.extend(d.flatten().map(|i| i.path()));
        }
    }
    r
}

/// Reverses steps, last one first, and returns the steps that would do them again.
pub fn reverse(steps: &[Step], p: &Progress) -> Report {
    let mut r = Report::default();
    p.items.store(steps.len() as u64, Relaxed);
    for step in steps.iter().rev() {
        if p.check().is_err() {
            r.cancelled = true;
            break;
        }
        let land = |r: &mut Report, to: &Path| {
            if !super::display_name(to).ends_with(".part") {
                r.landed.push(to.to_path_buf());
            }
        };
        match step {
            Step::Move { from, to } => {
                if let Some(dir) = from.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                match relocate(to, from, p) {
                    Ok(()) => {
                        r.steps.push(Step::Move { from: to.clone(), to: from.clone() });
                        land(&mut r, from);
                    }
                    Err(e) => r.fail(to, &e),
                }
            }
            Step::Made(path) => match trash::trash(path) {
                Ok(t) => r.steps.push(Step::Trashed(t)),
                Err(e) => r.fail(path, &e),
            },
            Step::Trashed(t) => match trash::restore(t) {
                Ok(to) => {
                    r.steps.push(Step::Made(to.clone()));
                    land(&mut r, &to);
                }
                Err(e) => r.fail(&t.origin, &e),
            },
            Step::Mode { path, old, new } => match fs::set_permissions(path, fs::Permissions::from_mode(*old)) {
                Ok(()) => r.steps.push(Step::Mode { path: path.clone(), old: *new, new: *old }),
                Err(e) => r.fail(path, &e),
            },
        }
        p.items_done.fetch_add(1, Relaxed);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    fn never(_: &Conflict) -> (Answer, bool) {
        panic!("no conflict expected")
    }

    fn read(p: &Path) -> String {
        fs::read_to_string(p).unwrap()
    }

    #[test]
    fn copies_a_tree_with_links_modes_and_times() {
        let t = Temp::new();
        let a = t.file("src/a.sh", "run");
        fs::set_permissions(&a, fs::Permissions::from_mode(0o750)).unwrap();
        t.file("src/deep/b.txt", &"x".repeat(3_000_000));
        std::os::unix::fs::symlink("a.sh", t.0.join("src/link")).unwrap();
        let to = t.dir("to");
        let p = Progress::default();
        let r = transfer(Verb::Copy, &[t.0.join("src")], &to, &p, &mut never);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.landed, [to.join("src")]);
        assert_eq!(read(&to.join("src/deep/b.txt")).len(), 3_000_000);
        assert_eq!(fs::read_link(to.join("src/link")).unwrap(), PathBuf::from("a.sh"));
        let (m, n) = (a.metadata().unwrap(), to.join("src/a.sh").metadata().unwrap());
        assert_eq!((m.mode(), m.mtime()), (n.mode(), n.mtime()));
        assert_eq!(p.done.load(Relaxed), 3_000_003);
        assert!(fs::read_dir(&to).unwrap().count() == 1, "no part files left");
    }

    #[test]
    fn copies_folders_of_many_small_files() {
        let t = Temp::new();
        let src = t.dir("src");
        for i in 0..2600 {
            t.file(&format!("src/{}/{i}.txt", i % 7), &i.to_string());
        }
        let shut = t.file("src/3/shut.txt", "x");
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        fs::set_permissions(src.join("5"), fs::Permissions::from_mode(0o500)).unwrap();
        let old = src.join("5").metadata().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let to = t.dir("to");
        let p = Progress::default();
        let r = transfer(Verb::Copy, std::slice::from_ref(&src), &to, &p, &mut never);
        // Someone who may read everything has no problem with the shut one.
        let failed: Vec<_> = r.errors.iter().map(|(p, _)| p.clone()).collect();
        assert!(failed == [shut] || unsafe { libc::getuid() } == 0, "{failed:?}");
        for i in 0..2600 {
            assert_eq!(read(&to.join(format!("src/{}/{i}.txt", i % 7))), i.to_string());
        }
        let new = to.join("src/5").metadata().unwrap();
        assert_eq!((old.mode(), old.mtime(), old.mtime_nsec()), (new.mode(), new.mtime(), new.mtime_nsec()));

        // Stopping part of the way leaves nothing behind.
        let p = Progress::default();
        let r = std::thread::scope(|s| {
            let work = s.spawn(|| transfer(Verb::Copy, std::slice::from_ref(&src), &t.dir("other"), &p, &mut never));
            while p.done.load(Relaxed) == 0 && !work.is_finished() {
                std::hint::spin_loop();
            }
            p.cancel.store(true, Relaxed);
            work.join().unwrap()
        });
        assert!(r.cancelled);
        assert_eq!(fs::read_dir(t.0.join("other")).unwrap().count(), 0);
        for at in [src, to.join("src")] {
            fs::set_permissions(at.join("5"), fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    #[test]
    fn copying_in_place_marks_the_copy() {
        let t = Temp::new();
        let a = t.file("a.tar.gz", "1");
        let p = Progress::default();
        for want in ["a (copy).tar.gz", "a (copy 2).tar.gz"] {
            let r = transfer(Verb::Copy, std::slice::from_ref(&a), &t.0, &p, &mut never);
            assert_eq!(r.landed, [t.0.join(want)]);
        }
        let r = transfer(Verb::Copy, &[t.0.join("a (copy).tar.gz")], &t.0, &p, &mut never);
        assert_eq!(r.landed, [t.0.join("a (copy 3).tar.gz")]);
    }

    #[test]
    fn a_folder_never_goes_into_itself() {
        let t = Temp::new();
        t.file("dir/keep.txt", "k");
        let inner = t.dir("dir/inner");
        for verb in [Verb::Copy, Verb::Move] {
            let r = transfer(verb, &[t.0.join("dir")], &inner, &Progress::default(), &mut never);
            assert_eq!(r.errors.len(), 1);
        }
        assert!(t.0.join("dir/keep.txt").exists());
        assert_eq!(fs::read_dir(&inner).unwrap().count(), 0);
    }

    #[test]
    fn a_child_never_replaces_its_own_folder() {
        let t = Temp::new();
        let child = t.file("same/same", "inner");
        let r = transfer(Verb::Move, std::slice::from_ref(&child), &t.0, &Progress::default(), &mut |_| (Answer::Replace, false));
        assert_eq!(r.errors.len(), 1);
        assert_eq!(read(&child), "inner");
    }

    #[test]
    fn conflicts_keep_skip_and_merge() {
        let t = Temp::new();
        let a = t.file("from/a.txt", "new");
        t.file("to/a.txt", "old");
        let to = t.0.join("to");
        let r = transfer(Verb::Copy, std::slice::from_ref(&a), &to, &Progress::default(), &mut |c| {
            assert!(!c.merge);
            (Answer::Skip, false)
        });
        assert_eq!((r.skipped, read(&to.join("a.txt")).as_str()), (1, "old"));
        let r = transfer(Verb::Copy, &[a], &to, &Progress::default(), &mut |_| (Answer::KeepBoth, false));
        assert_eq!(r.landed, [to.join("a (2).txt")]);

        t.file("x/dir/one", "1");
        t.file("x/dir/two", "2");
        t.file("y/dir/two", "keep");
        let r = transfer(Verb::Move, &[t.0.join("x/dir")], &t.0.join("y"), &Progress::default(), &mut |c| {
            if c.merge { (Answer::Replace, false) } else { (Answer::Skip, true) }
        });
        assert_eq!(r.skipped, 1);
        assert_eq!(read(&t.0.join("y/dir/one")), "1");
        assert_eq!(read(&t.0.join("y/dir/two")), "keep");
        assert!(t.0.join("x/dir/two").exists(), "a skipped file stays where it was");
    }

    #[test]
    fn moves_undo_and_redo() {
        let t = Temp::new();
        let a = t.file("a.txt", "a");
        let to = t.dir("to");
        let r = transfer(Verb::Move, std::slice::from_ref(&a), &to, &Progress::default(), &mut never);
        assert!(!a.exists() && to.join("a.txt").exists());
        let back = reverse(&r.steps, &Progress::default());
        assert!(a.exists() && !to.join("a.txt").exists());
        reverse(&back.steps, &Progress::default());
        assert!(!a.exists() && to.join("a.txt").exists());
    }

    #[test]
    fn names_can_swap_and_swap_back() {
        let t = Temp::new();
        let (a, b) = (t.file("a", "A"), t.file("b", "B"));
        let r = rename_all(&[(a.clone(), b.clone()), (b.clone(), a.clone())]);
        assert!(r.errors.is_empty());
        assert_eq!((read(&a), read(&b)), ("B".into(), "A".into()));
        let back = reverse(&r.steps, &Progress::default());
        assert!(back.errors.is_empty(), "{:?}", back.errors);
        assert_eq!((read(&a), read(&b)), ("A".into(), "B".into()));
    }

    #[test]
    fn renaming_never_overwrites() {
        let t = Temp::new();
        let (a, b) = (t.file("a", "A"), t.file("b", "B"));
        let r = rename_all(&[(a.clone(), b.clone())]);
        assert_eq!(r.errors.len(), 1);
        assert_eq!((read(&a), read(&b)), ("A".into(), "B".into()));
    }

    #[test]
    fn deleting_a_link_leaves_its_target() {
        let t = Temp::new();
        t.file("real/file", "x");
        let link = t.0.join("link");
        std::os::unix::fs::symlink(t.0.join("real"), &link).unwrap();
        let r = delete_all(std::slice::from_ref(&link), &Progress::default());
        assert!(r.errors.is_empty());
        assert!(link.symlink_metadata().is_err() && t.0.join("real/file").exists());
    }

    #[test]
    fn deletes_read_only_folders_it_owns() {
        let t = Temp::new();
        t.file("cache/mod/file", "x");
        fs::set_permissions(t.0.join("cache/mod"), fs::Permissions::from_mode(0o500)).unwrap();
        let r = delete_all(&[t.0.join("cache")], &Progress::default());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(!t.0.join("cache").exists());
    }

    #[test]
    fn cancelling_leaves_no_partial_copy() {
        let t = Temp::new();
        let a = t.file("a.bin", &"x".repeat(100_000));
        let to = t.dir("to");
        let p = Progress::default();
        p.cancel.store(true, Relaxed);
        let r = transfer(Verb::Copy, &[a], &to, &p, &mut never);
        assert!(r.cancelled);
        assert_eq!(fs::read_dir(&to).unwrap().count(), 0);
    }

    #[test]
    fn permissions_change_and_undo() {
        let t = Temp::new();
        let f = t.file("d/f", "");
        fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(t.0.join("d"), fs::Permissions::from_mode(0o700)).unwrap();
        let r = set_mode(&t.0.join("d"), 0o044, 0o044, true, &Progress::default());
        let mode = |p: &Path| p.metadata().unwrap().mode() & 0o777;
        assert_eq!((mode(&f), mode(&t.0.join("d"))), (0o644, 0o755));
        reverse(&r.steps, &Progress::default());
        assert_eq!((mode(&f), mode(&t.0.join("d"))), (0o600, 0o700));
    }

    #[test]
    fn templates_fill_new_files() {
        let t = Temp::new();
        let tpl = t.file("tpl.txt", "hello");
        let f = make_file(&t.0, "new.txt", Some(&tpl)).unwrap();
        assert_eq!(read(&f), "hello");
        assert!(make_file(&t.0, "new.txt", None).is_err(), "never overwrites");
    }
}
