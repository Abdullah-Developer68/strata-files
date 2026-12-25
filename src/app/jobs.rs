//! Changes to files: started here, run on their own threads, undone from here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use rune::Tx;

use super::pane::Location;
use super::show::{Confirm, Dialog, Naming, Password, Sure, field};
use super::{Carrying, Dragged, Files};
use crate::fs::archive::NEEDS_PASSWORD;
use crate::fs::entry::plural;
use crate::fs::ops::{self, Answer, Conflict, Progress, Report, Step, Verb};
use crate::fs::{self, places, trash};

/// Work that ends sooner than this isn't worth a card.
pub const BLINK: Duration = Duration::from_millis(350);

/// An operation that's running.
pub struct Op {
    pub id: u64,
    pub title: String,
    pub progress: Arc<Progress>,
    pub started: Instant,
}

/// Something that can be undone.
#[derive(Clone, Debug)]
pub struct Change {
    /// `Move`, `Rename`…, completing “Undo”.
    pub label: String,
    pub steps: Vec<Step>,
}

/// How a finished change is announced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Say {
    Nothing,
    /// Only the undo offer matters: the new name is on screen.
    Renamed,
    Moved,
    Copied,
    Trashed,
    Deleted,
    Restored,
    Made(&'static str),
}

/// An operation waiting to hear what to do about a name that's taken.
pub struct Ask {
    pub conflict: Conflict,
    pub reply: Sender<(Answer, bool)>,
    pub all: bool,
}

pub type Asker<'a> = &'a mut dyn FnMut(&Conflict) -> (Answer, bool);

impl Files {
    /// Runs a change on its own thread, with progress, conflicts, undo and an announcement.
    pub fn change(
        &mut self,
        say: Say,
        label: &str,
        title: &str,
        touched: Vec<PathBuf>,
        job: impl FnOnce(&Progress, Asker) -> Report + Send + 'static,
    ) {
        let id = self.id();
        let progress = Arc::new(Progress::default());
        self.ops.push(Op { id, title: title.to_owned(), progress: progress.clone(), started: Instant::now() });
        let mail = self.mail.clone();
        let label = label.to_owned();
        let inline = self.inline;
        self.work(
            "change",
            move || {
                let mut ask = |c: &Conflict| {
                    if inline {
                        return (Answer::KeepBoth, false);
                    }
                    let (reply, heard) = channel();
                    let conflict = c.clone();
                    mail.post(move |s, _| s.asks.push(Ask { conflict, reply, all: false }));
                    // The window closing counts as a cancel.
                    heard.recv().unwrap_or((Answer::Cancel, false))
                };
                job(&progress, &mut ask)
            },
            move |s, report, _| {
                s.ops.retain(|o| o.id != id);
                s.finished(say, label, report, &touched);
            },
        );
    }

    fn finished(&mut self, say: Say, label: String, r: Report, touched: &[PathBuf]) {
        self.follow(&r.steps);
        let n = r.landed.len().max(r.steps.iter().filter(|s| !matches!(s, Step::Mode { .. })).count());
        let one = match (r.landed.as_slice(), r.steps.as_slice()) {
            ([p], _) => Some(fs::display_name(p)),
            ([], [Step::Trashed(t)]) => Some(fs::display_name(&t.origin)),
            _ => None,
        };
        let what = one.map_or_else(|| plural(n, "item"), |n| format!("“{n}”"));
        let undoable = !r.steps.is_empty();
        if undoable {
            self.undo.push(Change { label, steps: r.steps });
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        // New things in the folder on screen end up selected.
        let here = self.pane().loc.dir().map(Path::to_path_buf);
        let landed: Vec<PathBuf> = r.landed.iter().filter(|p| p.parent() == here.as_deref()).cloned().collect();
        if !landed.is_empty() {
            self.pane_mut().pending = landed;
        }
        self.report_errors(&r.errors);
        let stopped = if r.cancelled { " before it was cancelled" } else { "" };
        if undoable || say == Say::Deleted {
            match say {
                Say::Nothing => {}
                Say::Renamed => self.toast_undo(if n == 1 { format!("Renamed to {what}") } else { format!("Renamed {what}") }),
                Say::Moved => self.toast_undo(format!("Moved {what}{stopped}")),
                Say::Copied => self.toast_undo(format!("Copied {what}{stopped}")),
                Say::Trashed => self.toast_undo(format!("Moved {what} to the trash{stopped}")),
                Say::Restored => self.toast_undo(format!("Restored {what}")),
                Say::Made(verb) => self.toast_undo(format!("{verb} {what}")),
                Say::Deleted if r.errors.is_empty() && !r.cancelled => self.toast("Deleted permanently"),
                Say::Deleted => {}
            }
        } else if r.cancelled {
            self.toast("Cancelled");
        }
        // Views of these folders show the change even where the disk can't be watched.
        let _ = touched;
        self.refresh();
    }

    pub fn report_errors(&mut self, errors: &[(PathBuf, String)]) {
        match errors {
            [] => {}
            [(p, why)] => self.toast_bad(format!("“{}”: {why}", fs::display_name(p))),
            many => {
                self.dialog = Some(Dialog::Problems { title: format!("{} couldn't be finished", plural(many.len(), "item")), items: many.to_vec() });
            }
        }
    }

    /// Stars, tags and open folders follow what moved.
    fn follow(&mut self, steps: &[Step]) {
        let mut marked = false;
        for s in steps {
            if let Step::Move { from, to } = s {
                marked |= self.marks.moved(from, to);
                for p in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
                    if let Location::Dir(d) = &p.loc
                        && let Ok(rest) = d.strip_prefix(from)
                    {
                        let new = if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) };
                        p.loc = Location::Dir(new);
                    }
                }
            }
        }
        if marked {
            self.save_marks();
        }
    }

    pub fn undo_last(&mut self) {
        let Some(c) = self.undo.pop() else { return self.toast("Nothing to undo") };
        self.reverse(c, true);
    }

    pub fn redo_last(&mut self) {
        let Some(c) = self.redo.pop() else { return self.toast("Nothing to redo") };
        self.reverse(c, false);
    }

    fn reverse(&mut self, c: Change, undoing: bool) {
        self.toasts.iter_mut().for_each(|t| t.undo = false);
        let id = self.id();
        let progress = Arc::new(Progress::default());
        let word = if undoing { "Undoing" } else { "Redoing" };
        self.ops.push(Op { id, title: format!("{word} {}", c.label.to_lowercase()), progress: progress.clone(), started: Instant::now() });
        let label = c.label.clone();
        self.work(
            "reverse",
            move || ops::reverse(&c.steps, &progress),
            move |s, r, _| {
                s.ops.retain(|o| o.id != id);
                s.follow(&r.steps);
                let done = !r.steps.is_empty();
                let here = s.pane().loc.dir().map(Path::to_path_buf);
                let landed: Vec<PathBuf> = r.landed.iter().filter(|p| p.parent() == here.as_deref()).cloned().collect();
                if !landed.is_empty() {
                    s.pane_mut().pending = landed;
                }
                s.report_errors(&r.errors);
                if done {
                    s.toast(format!("{} {}", if undoing { "Undid" } else { "Redid" }, label.to_lowercase()));
                    let back = Change { label, steps: r.steps };
                    if undoing { s.redo.push(back) } else { s.undo.push(back) }
                }
                s.refresh();
            },
        );
    }

    /// Tells the operation in front what to do about a taken name.
    pub fn answer(&mut self, a: Answer) {
        if !self.asks.is_empty() {
            let ask = self.asks.remove(0);
            let _ = ask.reply.send((a, ask.all));
        }
    }

    pub fn cancel_op(&mut self, id: u64) {
        if let Some(o) = self.ops.iter().find(|o| o.id == id) {
            o.progress.cancel.store(true, Relaxed);
        }
    }

    // ---- The changes themselves ----

    pub fn transfer(&mut self, verb: Verb, sources: Vec<PathBuf>, dest: PathBuf) {
        if sources.is_empty() {
            return;
        }
        let what = if sources.len() == 1 { format!("“{}”", fs::display_name(&sources[0])) } else { plural(sources.len(), "item") };
        let to = Location::Dir(dest.clone()).title();
        let (say, label, title) = match verb {
            Verb::Copy => (Say::Copied, "Copy", format!("Copying {what} to “{to}”")),
            Verb::Move => (Say::Moved, "Move", format!("Moving {what} to “{to}”")),
            Verb::Link => (Say::Made("Linked"), "Link", format!("Linking {what}")),
        };
        self.change(say, label, &title, vec![dest.clone()], move |p, ask| {
            // From the trash back to a folder is a restore to a place of the user's choosing.
            let r = ops::transfer(verb, &sources, &dest, p, ask);
            if verb == Verb::Move {
                for s in r.steps.iter() {
                    if let Step::Move { from, .. } = s
                        && trash::is_in_trash(from)
                        && let (Some(name), Some(root)) = (from.file_name(), from.parent().and_then(Path::parent))
                    {
                        let mut info = name.to_owned();
                        info.push(".trashinfo");
                        let _ = std::fs::remove_file(root.join("info").join(info));
                    }
                }
            }
            r
        });
    }

    pub fn create(&mut self, name: String, make: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static) {
        self.change(Say::Nothing, "New item", &format!("Creating “{name}”"), vec![], move |_, _| {
            let mut r = Report::default();
            match make() {
                Ok(p) => {
                    r.steps.push(Step::Made(p.clone()));
                    r.landed.push(p);
                }
                Err(e) => r.errors.push((PathBuf::from(name), fs::explain(&e))),
            }
            r
        });
    }

    /// Makes a folder and moves the selection into it, as one change.
    pub fn gather(&mut self, dir: PathBuf, name: String, items: Vec<PathBuf>) {
        self.change(Say::Moved, "New folder with selection", &format!("Moving to “{name}”"), vec![], move |p, ask| match ops::make_dir(&dir, &name) {
            Ok(to) => {
                let mut r = ops::transfer(Verb::Move, &items, &to, p, ask);
                r.steps.insert(0, Step::Made(to.clone()));
                r.landed = vec![to];
                r
            }
            Err(e) => Report { errors: vec![(dir.join(name), fs::explain(&e))], ..Report::default() },
        });
    }

    pub fn trash(&mut self, items: Vec<PathBuf>) {
        if items.is_empty() {
            return;
        }
        if self.prefs.confirm_trash {
            let what = describe(&items);
            self.dialog = Some(Dialog::Confirm(Confirm {
                title: format!("Move {what} to the trash?"),
                body: "You can put it back from the trash, or undo with Ctrl+Z.".into(),
                button: "Move to trash",
                danger: false,
                what: Sure::Trash(items),
            }));
            return;
        }
        self.trash_now(items);
    }

    fn trash_now(&mut self, items: Vec<PathBuf>) {
        self.select_after(&items);
        self.change(Say::Trashed, "Move to trash", "Moving to the trash", vec![], move |p, _| ops::trash_all(&items, p));
    }

    pub fn delete(&mut self, items: Vec<PathBuf>) {
        if items.is_empty() {
            return;
        }
        self.dialog = Some(Dialog::Confirm(Confirm {
            title: format!("Delete {} permanently?", describe(&items)),
            body: "This can't be undone.".into(),
            button: "Delete",
            danger: true,
            what: Sure::Delete(items),
        }));
    }

    pub fn empty_trash(&mut self) {
        self.dialog = Some(Dialog::Confirm(Confirm {
            title: "Empty the trash?".into(),
            body: "Everything in it is deleted permanently. This can't be undone.".into(),
            button: "Empty trash",
            danger: true,
            what: Sure::EmptyTrash,
        }));
    }

    pub fn confirmed(&mut self, tx: &mut Tx) {
        let Some(Dialog::Confirm(c)) = self.dialog.take() else { return };
        tx.blur();
        match c.what {
            Sure::Trash(v) => self.trash_now(v),
            Sure::Delete(v) => {
                self.select_after(&v);
                self.change(Say::Deleted, "Delete", "Deleting", vec![], move |p, _| ops::delete_all(&v, p));
            }
            Sure::EmptyTrash => {
                self.change(Say::Deleted, "Empty trash", "Emptying the trash", vec![], |p, _| {
                    let items: Vec<PathBuf> = trash::items().into_iter().map(|t| t.file).collect();
                    ops::delete_all(&items, p)
                });
            }
            Sure::CloseWindow => {
                for o in &self.ops {
                    o.progress.cancel.store(true, Relaxed);
                }
                tx.close_window();
            }
        }
    }

    pub fn restore(&mut self, items: Vec<PathBuf>) {
        self.change(Say::Restored, "Restore", "Restoring", vec![], move |p, _| ops::restore_all(&items, p));
    }

    /// When the selection is about to go, the cursor moves to its neighbour.
    fn select_after(&mut self, going: &[PathBuf]) {
        let p = self.pane_mut();
        let all: HashSet<&Path> = going.iter().map(PathBuf::as_path).collect();
        let mut going = p.visible(going);
        going.retain(|p| all.contains(p));
        let gone = |i: &usize| p.at(*i).is_some_and(|e| going.contains(e.path.as_path()));
        let Some(last) = (0..p.shown.len()).rev().find(gone) else { return };
        let next = (last + 1..p.shown.len()).chain((0..last).rev()).find(|i| !gone(i)).and_then(|i| p.at(i)).map(|e| e.path.clone());
        p.pending = next.into_iter().collect();
    }

    pub fn extract(&mut self, archive: PathBuf, dir: PathBuf, password: Option<String>) {
        let title = format!("Extracting “{}”", fs::display_name(&archive));
        let id = self.id();
        let progress = Arc::new(Progress::default());
        self.ops.push(Op { id, title, progress: progress.clone(), started: Instant::now() });
        let (a, d, wrong) = (archive.clone(), dir.clone(), password.is_some());
        self.work(
            "extract",
            move || fs::archive::extract(&a, &d, password.as_deref(), &progress),
            move |s, r, _| {
                s.ops.retain(|o| o.id != id);
                if r.errors.first().is_some_and(|(_, why)| why == NEEDS_PASSWORD) {
                    s.dialog = Some(Dialog::Password(Password { archive, dir, edit: field("", None), wrong }));
                    return;
                }
                s.finished(Say::Made("Extracted"), "Extract".into(), r, &[]);
            },
        );
    }

    /// Files dropped from this program or another: Ctrl copies, Shift moves, both link, and
    /// otherwise items move within a disk and copy between disks.
    pub fn drop_on(&mut self, files: Vec<PathBuf>, dest: Drop, ctrl: bool, shift: bool) {
        self.over = None;
        if files.is_empty() {
            return;
        }
        match dest {
            Drop::Trash => self.trash(files.into_iter().filter(|f| !trash::is_in_trash(f)).collect()),
            Drop::Star => {
                let new: Vec<PathBuf> = files.into_iter().filter(|f| !self.marks.stars.contains_key(f)).collect();
                self.toggle_star(&new);
            }
            Drop::Tag(i) => {
                let new: Vec<PathBuf> = files.into_iter().filter(|f| self.marks.tags_of(f) >> i & 1 == 0).collect();
                self.toggle_tag(&new, i);
            }
            Drop::Bookmarks => self.work(
                "bookmark",
                move || files.iter().filter(|f| f.is_dir()).try_for_each(|f| places::add_bookmark(f)),
                |s, r, _| s.places_changed(r),
            ),
            Drop::Dir(dir) => {
                let verb = match (ctrl, shift) {
                    (true, true) => Some(Verb::Link),
                    (true, false) => Some(Verb::Copy),
                    (false, true) => Some(Verb::Move),
                    (false, false) => None,
                };
                if let Some(v) = verb {
                    return self.transfer(v, files, dir);
                }
                // Dropped back where they came from.
                if files.iter().all(|f| f.parent() == Some(&dir) || *f == dir) {
                    return;
                }
                self.work(
                    "disks",
                    move || {
                        use std::os::unix::fs::MetadataExt;
                        let dev = |p: &Path| p.symlink_metadata().map(|m| m.dev()).ok();
                        let here = dev(&dir);
                        let same = files.iter().all(|f| dev(f) == here);
                        (if same { Verb::Move } else { Verb::Copy }, files, dir)
                    },
                    |s, (verb, files, dir), _| s.transfer(verb, files, dir),
                );
            }
        }
    }

    pub fn places_changed(&mut self, r: std::io::Result<()>) {
        if let Err(e) = r {
            self.toast_bad(format!("Your bookmarks couldn't be saved: {}", fs::explain(&e)));
        }
        self.load_places();
    }

    // ---- Disks ----

    /// Opens a volume, mounting it first when it isn't.
    pub fn open_volume(&mut self, key: &str, tab: bool) {
        let Some(v) = self.volumes.iter().find(|v| v.key() == key).cloned() else { return };
        if let Some(m) = v.mount {
            return if tab { self.open_tab(Location::Dir(m), true) } else { self.go(Location::Dir(m)) };
        }
        let Some(device) = v.device else { return };
        let key = key.to_owned();
        self.busy.insert(key.clone());
        self.work(
            "mount",
            move || places::mount(&device),
            move |s, r, _| {
                s.busy.remove(&key);
                match r {
                    Ok(at) if tab => s.open_tab(Location::Dir(at), true),
                    Ok(at) => s.go(Location::Dir(at)),
                    Err(e) => s.toast_bad(format!("“{}” couldn't be mounted: {e}", v.name)),
                }
                s.load_places();
            },
        );
    }

    pub fn release_volume(&mut self, key: &str, eject: bool) {
        let Some(v) = self.volumes.iter().find(|v| v.key() == key).cloned() else { return };
        // Views on the disk would keep it busy.
        if let Some(m) = &v.mount {
            let inside: Vec<u32> =
                self.tabs.iter().flat_map(|t| &t.panes).filter(|p| p.loc.dir().is_some_and(|d| d.starts_with(m))).map(|p| p.id).collect();
            for id in inside {
                self.go_in(id, Location::Dir(fs::home()));
            }
        }
        let key = key.to_owned();
        self.busy.insert(key.clone());
        let name = v.name.clone();
        self.work(
            "unmount",
            move || places::unmount(&v, eject),
            move |s, r, _| {
                s.busy.remove(&key);
                match r {
                    Ok(()) if eject => s.toast(format!("“{name}” can be unplugged")),
                    Ok(()) => s.toast(format!("“{name}” was unmounted")),
                    Err(e) => s.toast_bad(format!("“{name}” couldn't be unmounted: {e}")),
                }
                s.load_places();
            },
        );
    }

    pub fn dragged(&self, path: &Path) -> Dragged {
        let p = self.pane();
        if p.selected.contains(path) { Dragged(p.chosen_paths()) } else { Dragged(vec![path.to_path_buf()]) }
    }

    /// Remembers what the system is dragging for this window.
    pub fn carry(&mut self, path: &Path) {
        self.carrying = Some(Carrying { files: self.dragged(path).0, first: self.pane().entry(path).cloned(), at: None });
    }

    pub fn new_folder(&mut self) {
        self.ask_name(Naming::Folder);
    }
}

/// Somewhere files can be dropped.
#[derive(Clone, Debug, PartialEq)]
pub enum Drop {
    Dir(PathBuf),
    Trash,
    Star,
    Tag(usize),
    Bookmarks,
}

fn describe(items: &[PathBuf]) -> String {
    if items.len() == 1 { format!("“{}”", fs::display_name(&items[0])) } else { plural(items.len(), "item") }
}
