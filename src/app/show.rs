//! What the dialogs, the palette and the details panel hold while they're open.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rune::{TextEdit, Tx};

use super::act::{self, Act};
use super::pane::Location;
use super::{Files, jobs};
use crate::fs::apps::{self, App};
use crate::fs::archive::Format;
use crate::fs::entry::{self, Entry};
use crate::fs::props::{self, Props};
use crate::fs::rename::{Case, Rule};
use crate::fs::{self, search};

pub enum Dialog {
    Palette(Palette),
    Name(Name),
    Batch(Batch),
    Compress(Compress),
    Password(Password),
    Properties(Box<Properties>),
    Confirm(Confirm),
    OpenWith(OpenWith),
    Connect(Connect),
    Preferences,
    Shortcuts(TextEdit),
    Usage(Usage),
    About,
    Problems { title: String, items: Vec<(PathBuf, String)> },
    QuickLook,
}

/// A text field that has the keyboard, with its text selected up to `upto`.
pub fn field(text: &str, upto: Option<usize>) -> TextEdit {
    let mut e = TextEdit::new(text);
    e.set_selection(0, upto.unwrap_or(text.len()));
    e.focused = true;
    e
}

/// The path bar while it's being typed in.
pub struct LocationEdit {
    pub edit: TextEdit,
    pub error: Option<String>,
    /// Folders that complete what's typed.
    pub hints: Vec<PathBuf>,
    pub picked: Option<usize>,
}

pub struct Renaming {
    pub path: PathBuf,
    pub edit: TextEdit,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Naming {
    Folder,
    /// A folder that takes the selection in.
    FolderWith(Vec<PathBuf>),
    File(Option<PathBuf>),
    Bookmark(PathBuf),
    /// Not a name: the pattern to select by.
    Pattern,
}

pub struct Name {
    pub what: Naming,
    pub dir: PathBuf,
    pub edit: TextEdit,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchMode {
    Template,
    Replace,
    Case,
}

pub struct Batch {
    pub items: Vec<Entry>,
    pub mode: BatchMode,
    pub pattern: TextEdit,
    pub start: u32,
    pub find: TextEdit,
    pub with: TextEdit,
    pub case: Case,
    pub names: Vec<String>,
    pub problem: Option<String>,
}

impl Batch {
    pub fn rule(&self) -> Rule {
        match self.mode {
            BatchMode::Template => Rule::Template { pattern: self.pattern.text.clone(), start: self.start },
            BatchMode::Replace => Rule::Replace { find: self.find.text.clone(), with: self.with.text.clone() },
            BatchMode::Case => Rule::Case(self.case),
        }
    }

    pub fn update(&mut self) {
        let items: Vec<&Entry> = self.items.iter().collect();
        self.names = fs::rename::preview(&items, &self.rule());
        self.problem = fs::rename::problem(&items, &self.names);
    }
}

pub struct Compress {
    pub items: Vec<PathBuf>,
    pub edit: TextEdit,
    pub format: Format,
    pub password: TextEdit,
    pub error: Option<String>,
}

pub struct Password {
    pub archive: PathBuf,
    pub dir: PathBuf,
    pub edit: TextEdit,
    pub wrong: bool,
}

pub struct Properties {
    pub items: Vec<Entry>,
    pub props: Option<Props>,
    /// Bytes and items, filled in as they're counted.
    pub size: (u64, u64),
    pub counting: bool,
    pub sums: Option<Vec<(&'static str, String)>>,
    pub summing: bool,
    pub app: Option<App>,
    pub space: Option<(u64, u64)>,
    pub stop: Arc<AtomicBool>,
}

impl Drop for Properties {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sure {
    Trash(Vec<PathBuf>),
    Delete(Vec<PathBuf>),
    EmptyTrash,
    CloseWindow,
}

pub struct Confirm {
    pub title: String,
    pub body: String,
    pub button: &'static str,
    pub danger: bool,
    pub what: Sure,
}

pub struct OpenWith {
    pub paths: Vec<PathBuf>,
    pub mime: &'static str,
    pub edit: TextEdit,
    pub suggested: Vec<App>,
    pub all: Vec<App>,
    pub picked: usize,
    pub always: bool,
}

impl OpenWith {
    /// The applications that match what's typed: the suggested ones first.
    pub fn results(&self) -> Vec<(&App, bool)> {
        let m = search::Matcher::new(&self.edit.text);
        let first = self.suggested.iter().map(|a| (a, true));
        let rest = self.all.iter().filter(|a| !self.suggested.iter().any(|s| s.id == a.id)).map(|a| (a, false));
        first.chain(rest).filter(|(a, _)| m.hits(&a.name)).collect()
    }
}

pub struct Connect {
    pub edit: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
}

pub struct Usage {
    pub dir: PathBuf,
    pub items: Option<Vec<(Entry, u64)>>,
    pub stop: Arc<AtomicBool>,
}

impl Drop for Usage {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// What the palette is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    Command,
    MoveTo(Vec<PathBuf>),
    CopyTo(Vec<PathBuf>),
    ExtractTo(PathBuf),
}

pub struct Palette {
    pub purpose: Purpose,
    pub edit: TextEdit,
    pub picked: usize,
    pub results: Vec<Choice>,
    /// Folders and files found below home for what's typed.
    pub found: Vec<Entry>,
    pub stop: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Act(Act),
    Go { loc: Location, label: String, detail: String },
    File(PathBuf),
}

/// More about one item, for the details panel and quick look.
pub struct Detail {
    pub path: PathBuf,
    pub modified: i64,
    pub props: Option<Props>,
    pub size: Option<(u64, u64)>,
    pub stop: Arc<AtomicBool>,
}

impl Drop for Detail {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

impl Files {
    /// The one item to say more about: the only one selected.
    pub fn subject(&self) -> Option<&Entry> {
        let p = self.pane();
        match p.selected.len() {
            1 => p.selected.iter().next().and_then(|s| p.entry(s)),
            0 if matches!(self.dialog, Some(Dialog::QuickLook)) => p.cursor.as_deref().and_then(|c| p.entry(c)),
            _ => None,
        }
    }

    /// Reads more about the subject when something shows it.
    pub(super) fn look_closer(&mut self) {
        if !self.prefs.details && !matches!(self.dialog, Some(Dialog::QuickLook)) {
            return;
        }
        let Some(e) = self.subject() else {
            self.detail = None;
            return;
        };
        if self.detail.as_ref().is_some_and(|d| d.path == e.path && d.modified == e.modified) {
            return;
        }
        let e = e.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.detail = Some(Detail { path: e.path.clone(), modified: e.modified, props: None, size: None, stop: stop.clone() });
        let (flag, item) = (stop.clone(), e.clone());
        let inline = self.inline;
        self.work(
            "detail",
            move || {
                if !inline {
                    // Passing over many items with the arrows reads only the one it stops on.
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
                if flag.load(Relaxed) { None } else { props::read(&item) }
            },
            move |s, props, _| {
                s.still = stop.load(Relaxed);
                if let Some(d) = s.detail.as_mut().filter(|_| !stop.load(Relaxed)) {
                    d.props = props;
                }
            },
        );
        if e.is_dir {
            let stop = self.detail.as_ref().map(|d| d.stop.clone()).unwrap_or_default();
            let flag = stop.clone();
            self.work(
                "measure",
                move || {
                    if !inline {
                        std::thread::sleep(std::time::Duration::from_millis(120));
                    }
                    fs::ops::measure(&[e.path], &|| flag.load(Relaxed))
                },
                move |s, size, _| {
                    s.still = stop.load(Relaxed);
                    if let Some(d) = s.detail.as_mut().filter(|_| !stop.load(Relaxed)) {
                        d.size = Some((size.0, size.1.saturating_sub(1)));
                    }
                },
            );
        }
    }

    pub fn close_dialog(&mut self, tx: &mut Tx) {
        self.dialog = None;
        tx.blur();
    }

    // ---- Names ----

    pub fn ask_name(&mut self, what: Naming) {
        let Some(dir) = self.pane().loc.dir().map(Path::to_path_buf).or_else(|| match &what {
            Naming::Bookmark(_) | Naming::Pattern => Some(fs::home()),
            _ => None,
        }) else {
            return self.toast_bad("New items can't be made here");
        };
        let edit = match &what {
            Naming::Folder => field("New folder", None),
            Naming::FolderWith(items) => field(&common_name(items, "New folder"), None),
            Naming::File(None) => field("New file.txt", Some(8)),
            Naming::File(Some(t)) => {
                let name = fs::display_name(t);
                let stem = fs::split_ext(&name).0.len();
                field(&name, Some(stem))
            }
            Naming::Bookmark(p) => {
                let label = self.bookmarks.iter().find(|b| b.path == *p).map_or_else(String::new, |b| b.label.clone());
                field(&label, None)
            }
            Naming::Pattern => field("*", None),
        };
        self.dialog = Some(Dialog::Name(Name { what, dir, edit, error: None }));
    }

    pub fn check_name(&mut self) {
        let taken = |s: &Files, d: &Name| {
            let to = d.dir.join(&d.edit.text);
            s.pane().loc.dir() == Some(&d.dir) && s.pane().all.iter().any(|e| e.path == to)
        };
        let Some(Dialog::Name(d)) = &self.dialog else { return };
        let error = match d.what {
            Naming::Bookmark(_) | Naming::Pattern => None,
            // Nothing typed yet isn't a mistake yet.
            _ if d.edit.text.is_empty() => None,
            _ => match fs::name_problem(&d.edit.text) {
                Some(p) => Some(p.to_owned()),
                None if taken(self, d) => Some("Something here already has that name".into()),
                None => None,
            },
        };
        if let Some(Dialog::Name(d)) = &mut self.dialog {
            d.error = error;
        }
    }

    pub fn submit_name(&mut self, tx: &mut Tx) {
        self.check_name();
        let Some(Dialog::Name(d)) = &self.dialog else { return };
        if d.error.is_some() || (d.edit.text.is_empty() && !matches!(d.what, Naming::Bookmark(_))) {
            return;
        }
        let (what, dir, name) = (d.what.clone(), d.dir.clone(), d.edit.text.clone());
        if what == Naming::Pattern {
            let n = self.pane_mut().select_matching(&name);
            if n == 0 {
                if let Some(Dialog::Name(d)) = &mut self.dialog {
                    d.error = Some("Nothing here matches".into());
                }
                return;
            }
            self.close_dialog(tx);
            return;
        }
        self.close_dialog(tx);
        match what {
            Naming::Folder => self.create(name.clone(), move || fs::ops::make_dir(&dir, &name)),
            Naming::File(t) => self.create(name.clone(), move || fs::ops::make_file(&dir, &name, t.as_deref())),
            Naming::FolderWith(items) => self.gather(dir, name, items),
            Naming::Bookmark(p) => self.work("bookmark", move || fs::places::rename_bookmark(&p, name.trim()), |s, r, _| s.places_changed(r)),
            Naming::Pattern => {}
        }
    }

    /// Edits an item's name in place.
    pub fn start_rename(&mut self, path: &Path) {
        let Some(e) = self.pane().entry(path) else { return };
        let upto = if e.is_dir { e.name.len() } else { fs::split_ext(&e.name).0.len() };
        self.renaming = Some(Renaming { path: path.to_path_buf(), edit: field(&e.name, Some(upto)), error: None });
    }

    pub fn check_rename(&mut self) {
        let Some(r) = &self.renaming else { return };
        let same = r.path.file_name().is_some_and(|n| n.to_string_lossy() == r.edit.text);
        let to = r.path.with_file_name(if r.edit.text.is_empty() { "-" } else { &r.edit.text });
        let error = if r.edit.text.is_empty() || same {
            None
        } else if let Some(p) = fs::name_problem(&r.edit.text) {
            Some(p.to_owned())
        } else if self.pane().all.iter().any(|e| e.path == to) {
            Some("Something here already has that name".to_owned())
        } else {
            None
        };
        if let Some(r) = &mut self.renaming {
            r.error = error;
        }
    }

    pub fn submit_rename(&mut self, tx: &mut Tx) {
        self.check_rename();
        let Some(r) = &self.renaming else { return };
        if r.error.is_some() {
            return;
        }
        let r = self.renaming.take().expect("just checked");
        tx.blur();
        let name = r.edit.text.clone();
        if name.is_empty() || r.path.file_name().is_some_and(|n| n.to_string_lossy() == name) {
            return;
        }
        let to = r.path.with_file_name(&name);
        self.change(jobs::Say::Renamed, "Rename", "Renaming", vec![], move |_, _| fs::ops::rename_all(&[(r.path, to)]));
    }

    pub fn start_batch(&mut self, items: Vec<Entry>) {
        let mut pattern = TextEdit::new("[name] [n]");
        pattern.focused = true;
        pattern.set_caret(pattern.text.len());
        let mut b = Batch {
            items,
            mode: BatchMode::Template,
            pattern,
            start: 1,
            find: TextEdit::new(""),
            with: TextEdit::new(""),
            case: Case::Lower,
            names: Vec::new(),
            problem: None,
        };
        b.update();
        self.dialog = Some(Dialog::Batch(b));
    }

    pub fn submit_batch(&mut self, tx: &mut Tx) {
        let Some(Dialog::Batch(b)) = &mut self.dialog else { return };
        b.update();
        if b.problem.is_some() {
            return;
        }
        let pairs: Vec<(PathBuf, PathBuf)> = b.items.iter().zip(&b.names).map(|(e, n)| (e.path.clone(), fs::rename::target(e, n))).collect();
        self.close_dialog(tx);
        self.change(jobs::Say::Renamed, "Rename", "Renaming", vec![], move |_, _| fs::ops::rename_all(&pairs));
    }

    // ---- Archives ----

    pub fn start_compress(&mut self, items: Vec<PathBuf>) {
        let name = if items.len() == 1 {
            let n = fs::display_name(&items[0]);
            if items[0].is_dir() { n } else { fs::split_ext(&n).0.to_owned() }
        } else {
            let folder = items.first().and_then(|p| p.parent()).map(fs::display_name).unwrap_or_default();
            common_name(&items, &folder)
        };
        self.dialog = Some(Dialog::Compress(Compress { items, edit: field(&name, None), format: Format::Zip, password: TextEdit::new(""), error: None }));
    }

    pub fn submit_compress(&mut self, tx: &mut Tx) {
        let Some(Dialog::Compress(c)) = &mut self.dialog else { return };
        let name = format!("{}{}", c.edit.text.trim(), c.format.ext());
        let dir = c.items[0].parent().unwrap_or(Path::new("/")).to_path_buf();
        let dest = dir.join(&name);
        c.error = if c.edit.text.trim().is_empty() {
            Some("Enter a name".into())
        } else if let Some(p) = fs::name_problem(&name) {
            Some(p.into())
        } else if dest.symlink_metadata().is_ok() {
            Some(format!("“{name}” already exists"))
        } else {
            None
        };
        if c.error.is_some() {
            return;
        }
        let (items, format) = (std::mem::take(&mut c.items), c.format);
        let password = (format.takes_password() && !c.password.text.is_empty()).then(|| c.password.text.clone());
        self.close_dialog(tx);
        self.change(jobs::Say::Made("Compressed"), "Compress", &format!("Compressing to “{name}”"), vec![dir], move |p, _| {
            fs::archive::compress(&items, &dest, format, password.as_deref(), p)
        });
    }

    pub fn submit_password(&mut self, tx: &mut Tx) {
        let Some(Dialog::Password(p)) = &self.dialog else { return };
        if p.edit.text.is_empty() {
            return;
        }
        let (archive, dir, word) = (p.archive.clone(), p.dir.clone(), p.edit.text.clone());
        self.close_dialog(tx);
        self.extract(archive, dir, Some(word));
    }

    // ---- Properties ----

    pub fn open_properties(&mut self, items: Vec<Entry>) {
        let Some(first) = items.first().cloned() else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let paths: Vec<PathBuf> = items.iter().map(|e| e.path.clone()).collect();
        let files_only = items.iter().all(|e| !e.is_dir);
        let known: u64 = items.iter().map(|e| e.size).sum();
        self.dialog = Some(Dialog::Properties(Box::new(Properties {
            size: (known, items.len() as u64),
            counting: !files_only,
            props: None,
            sums: None,
            summing: false,
            app: None,
            space: None,
            stop: stop.clone(),
            items,
        })));
        let one = paths.len() == 1;
        self.work(
            "properties",
            move || {
                let space = first.is_dir.then(|| fs::ops::space(&first.path)).flatten();
                (if one { props::read(&first) } else { None }, if one && !first.is_dir { apps::default_for(first.mime) } else { None }, space)
            },
            |s, (props, app, space), _| {
                if let Some(Dialog::Properties(d)) = &mut s.dialog {
                    (d.props, d.app, d.space) = (props, app, space);
                }
            },
        );
        if !files_only {
            let flag = stop.clone();
            self.work(
                "measure",
                move || fs::ops::measure(&paths, &|| flag.load(Relaxed)),
                move |s, (bytes, count), _| {
                    if let Some(Dialog::Properties(d)) = &mut s.dialog
                        && !stop.load(Relaxed)
                    {
                        // One folder counts what's in it, not itself.
                        let own = u64::from(d.items.len() == 1);
                        (d.size, d.counting) = ((bytes, count.saturating_sub(own)), false);
                    }
                },
            );
        }
    }

    pub fn compute_sums(&mut self) {
        let Some(Dialog::Properties(d)) = &mut self.dialog else { return };
        let Some(e) = d.items.first().filter(|e| d.items.len() == 1 && !e.is_dir) else { return };
        d.summing = true;
        let path = e.path.clone();
        let of = path.clone();
        self.work(
            "checksums",
            move || props::checksums(&path),
            move |s, sums, _| {
                if let Some(Dialog::Properties(d)) = &mut s.dialog
                    && d.items.first().is_some_and(|e| e.path == of)
                {
                    (d.sums, d.summing) = (Some(sums), false);
                }
            },
        );
    }

    /// Turns permission bits of the item in the properties window on or off.
    pub fn set_mode(&mut self, mode: u32, mask: u32, recursive: bool) {
        let Some(Dialog::Properties(d)) = &mut self.dialog else { return };
        let Some(e) = d.items.first() else { return };
        let path = e.path.clone();
        if let Some(p) = &mut d.props {
            p.mode = p.mode & !mask | mode & mask;
        }
        let title = format!("Changing permissions of “{}”", e.name);
        self.change(jobs::Say::Nothing, "Change permissions", &title, vec![], move |p, _| fs::ops::set_mode(&path, mode, mask, recursive, p));
    }

    // ---- Opening with ----

    pub fn open_with(&mut self, paths: Vec<PathBuf>, mime: &'static str) {
        let mut edit = TextEdit::new("");
        edit.focused = true;
        self.dialog = Some(Dialog::OpenWith(OpenWith { paths, mime, edit, suggested: Vec::new(), all: Vec::new(), picked: 0, always: false }));
        self.work(
            "applications",
            move || (apps::for_mime(mime), apps::all()),
            |s, (suggested, all), _| {
                if let Some(Dialog::OpenWith(d)) = &mut s.dialog {
                    (d.suggested, d.all) = (suggested, all);
                }
            },
        );
    }

    pub fn submit_open_with(&mut self, tx: &mut Tx) {
        let Some(Dialog::OpenWith(d)) = &self.dialog else { return };
        let Some(app) = d.results().get(d.picked).map(|(a, _)| (*a).clone()) else { return };
        let (paths, mime, always) = (d.paths.clone(), d.mime, d.always);
        self.close_dialog(tx);
        self.work(
            "open with",
            move || {
                if always {
                    apps::set_default(&app, mime).map_err(|e| fs::explain(&e))?;
                }
                if paths.is_empty() { Ok(()) } else { apps::launch(&app, &paths).map_err(|e| format!("{} didn't start: {}", app.name, fs::explain(&e))) }
            },
            |s, r, _| {
                if let Err(e) = r {
                    s.toast_bad(e);
                }
            },
        );
    }

    // ---- Servers ----

    pub fn connect(&mut self, address: String) {
        if let Some(Dialog::Connect(c)) = &mut self.dialog {
            (c.busy, c.error) = (true, None);
        } else {
            self.toast(format!("Connecting to {address}…"));
        }
        self.work(
            "connect",
            move || fs::places::connect(&address),
            |s, r, tx| match r {
                Ok(at) => {
                    if matches!(s.dialog, Some(Dialog::Connect(_))) {
                        s.close_dialog(tx);
                    }
                    s.load_places();
                    s.go(Location::Dir(at));
                }
                Err(e) => match &mut s.dialog {
                    Some(Dialog::Connect(c)) => (c.busy, c.error) = (false, Some(e)),
                    _ => s.toast_bad(e),
                },
            },
        );
    }

    // ---- Disk usage ----

    pub fn open_usage(&mut self, dir: PathBuf) {
        let stop = Arc::new(AtomicBool::new(false));
        self.dialog = Some(Dialog::Usage(Usage { dir: dir.clone(), items: None, stop: stop.clone() }));
        let flag = stop.clone();
        self.work(
            "usage",
            move || props::usage(&dir, &|| flag.load(Relaxed)),
            move |s, items, _| {
                if let Some(Dialog::Usage(u)) = &mut s.dialog
                    && !stop.load(Relaxed)
                {
                    u.items = Some(items);
                }
            },
        );
    }

    // ---- The palette ----

    pub fn open_palette(&mut self, purpose: Purpose) {
        let mut edit = TextEdit::new("");
        edit.focused = true;
        self.dialog = Some(Dialog::Palette(Palette { purpose, edit, picked: 0, results: Vec::new(), found: Vec::new(), stop: Arc::default() }));
        self.update_palette();
    }

    /// Looks up the choices again after the text changed.
    pub fn update_palette(&mut self) {
        let Some(Dialog::Palette(p)) = &mut self.dialog else { return };
        p.picked = 0;
        p.found.clear();
        p.stop.store(true, Relaxed);
        p.stop = Arc::new(AtomicBool::new(false));
        let (text, stop) = (p.edit.text.trim().to_owned(), p.stop.clone());
        let commands = p.purpose == Purpose::Command;
        self.rank_palette();
        if text.len() < 2 || self.inline {
            return;
        }
        let flag = stop.clone();
        let base = self.pane().loc.dir().map_or_else(fs::home, Path::to_path_buf);
        self.work(
            "palette",
            move || {
                std::thread::sleep(std::time::Duration::from_millis(70));
                let stop = || flag.load(Relaxed);
                if stop() {
                    return Vec::new();
                }
                if text.starts_with('/') || text.starts_with('~') {
                    return complete(&text, &base, !commands).into_iter().filter_map(|p| Entry::read(p).ok()).collect();
                }
                let q = search::Query { text, cat: (!commands).then_some(fs::mime::Cat::Folder), ..Default::default() };
                let mut out: Vec<Entry> = Vec::new();
                let done = AtomicBool::new(false);
                search::run(&fs::home(), &q, &|| stop() || done.load(Relaxed), &mut |b| {
                    out.extend(b);
                    done.store(out.len() >= 40, Relaxed);
                });
                out.truncate(40);
                out
            },
            move |s, found, _| {
                if stop.load(Relaxed) {
                    s.still = true;
                    return;
                }
                if let Some(Dialog::Palette(p)) = &mut s.dialog {
                    p.found = found;
                    s.rank_palette();
                }
            },
        );
    }

    fn rank_palette(&mut self) {
        let Some(Dialog::Palette(p)) = &self.dialog else { return };
        let m = search::Matcher::new(&p.edit.text);
        let mut out = Vec::new();
        if p.purpose == Purpose::Command {
            let mut acts: Vec<Act> = act::ALL.iter().filter(|s| m.hits(s.label) || (!m.is_empty() && m.hits(s.group.label()))).map(|s| s.act).collect();
            acts.retain(|a| *a != Act::Palette && self.can(*a));
            // What starts with the typed text is likelier than what only contains it.
            let text = p.edit.text.trim().to_lowercase();
            acts.sort_by_key(|a| !act::spec(*a).label.to_lowercase().starts_with(&text));
            out.extend(acts.into_iter().map(Choice::Act));
        }
        for (loc, label) in self.known_places() {
            if m.hits(&label) && !(p.purpose != Purpose::Command && loc.dir().is_none()) {
                let detail = loc.dir().map(fs::tilde).unwrap_or_default();
                out.push(Choice::Go { loc, label, detail });
            }
        }
        for e in &p.found {
            let dup = out.iter().any(|c| matches!(c, Choice::Go { loc: Location::Dir(d), .. } if *d == e.path));
            if e.is_dir && !dup {
                let detail = e.path.parent().map(fs::tilde).unwrap_or_default();
                out.push(Choice::Go { loc: Location::Dir(e.path.clone()), label: e.name.clone(), detail });
            } else if !e.is_dir {
                out.push(Choice::File(e.path.clone()));
            }
        }
        if let Some(Dialog::Palette(p)) = &mut self.dialog {
            p.results = out;
            p.picked = p.picked.min(p.results.len().saturating_sub(1));
        }
    }

    /// Sidebar places, open tabs and visited folders, for the palette.
    fn known_places(&self) -> Vec<(Location, String)> {
        let mut out: Vec<(Location, String)> = [Location::Dir(fs::home()), Location::Recent, Location::Starred, Location::Trash, Location::Network]
            .into_iter()
            .map(|l| (l.clone(), l.title()))
            .collect();
        let mut push = |loc: Location, label: String| {
            if !out.iter().any(|(l, _)| *l == loc) {
                out.push((loc, label));
            }
        };
        for (_, p) in &self.users {
            push(Location::Dir(p.clone()), fs::display_name(p));
        }
        for b in &self.bookmarks {
            push(Location::Dir(b.path.clone()), b.label.clone());
        }
        for v in &self.volumes {
            if let Some(m) = &v.mount {
                push(Location::Dir(m.clone()), v.name.clone());
            }
        }
        for t in &self.tabs {
            for p in &t.panes {
                push(p.loc.clone(), p.loc.title());
                for v in p.back.iter().rev().take(20) {
                    push(v.loc.clone(), v.loc.title());
                }
            }
        }
        out
    }

    pub fn submit_palette(&mut self, tx: &mut Tx) {
        let Some(Dialog::Palette(p)) = &self.dialog else { return };
        let Some(choice) = p.results.get(p.picked).cloned() else { return };
        let purpose = p.purpose.clone();
        p.stop.store(true, Relaxed);
        self.close_dialog(tx);
        let dir = match &choice {
            Choice::Go { loc: Location::Dir(d), .. } => Some(d.clone()),
            _ => None,
        };
        match (purpose, choice, dir) {
            (Purpose::Command, Choice::Act(a), _) => self.act(a, tx),
            (Purpose::Command, Choice::Go { loc, .. }, _) => self.go(loc),
            (Purpose::Command, Choice::File(f), _) => self.reveal(&f),
            (Purpose::MoveTo(v), _, Some(d)) => self.transfer(fs::ops::Verb::Move, v, d),
            (Purpose::CopyTo(v), _, Some(d)) => self.transfer(fs::ops::Verb::Copy, v, d),
            (Purpose::ExtractTo(a), _, Some(d)) => self.extract(a, d, None),
            _ => {}
        }
    }

    // ---- The path bar ----

    pub fn edit_location(&mut self, text: Option<&str>) {
        let mut shown = match (text, &self.pane().loc) {
            (Some(t), _) => t.to_owned(),
            (None, Location::Dir(d)) => d.to_string_lossy().into_owned(),
            (None, _) => String::new(),
        };
        if text.is_none() && !shown.ends_with('/') && !shown.is_empty() {
            shown.push('/');
        }
        let mut edit = field(&shown, None);
        if text.is_some() {
            edit.set_caret(shown.len());
        }
        self.location = Some(LocationEdit { edit, error: None, hints: Vec::new(), picked: None });
        self.hint_location();
    }

    pub fn hint_location(&mut self) {
        let base = self.pane().loc.dir().map_or_else(fs::home, Path::to_path_buf);
        let Some(l) = &mut self.location else { return };
        l.error = None;
        l.picked = None;
        let text = l.edit.text.clone();
        let asked = text.clone();
        self.work("complete", move || complete(&text, &base, true), move |s, hints, _| {
            if let Some(l) = s.location.as_mut().filter(|l| l.edit.text == asked) {
                l.hints = hints;
            }
        });
    }

    /// Opens the address that's typed, or the suggestion that's picked.
    pub fn submit_location(&mut self) {
        let Some(l) = &self.location else { return };
        let text = match l.picked.and_then(|i| l.hints.get(i)) {
            Some(p) => p.to_string_lossy().into_owned(),
            None => l.edit.text.clone(),
        };
        self.visit(&text);
    }

    /// Fills in the picked suggestion, or the only one, as a shell's Tab does.
    pub fn complete_location(&mut self) {
        let Some(l) = &mut self.location else { return };
        let Some(p) = l.hints.get(l.picked.unwrap_or(0)) else { return };
        let text = format!("{}/", p.to_string_lossy().trim_end_matches('/'));
        l.edit = field(&text, None);
        l.edit.set_caret(text.len());
        self.hint_location();
    }
}

/// Paths that begin with what's typed.
fn complete(text: &str, base: &Path, dirs_only: bool) -> Vec<PathBuf> {
    if text.contains("://") {
        return Vec::new();
    }
    let full = fs::expand(text, base);
    let (dir, start) = if text.ends_with('/') || text == "~" || text.is_empty() {
        (full, String::new())
    } else {
        (full.parent().unwrap_or(Path::new("/")).to_path_buf(), fs::display_name(&full).to_lowercase())
    };
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|i| {
            let name = i.file_name().to_string_lossy().into_owned();
            let shown = start.starts_with('.') || !name.starts_with('.');
            (shown && name.to_lowercase().starts_with(&start)).then(|| (name, i.path()))
        })
        .collect();
    out.sort_by(|a, b| entry::natural(&a.0, &b.0));
    out.into_iter().map(|(_, p)| p).filter(|p| !dirs_only || p.is_dir()).take(8).collect()
}

/// A folder name for a group of items: what their names share, or a plain default.
fn common_name(items: &[PathBuf], other: &str) -> String {
    let names: Vec<String> = items.iter().map(|p| fs::display_name(p)).collect();
    let Some(first) = names.first() else { return other.into() };
    let mut len = first.len();
    for n in &names[1..] {
        len = first.char_indices().zip(n.chars()).find(|((_, a), b)| a != b).map_or(first.len().min(n.len()), |((i, _), _)| i).min(len);
    }
    let shared = if names.len() == 1 { fs::split_ext(first).0 } else { first.get(..len).unwrap_or("") };
    let shared = shared.trim_end_matches(|c: char| !c.is_alphanumeric() && c != ')');
    if shared.chars().count() < 3 { other.into() } else { shared.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::Temp;

    #[test]
    fn groups_get_the_name_they_share() {
        let v = |n: &[&str]| n.iter().map(|n| PathBuf::from("/x").join(n)).collect::<Vec<_>>();
        assert_eq!(common_name(&v(&["Trip 01.jpg", "Trip 02.jpg"]), "New folder"), "Trip 0");
        assert_eq!(common_name(&v(&["Paris – 1.jpg", "Paris – 2.jpg"]), "New folder"), "Paris");
        assert_eq!(common_name(&v(&["a.txt", "b.txt"]), "New folder"), "New folder");
        assert_eq!(common_name(&v(&["report.tar.gz"]), "New folder"), "report");
    }

    #[test]
    fn typed_paths_complete() {
        let t = Temp::new();
        t.dir("Alpha");
        t.dir("alpine");
        t.dir(".hidden");
        t.file("alone.txt", "");
        let names = |text: &str, dirs| complete(text, &t.0, dirs).iter().map(|p| fs::display_name(p)).collect::<Vec<_>>();
        assert_eq!(names("al", true), ["Alpha", "alpine"]);
        assert_eq!(names("al", false), ["alone.txt", "Alpha", "alpine"]);
        assert_eq!(names(&format!("{}/", t.0.display()), true), ["Alpha", "alpine"]);
        assert_eq!(names(".h", true), [".hidden"]);
        assert!(names("smb://x", true).is_empty());
    }
}
