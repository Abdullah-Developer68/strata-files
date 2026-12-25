//! The state of one window, and everything that changes it. Disk work happens on other threads:
//! a job returns a value, and the value comes back to the window's thread as a [`Post`].

pub mod act;
pub mod jobs;
pub mod keys;
pub mod pane;
pub mod run;
pub mod show;
pub mod thumbs;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{PointerPress, Tx, Waker};

use crate::fs::entry::{self, Entry};
use crate::fs::meta::{Marks, Store};
use crate::fs::places::{self, Bookmark, UserDir, Volume};
use crate::fs::{self, search};
use pane::{Location, Look, Pane, Search, Show, Tab, Visit};

/// A result on its way back to the window's thread.
pub type Post = Box<dyn FnOnce(&mut Files, &mut Tx) + Send>;

/// Sends results to a window from any thread.
#[derive(Clone)]
pub struct Mail {
    to: Sender<Post>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Mail {
    pub fn post(&self, f: impl FnOnce(&mut Files, &mut Tx) + Send + 'static) {
        if self.to.send(Box::new(f)).is_ok()
            && let Some(w) = self.waker.lock().unwrap().as_ref()
        {
            w();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    System,
    Dark,
    Light,
}

/// What the preferences window changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub theme: Theme,
    pub hidden: bool,
    pub dirs_first: bool,
    pub single_click: bool,
    pub confirm_trash: bool,
    pub thumbnails: bool,
    pub count_items: bool,
    pub remember_looks: bool,
    pub sidebar: bool,
    pub sidebar_w: f32,
    pub details: bool,
    pub details_w: f32,
    /// Steps of [`LIST_ROWS`] and [`GRID_TILES`].
    pub list_zoom: usize,
    pub grid_zoom: usize,
    pub look: Look,
    pub col_kind: bool,
    pub col_size: bool,
    pub col_modified: bool,
    pub col_created: bool,
    pub col_mode: bool,
}

/// Row heights of the list, and tile widths of the grid, for each zoom step.
pub const LIST_ROWS: [f32; 4] = [30.0, 36.0, 44.0, 56.0];
pub const GRID_TILES: [f32; 5] = [92.0, 116.0, 148.0, 196.0, 264.0];

impl Prefs {
    pub fn from_store(s: &Store) -> Prefs {
        Prefs {
            theme: match s.text("theme") {
                Some("dark") => Theme::Dark,
                Some("light") => Theme::Light,
                _ => Theme::System,
            },
            hidden: s.flag("hidden", false),
            dirs_first: s.flag("folders-first", true),
            single_click: s.flag("single-click", false),
            confirm_trash: s.flag("confirm-trash", false),
            thumbnails: s.flag("thumbnails", true),
            count_items: s.flag("count-items", true),
            remember_looks: s.flag("remember-looks", true),
            sidebar: s.flag("sidebar", true),
            sidebar_w: s.number("sidebar-width", 244.0).clamp(180.0, 380.0),
            details: s.flag("details", false),
            details_w: s.number("details-width", 288.0).clamp(240.0, 460.0),
            list_zoom: (s.number("list-zoom", 1.0) as usize).min(LIST_ROWS.len() - 1),
            grid_zoom: (s.number("grid-zoom", 2.0) as usize).min(GRID_TILES.len() - 1),
            look: s.text("look").and_then(Look::parse).unwrap_or_default(),
            col_kind: s.flag("column-type", true),
            col_size: s.flag("column-size", true),
            col_modified: s.flag("column-modified", true),
            col_created: s.flag("column-created", false),
            col_mode: s.flag("column-permissions", false),
        }
    }

    fn write(&self, s: &mut Store) {
        s.set("theme", match self.theme {
            Theme::System => "system",
            Theme::Dark => "dark",
            Theme::Light => "light",
        });
        for (k, v) in [
            ("hidden", self.hidden),
            ("folders-first", self.dirs_first),
            ("single-click", self.single_click),
            ("confirm-trash", self.confirm_trash),
            ("thumbnails", self.thumbnails),
            ("count-items", self.count_items),
            ("remember-looks", self.remember_looks),
            ("sidebar", self.sidebar),
            ("details", self.details),
            ("column-type", self.col_kind),
            ("column-size", self.col_size),
            ("column-modified", self.col_modified),
            ("column-created", self.col_created),
            ("column-permissions", self.col_mode),
        ] {
            s.set(k, v);
        }
        s.set("sidebar-width", self.sidebar_w.round());
        s.set("details-width", self.details_w.round());
        s.set("list-zoom", self.list_zoom);
        s.set("grid-zoom", self.grid_zoom);
        s.set("look", self.look.code());
    }
}

/// A right-click menu, or one that drops from a button.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    /// On the selection.
    Items,
    /// On the empty part of a view.
    Background,
    Place(PathBuf),
    Volume(String),
    TrashPlace,
    TabStrip(u32),
    App,
    Display,
    New,
    Crumbs,
}

pub struct Menu {
    pub kind: MenuKind,
    /// Where it was asked for; `None` hangs it from its button.
    pub at: Option<PointerPress>,
    /// The submenu that's open.
    pub sub: Option<&'static str>,
}

pub struct Toast {
    pub id: u64,
    pub text: String,
    pub bad: bool,
    /// Offers to undo the newest change.
    pub undo: bool,
    pub until: Instant,
}

/// Files in the hand, dragged from a view.
#[derive(Clone, Debug, PartialEq)]
pub struct Dragged(pub Vec<PathBuf>);

/// How long a drag rests on a folder or a tab before it opens.
const SPRING: Duration = Duration::from_millis(900);

/// Files on their way out of a view in the system's hands.
pub struct Carrying {
    pub files: Vec<PathBuf>,
    /// The first of them, as it was listed.
    pub first: Option<Entry>,
    /// Where the pointer is, while it's over the window.
    pub at: Option<(f32, f32)>,
}

/// What a drag is resting on, and since when.
struct Resting {
    since: Instant,
    on: Rest,
}

/// Something that opens when a drag rests on it.
#[derive(Clone, Debug, PartialEq)]
pub enum Rest {
    Tab(u32),
    Dir(PathBuf),
}

/// What the disk watcher reported since it was last read.
struct Watching {
    watcher: Option<rune_fs_watch::Watcher>,
    dirs: HashSet<PathBuf>,
}

pub struct Files {
    pub mail: Mail,
    inbox: Receiver<Post>,
    /// Runs jobs at once on this thread, for snapshots and tests.
    pub inline: bool,
    /// Hands dragged files to the system from the start, instead of once they leave the window.
    /// Wayland takes the keyboard away as a drag begins, which would end one of our own.
    pub system_drag: bool,
    /// The files being dragged that way.
    pub carrying: Option<Carrying>,
    resting: Option<Resting>,
    /// The view being scrolled by a drag held near its edge: how fast, in points a second, and
    /// when it last moved.
    drift: Option<(u32, f32, Instant)>,
    /// Jobs whose results haven't come back. Tests wait for none.
    pub out: std::cell::Cell<usize>,
    pub prefs: Prefs,
    store: Store,
    pub marks: Marks,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    next: u64,
    pub closed: Vec<Location>,

    pub users: Vec<(UserDir, PathBuf)>,
    pub bookmarks: Vec<Bookmark>,
    pub volumes: Vec<Volume>,
    pub trash_full: bool,
    /// The user's own templates for new files.
    pub templates: Vec<PathBuf>,
    /// Volumes being mounted or let go.
    pub busy: HashSet<String>,

    /// Files this program put on the clipboard, and whether they were cut.
    pub clip: Option<(Vec<PathBuf>, bool)>,
    /// The ones that were cut, which are drawn faded.
    pub(super) cut: HashSet<PathBuf>,
    pub ops: Vec<jobs::Op>,
    pub undo: Vec<jobs::Change>,
    pub redo: Vec<jobs::Change>,

    pub menu: Option<Menu>,
    pub dialog: Option<show::Dialog>,
    pub toasts: Vec<Toast>,
    pub thumbs: thumbs::Thumbs,
    /// More about the item the details panel or quick look shows.
    pub detail: Option<show::Detail>,
    /// Operations waiting to hear what to do about a name that's taken.
    pub asks: Vec<jobs::Ask>,

    /// Where a drag would drop.
    pub over: Option<String>,
    /// A rubber band being drawn: start and end in the content's own points.
    pub band: Option<Band>,
    /// The path bar while it's a text field.
    pub location: Option<show::LocationEdit>,
    pub renaming: Option<show::Renaming>,
    pub now: i64,
    /// Set by a result that leaves everything on screen as it was, so nothing is drawn for it.
    still: bool,
    /// Nothing was drawn yet.
    opening: bool,
    /// How many views were drawn as waited for.
    waiting: usize,
    /// Whether the window is drawn dark, as last worked out by the view.
    pub dark: std::cell::Cell<bool>,
    /// The theme the window's frame was last given.
    scheme: Theme,
    watching: Watching,
    dirty: Arc<Mutex<HashSet<PathBuf>>>,
    refreshing: Arc<AtomicBool>,
    pub started: Instant,
    /// The window's title as last set.
    pub title: String,
    /// Places to open in more tabs once the window is there.
    pub also: Vec<Location>,
    /// Sidebar sections that are folded away.
    pub folds: HashSet<String>,
    /// Takes the typing meant for a field that has just gone.
    pub spare: rune::TextEdit,
}

/// How long the first drawing of the window waits for what's in it.
const OPENING: Duration = Duration::from_millis(40);

/// The most items of a folder that are looked at one by one after they change.
const FEW: usize = 256;

/// A rectangle dragged over empty space to select what it touches.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub pane: u32,
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// What was selected before, kept while Ctrl or Shift is held.
    pub keep: HashSet<PathBuf>,
}

impl Files {
    /// A window on `start`, with nothing read from the disk yet.
    pub fn new(start: Location) -> Files {
        Files::with(start, Store::load(), Marks::load())
    }

    pub fn with(start: Location, store: Store, marks: Marks) -> Files {
        let (to, inbox) = channel();
        let mail = Mail { to, waker: Arc::default() };
        let prefs = Prefs::from_store(&store);
        let folds = store.text("folded-sections").unwrap_or("").split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect();
        let mut pane = Pane::new(1, start);
        pane.look = prefs.look;
        pane.loading = true;
        pane.stale = true;
        Files {
            inbox,
            inline: false,
            system_drag: false,
            carrying: None,
            resting: None,
            drift: None,
            out: std::cell::Cell::new(0),
            thumbs: thumbs::Thumbs::new(mail.clone()),
            mail,
            prefs,
            store,
            marks,
            tabs: vec![Tab { id: 1, panes: vec![pane], active: 0 }],
            tab: 0,
            next: 2,
            closed: Vec::new(),
            users: Vec::new(),
            bookmarks: Vec::new(),
            volumes: Vec::new(),
            trash_full: false,
            templates: Vec::new(),
            busy: HashSet::new(),
            clip: None,
            cut: HashSet::new(),
            ops: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            menu: None,
            dialog: None,
            toasts: Vec::new(),
            detail: None,
            asks: Vec::new(),
            over: None,
            band: None,
            location: None,
            renaming: None,
            now: entry::now(),
            still: false,
            opening: true,
            waiting: 0,
            dark: std::cell::Cell::new(true),
            scheme: Theme::System,
            watching: Watching { watcher: None, dirs: HashSet::new() },
            dirty: Arc::default(),
            refreshing: Arc::default(),
            started: Instant::now(),
            title: String::new(),
            also: Vec::new(),
            folds,
            spare: rune::TextEdit::new(""),
        }
    }

    /// Hears from the window system: from here on results wake the window.
    pub fn attach(&mut self, waker: Waker) {
        self.thumbs.attach(waker.clone());
        *self.mail.waker.lock().unwrap() = Some(waker);
    }

    /// Reads everything the first frame wants.
    pub fn start(&mut self) {
        let dirty = self.dirty.clone();
        let (refreshing, mail) = (self.refreshing.clone(), self.mail.clone());
        if !self.inline {
            self.watching.watcher = rune_fs_watch::Watcher::new(move |ev: rune_fs_watch::Result<rune_fs_watch::WatchEvent>| {
                let Ok(ev) = ev else { return };
                {
                    let mut d = dirty.lock().unwrap();
                    d.extend(ev.paths);
                    if ev.rescan {
                        d.insert(PathBuf::new());
                    }
                }
                // A burst of changes becomes one look at the folder, shortly after it starts.
                if !refreshing.swap(true, Relaxed) {
                    let (dirty, refreshing, mail) = (dirty.clone(), refreshing.clone(), mail.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(180));
                        refreshing.store(false, Relaxed);
                        let paths = std::mem::take(&mut *dirty.lock().unwrap());
                        mail.post(move |s, _| s.changed(&paths));
                    });
                }
            })
            .ok();
            std::thread::spawn(|| {
                crate::fs::thumbs::warm();
                // Out of the way of everything the start has to read.
                std::thread::sleep(Duration::from_secs(20));
                crate::fs::thumbs::prune(60);
            });
        }
        self.volumes = places::computer().into_iter().collect();
        self.load_places();
        for loc in std::mem::take(&mut self.also).into_iter().rev() {
            self.open_tab(loc, false);
        }
        for t in 0..self.tabs.len() {
            for p in 0..self.tabs[t].panes.len() {
                self.list(self.tabs[t].panes[p].id, false);
            }
        }
    }

    pub fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Runs `job` on its own thread and `then` with its result back here.
    pub fn work<T: Send + 'static>(
        &self,
        name: &str,
        job: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Files, T, &mut Tx) + Send + 'static,
    ) {
        if self.inline {
            let v = job();
            self.mail.post(move |s, tx| then(s, v, tx));
            return;
        }
        let mail = self.mail.clone();
        self.out.set(self.out.get() + 1);
        let spawned = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
            let v = job();
            mail.post(move |s, tx| {
                s.out.set(s.out.get().saturating_sub(1));
                then(s, v, tx)
            });
        });
        if spawned.is_err() {
            self.out.set(self.out.get().saturating_sub(1));
            self.mail.post(|s, _| s.toast_bad("The system is out of threads. Try again in a moment."));
        }
    }

    /// Takes in what other threads finished. Returns whether anything visible changed.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        self.now = entry::now();
        let mut changed = false;
        // The window opens on its folder, and not on an empty one, unless that takes too long.
        let first = Instant::now();
        while std::mem::take(&mut self.opening) && !self.inline {
            let Ok(f) = self.inbox.recv_timeout(OPENING.saturating_sub(first.elapsed())) else { break };
            f(self, tx);
            changed = true;
            self.opening = self.pane().loading;
        }
        loop {
            // A result can start another job, which with `inline` is ready at once.
            let mut any = false;
            while let Ok(f) = self.inbox.try_recv() {
                self.still = false;
                f(self, tx);
                changed |= !self.still;
                any = true;
            }
            self.look_closer();
            if !any || !self.inline {
                break;
            }
        }
        changed |= self.thumbs.arriving();
        // The window's own buttons and border follow the theme chosen here.
        if self.scheme != self.prefs.theme {
            self.scheme = self.prefs.theme;
            tx.set_color_scheme(match self.scheme {
                Theme::System => rune::ColorScheme::System,
                Theme::Light => rune::ColorScheme::Light,
                Theme::Dark => rune::ColorScheme::Dark,
            });
        }
        let now = Instant::now();
        let before = self.toasts.len();
        self.toasts.retain(|t| t.until > now);
        changed |= self.toasts.len() != before;
        if let Some(next) = self.toasts.iter().map(|t| t.until).min() {
            tx.wake_after(next.saturating_duration_since(now) + Duration::from_millis(5));
        }
        if let Some(r) = &self.resting {
            let left = SPRING.saturating_sub(r.since.elapsed());
            if left.is_zero() {
                self.spring();
                changed = true;
            } else {
                tx.wake_after(left);
            }
        }
        if let Some((id, speed, last)) = &mut self.drift {
            let step = *speed * last.elapsed().min(Duration::from_millis(50)).as_secs_f32();
            *last = Instant::now();
            let id = *id;
            if let Some(p) = self.find(id) {
                tx.scroll_to_y(format!("view-{id}"), p.top.get() + step);
            }
            tx.wake_after(Duration::from_millis(16));
        }
        if let Some(o) = self.ops.first() {
            let left = jobs::BLINK.saturating_sub(o.started.elapsed());
            tx.wake_after(if left.is_zero() { Duration::from_millis(100) } else { left });
            changed |= left.is_zero();
        }
        // A folder that takes a while to open is drawn as waited for once that while is over.
        let waits = || self.tabs.iter().flat_map(|t| &t.panes).filter(|p| p.loading && p.stale);
        if let Some(left) = waits().map(Pane::patience).filter(|t| !t.is_zero()).min() {
            tx.wake_after(left);
        }
        let waiting = waits().filter(|p| p.waited_for()).count();
        changed |= std::mem::replace(&mut self.waiting, waiting) != waiting;
        changed
    }

    /// Gives back the memory of what isn't on screen, once the window has been still for a while.
    pub fn rest(&mut self) {
        self.thumbs.rest();
        for p in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
            p.rest();
        }
    }

    // ---- Drags ----

    /// A drag came over something that takes it.
    pub fn drag_over(&mut self, key: &str, on: Option<Rest>) {
        if self.over.as_deref() != Some(key) {
            self.over = Some(key.to_owned());
            self.resting = on.map(|on| Resting { since: Instant::now(), on });
        }
    }

    /// A drag moved off something, or was let go there.
    pub fn drag_off(&mut self, key: &str) {
        if self.over.as_deref() == Some(key) {
            self.over = None;
            self.resting = None;
        }
    }

    /// Follows a drag over a view, which scrolls while the drag is near its top or bottom.
    /// Rune does this for drags of its own, and not for the system's.
    pub fn drag_along(&mut self, id: u32, y: f32, tall: f32) {
        let speed = rune::DragAutoScroll::default().speed(y, 0.0, tall);
        self.drift = match self.drift {
            _ if speed == 0.0 => None,
            Some((v, _, last)) if v == id => Some((id, speed, last)),
            _ => Some((id, speed, Instant::now())),
        };
    }

    /// Follows a drag anywhere over the window, until it leaves or is let go.
    pub fn drag_at(&mut self, at: Option<(f32, f32)>) {
        if let Some(c) = &mut self.carrying {
            c.at = at;
        }
        if at.is_none() {
            self.over = None;
            self.resting = None;
            self.drift = None;
        }
    }

    /// Opens what a drag has rested on for long enough.
    fn spring(&mut self) {
        match self.resting.take().map(|r| r.on) {
            Some(Rest::Tab(id)) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.show_tab(i);
                }
            }
            Some(Rest::Dir(d)) if self.pane().loc.dir() != Some(&d) => self.go(Location::Dir(d)),
            _ => {}
        }
    }

    // ---- Views ----

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.tab.min(self.tabs.len() - 1)]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        let i = self.tab.min(self.tabs.len() - 1);
        &mut self.tabs[i]
    }

    /// The view with the keyboard.
    pub fn pane(&self) -> &Pane {
        self.tab().pane()
    }

    pub fn pane_mut(&mut self) -> &mut Pane {
        self.tab_mut().pane_mut()
    }

    pub fn find(&self, id: u32) -> Option<&Pane> {
        self.tabs.iter().flat_map(|t| &t.panes).find(|p| p.id == id)
    }

    pub fn find_mut(&mut self, id: u32) -> Option<&mut Pane> {
        self.tabs.iter_mut().flat_map(|t| &mut t.panes).find(|p| p.id == id)
    }

    /// Gives the keyboard to a view of the front tab.
    pub fn focus_pane(&mut self, id: u32) {
        if let Some(i) = self.tab().panes.iter().position(|p| p.id == id) {
            self.tab_mut().active = i;
        }
    }

    fn look_for(&self, loc: &Location) -> Look {
        use crate::fs::entry::SortBy;
        let saved = if self.prefs.remember_looks { self.store.text(&format!("look:{}", loc.code())).and_then(Look::parse) } else { None };
        saved.unwrap_or_else(|| match loc {
            // Newest first is what these are for.
            Location::Recent | Location::Trash | Location::Starred => {
                Look { sort: SortBy::Stamp, descending: true, ..self.prefs.look }
            }
            _ => self.prefs.look,
        })
    }

    /// Applies a change to how the active view is laid out, and remembers it.
    pub fn set_look(&mut self, change: impl FnOnce(&mut Look)) {
        let pane = self.pane_mut();
        change(&mut pane.look);
        let (look, loc) = (pane.look, pane.loc.clone());
        if self.prefs.remember_looks {
            self.store.set(&format!("look:{}", loc.code()), look.code());
        } else {
            self.prefs.look = look;
        }
        self.save_prefs();
        self.arrange_active();
    }

    pub fn sort_by(&mut self, by: entry::SortBy) {
        self.set_look(|l| {
            if l.sort == by {
                l.descending = !l.descending;
            } else {
                l.sort = by;
                l.descending = by.starts_descending();
            }
        });
    }

    pub fn arrange_active(&mut self) {
        let id = self.pane().id;
        self.arrange(id);
    }

    pub fn arrange(&mut self, id: u32) {
        let (hidden, first, now) = (self.prefs.hidden, self.prefs.dirs_first, self.now);
        if let Some(p) = self.find_mut(id) {
            p.arrange(hidden, first, now);
        }
    }

    pub fn arrange_all(&mut self) {
        let ids: Vec<u32> = self.tabs.iter().flat_map(|t| &t.panes).map(|p| p.id).collect();
        for id in ids {
            self.arrange(id);
        }
    }

    /// Saves the preferences on another thread.
    pub fn save_prefs(&mut self) {
        let mut store = self.store.clone();
        self.prefs.write(&mut store);
        self.store = store.clone();
        if !self.inline {
            self.save("preferences", move || store.save());
        }
    }

    /// Opens or folds a section of the sidebar.
    pub fn fold_section(&mut self, name: &str) {
        if !self.folds.remove(name) {
            self.folds.insert(name.to_owned());
        }
        let mut v: Vec<&str> = self.folds.iter().map(String::as_str).collect();
        v.sort_unstable();
        self.store.set("folded-sections", v.join(","));
        self.save_prefs();
    }

    pub fn save_marks(&mut self) {
        let marks = self.marks.clone();
        if !self.inline {
            self.save("marks", move || marks.save());
        }
    }

    /// Writes one of this program's own files. Writes take turns, in the order they were asked
    /// for, so an older state never lands over a newer one.
    fn save(&self, what: &'static str, write: impl FnOnce() -> std::io::Result<()> + Send + 'static) {
        type Job = Box<dyn FnOnce() + Send>;
        static QUEUE: std::sync::OnceLock<Mutex<Sender<Job>>> = std::sync::OnceLock::new();
        let queue = QUEUE.get_or_init(|| {
            let (to, from) = channel::<Job>();
            std::thread::spawn(move || from.into_iter().for_each(|j| j()));
            Mutex::new(to)
        });
        let mail = self.mail.clone();
        let _ = queue.lock().unwrap().send(Box::new(move || {
            if let Err(e) = write() {
                let why = format!("Your {what} couldn't be saved: {}", fs::explain(&e));
                mail.post(move |s, _| s.toast_bad(why));
            }
        }));
    }

    // ---- Going places ----

    /// Shows `loc` in the active view, remembering where it was.
    pub fn go(&mut self, loc: Location) {
        self.go_in(self.pane().id, loc);
    }

    pub fn go_in(&mut self, id: u32, loc: Location) {
        let look = self.look_for(&loc);
        self.location = None;
        self.renaming = None;
        let Some(p) = self.find_mut(id) else { return };
        if p.loc != loc {
            let was = Visit { loc: std::mem::replace(&mut p.loc, loc), at: p.cursor.clone() };
            p.back.push(was);
            if p.back.len() > 200 {
                p.back.remove(0);
            }
            p.forward.clear();
        }
        Files::arrive(p, look, None);
        self.list(id, false);
    }

    fn arrive(p: &mut Pane, look: Look, at: Option<PathBuf>) {
        p.look = look;
        p.search = None;
        p.show = Show::All;
        p.folded.clear();
        p.clear_selection();
        p.cursor = None;
        p.error = None;
        p.stale = true;
        p.pending = at.into_iter().collect();
    }

    pub fn back(&mut self, steps: usize) {
        self.travel(steps, true);
    }

    pub fn forward(&mut self, steps: usize) {
        self.travel(steps, false);
    }

    fn travel(&mut self, steps: usize, back: bool) {
        // Leaving a search comes before leaving the folder.
        if back && self.pane().search.is_some() {
            self.close_search();
            return;
        }
        let p = self.pane_mut();
        let id = p.id;
        let mut target = None;
        for _ in 0..steps {
            let Some(v) = (if back { p.back.pop() } else { p.forward.pop() }) else { break };
            let here = Visit { loc: std::mem::replace(&mut p.loc, v.loc.clone()), at: p.cursor.take() };
            if back { p.forward.push(here) } else { p.back.push(here) }
            target = Some(v);
        }
        let Some(v) = target else { return };
        let look = self.look_for(&v.loc);
        self.location = None;
        self.renaming = None;
        if let Some(p) = self.find_mut(id) {
            Files::arrive(p, look, v.at);
        }
        self.list(id, false);
    }

    /// Goes to the folder this one is in, with this one selected there.
    pub fn up(&mut self) {
        let here = match &self.pane().loc {
            Location::Dir(p) => p.clone(),
            _ => return self.go(Location::Dir(fs::home())),
        };
        if let Some(up) = here.parent() {
            self.go(Location::Dir(up.to_path_buf()));
            self.pane_mut().pending = vec![here];
        }
    }

    /// Goes to a file's folder and selects it there.
    pub fn reveal(&mut self, path: &Path) {
        if let Some(dir) = path.parent() {
            self.go(Location::Dir(dir.to_path_buf()));
            self.pane_mut().pending = vec![path.to_path_buf()];
        }
    }

    pub fn open_tab(&mut self, loc: Location, front: bool) {
        let look = self.look_for(&loc);
        let id = self.id() as u32;
        let mut pane = Pane::new(id, loc);
        pane.look = look;
        pane.stale = true;
        let at = self.tab + 1;
        self.tabs.insert(at, Tab { id, panes: vec![pane], active: 0 });
        if front {
            self.show_tab(at);
        }
        self.list(id, false);
    }

    pub fn show_tab(&mut self, i: usize) {
        self.tab = i.min(self.tabs.len() - 1);
        self.location = None;
        self.renaming = None;
    }

    /// Closes a tab. Returns false when it was the last, which closes the window.
    pub fn close_tab(&mut self, id: u32) -> bool {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return true };
        if self.tabs.len() == 1 {
            return false;
        }
        let tab = self.tabs.remove(i);
        for p in &tab.panes {
            p.stop.store(true, Relaxed);
        }
        self.closed.push(tab.pane().loc.clone());
        if self.tab > i || self.tab >= self.tabs.len() {
            self.tab = self.tab.saturating_sub(1);
        }
        self.location = None;
        self.renaming = None;
        self.watch();
        true
    }

    /// Puts a tab where another one is.
    pub fn move_tab(&mut self, id: u32, to: u32) {
        let find = |s: &Files, id| s.tabs.iter().position(|t| t.id == id);
        let front = self.tab().id;
        if let (Some(a), Some(b)) = (find(self, id), find(self, to)) {
            let t = self.tabs.remove(a);
            self.tabs.insert(b, t);
            self.tab = find(self, front).unwrap_or(0);
        }
    }

    pub fn toggle_split(&mut self) {
        if self.tab().panes.len() > 1 {
            let tab = self.tab_mut();
            let keep = tab.active;
            let other = tab.panes.remove(1 - keep);
            other.stop.store(true, Relaxed);
            tab.active = 0;
            self.watch();
            return;
        }
        let id = self.id() as u32;
        let from = self.pane();
        let mut pane = Pane::new(id, from.loc.clone());
        pane.look = from.look;
        pane.stale = true;
        self.tab_mut().panes.push(pane);
        self.tab_mut().active = 1;
        self.list(id, false);
    }

    // ---- Reading folders ----

    /// Fills a view from the disk. `quiet` keeps what's there until the new contents arrive and
    /// skips drawing when nothing changed.
    pub fn list(&mut self, id: u32, quiet: bool) {
        self.watch();
        let (hidden, dirs_first, counts) = (self.prefs.hidden, self.prefs.dirs_first, self.prefs.count_items);
        let Some(p) = self.find_mut(id) else { return };
        if p.searching() {
            return self.search_now(id);
        }
        let stop = p.restart();
        p.refreshing = quiet;
        p.loading = true;
        p.since = Instant::now();
        let (loc, look) = (p.loc.clone(), p.look);
        let starred: Vec<(PathBuf, i64)> = match &loc {
            Location::Starred => self.marks.stars.iter().map(|(p, t)| (p.clone(), *t)).collect(),
            Location::Tag(i) => self.marks.tagged(*i).into_iter().map(|p| (p, 0)).collect(),
            _ => Vec::new(),
        };
        let flag = stop.clone();
        let from = loc.clone();
        self.work(
            "list",
            move || {
                let stop = || flag.load(Relaxed);
                let mut found: std::io::Result<Vec<Entry>> = match &from {
                    Location::Dir(d) => entry::list(d, &stop),
                    Location::Recent => Ok(fs::recent::list(300)),
                    Location::Trash => Ok(fs::trash::list()),
                    Location::Network => Ok(Vec::new()),
                    Location::Starred | Location::Tag(_) => Ok(starred
                        .into_iter()
                        .filter_map(|(p, at)| {
                            let mut e = Entry::read(p).ok()?;
                            e.hidden = false;
                            e.stamp = at;
                            Some(e)
                        })
                        .collect()),
                };
                if let Ok(v) = &mut found {
                    // Sorted here so the window's thread has only a sorted list to check.
                    entry::sort_entries(v, look.sort, look.descending, dirs_first);
                }
                found
            },
            move |s, found, tx| {
                if stop.load(Relaxed) {
                    s.still = true;
                    return;
                }
                let again = s.find_mut(id).map(|p| {
                    p.refreshing = false;
                    std::mem::take(&mut p.again)
                });
                s.listed(id, found, Some((look.sort, look.descending, dirs_first)), quiet, tx);
                if counts {
                    s.count(id, hidden);
                }
                // Unless that already led somewhere else.
                if let Some(again) = again.filter(|_| !stop.load(Relaxed)) {
                    s.look_again(id, &again);
                }
            },
        );
    }

    fn listed(&mut self, id: u32, found: std::io::Result<Vec<Entry>>, mut order: Option<pane::Order>, quiet: bool, tx: &mut Tx) {
        let Some(p) = self.find_mut(id) else { return };
        p.loading = false;
        let fresh = std::mem::take(&mut p.stale);
        match found {
            Ok(mut v) => {
                p.error = None;
                // Folder counts carry over until they're counted again.
                let known: HashMap<&Path, u32> = p.all.iter().filter_map(|e| Some((e.path.as_path(), e.items?))).collect();
                if !known.is_empty() {
                    for e in v.iter_mut().filter(|e| e.is_dir) {
                        e.items = known.get(e.path.as_path()).copied();
                    }
                    // Which is what folders are sorted by when sizes are.
                    order = order.filter(|(by, ..)| *by != entry::SortBy::Size);
                }
                if quiet && !fresh && v == p.all && p.pending.is_empty() {
                    self.still = true;
                    return;
                }
                p.fill(v, order);
            }
            Err(e) => {
                let gone = e.kind() == std::io::ErrorKind::NotFound;
                p.fill(Vec::new(), None);
                p.error = Some(fs::explain(&e));
                if quiet && gone && let Some(d) = p.loc.dir().map(Path::to_path_buf) {
                    // The folder on screen was deleted or its disk left: step out to one that's there.
                    let up = d.ancestors().find(|a| a.is_dir()).unwrap_or(Path::new("/")).to_path_buf();
                    self.arrange(id);
                    self.go_in(id, Location::Dir(up));
                    return;
                }
            }
        }
        self.arrange(id);
        let Some(p) = self.find_mut(id) else { return };
        let pending = std::mem::take(&mut p.pending);
        let landed: Vec<PathBuf> = if pending.is_empty() {
            pending
        } else {
            let visible = p.visible(&pending);
            pending.iter().filter(|w| visible.contains(w.as_path())).cloned().collect()
        };
        if let Some(first) = landed.first() {
            p.selected = landed.iter().cloned().collect();
            p.cursor = Some(first.clone());
            p.anchor = Some(first.clone());
            let key = entry::key(first);
            tx.scroll_into_view_in(format!("view-{id}"), key);
        } else if fresh {
            tx.scroll_to_instant(format!("view-{id}"), 0.0, 0.0);
        }
        if fresh {
            tx.instant();
        }
    }

    /// Counts what each folder on screen holds.
    fn count(&mut self, id: u32, hidden: bool) {
        let Some(p) = self.find_mut(id) else { return };
        if p.counted_dirs == Some(hidden) {
            return;
        }
        let dirs: Vec<PathBuf> = p.all.iter().filter(|e| e.is_dir && !e.is_link).take(2000).map(|e| e.path.clone()).collect();
        if dirs.is_empty() {
            return;
        }
        // Takes over from the count before it, which may have read some of them too early.
        p.counting.store(true, Relaxed);
        p.counting = Arc::default();
        let stop = p.counting.clone();
        let flag = stop.clone();
        self.work(
            "count",
            move || {
                let count = |d: &PathBuf, _: &mut Vec<u8>| if flag.load(Relaxed) { None } else { entry::count(d, hidden) };
                let counts = fs::spread(&dirs, count);
                dirs.into_iter().zip(counts).filter_map(|(d, n)| Some((d, n?))).collect::<HashMap<_, _>>()
            },
            move |s, counts, _| {
                s.still = true;
                if stop.load(Relaxed) {
                    return;
                }
                let Some(p) = s.find_mut(id) else { return };
                p.counted_dirs = Some(hidden);
                let mut changed = false;
                for e in p.all.iter_mut().filter(|e| e.is_dir) {
                    let n = counts.get(&e.path).copied();
                    changed |= n.is_some() && n != e.items;
                    e.items = n.or(e.items);
                }
                if changed && p.look.sort == entry::SortBy::Size {
                    p.unsort();
                    s.arrange(id);
                } else if changed {
                    p.version += 1;
                }
                s.still = !changed;
            },
        );
    }

    /// Watches exactly the folders on screen.
    fn watch(&mut self) {
        let mut want: HashSet<PathBuf> = self.tabs.iter().flat_map(|t| &t.panes).filter_map(|p| p.loc.dir().map(Path::to_path_buf)).collect();
        want.insert(fs::trash::home_trash().join("files"));
        want.insert(fs::config_home().join("gtk-3.0"));
        let Some(w) = &mut self.watching.watcher else { return };
        for gone in self.watching.dirs.difference(&want) {
            let _ = w.unwatch(gone);
        }
        let mut held: HashSet<PathBuf> = self.watching.dirs.intersection(&want).cloned().collect();
        for new in want.difference(&self.watching.dirs) {
            // A folder that can't be watched still shows; it just refreshes by hand.
            if w.watch(new, rune_fs_watch::RecursiveMode::NonRecursive).is_ok() {
                held.insert(new.clone());
            }
        }
        self.watching.dirs = held;
    }

    /// The disk changed at these paths: items in a folder that's watched, or the folder itself
    /// when anything in it may have. An empty path among them says that so much changed at once
    /// that the system lost count, which can be anywhere.
    pub fn changed(&mut self, paths: &HashSet<PathBuf>) {
        if paths.contains(Path::new("")) {
            let all = self.watching.dirs.clone();
            return self.changed(&all);
        }
        self.still = true;
        let changed = |dir: &Path| paths.contains(dir) || paths.iter().any(|p| p.parent() == Some(dir));
        let trashed = changed(&fs::trash::home_trash().join("files"));
        if trashed || changed(&fs::config_home().join("gtk-3.0")) {
            self.load_places();
        }
        let ids: Vec<u32> = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| !p.searching())
            .filter(|p| match &p.loc {
                Location::Dir(d) => changed(d),
                Location::Trash => trashed,
                _ => false,
            })
            .map(|p| p.id)
            .collect();
        for id in ids {
            // A big folder takes longer to read than a busy one takes to change again. Starting
            // over each time would never finish, so the listing on its way is let through first,
            // unless it looks stuck.
            match self.find_mut(id) {
                Some(p) if (p.loading || p.refreshing) && p.since.elapsed() < Duration::from_secs(60) => p.again.extend(paths.iter().cloned()),
                _ => self.look_again(id, paths),
            }
        }
    }

    /// Brings a view up to date with what changed. A few items of a folder are read on their
    /// own, which in a big one is far quicker than reading it all.
    fn look_again(&mut self, id: u32, changed: &HashSet<PathBuf>) {
        let (hidden, counts) = (self.prefs.hidden, self.prefs.count_items);
        let Some(p) = self.find_mut(id).filter(|_| !changed.is_empty()) else { return };
        let dir = p.loc.dir().map(Path::to_path_buf).unwrap_or_default();
        let some: Vec<PathBuf> = changed.iter().filter(|c| c.parent() == Some(&dir)).cloned().collect();
        let whole = some.is_empty() || some.len() > FEW || changed.contains(&dir) || some.iter().any(|c| c.ends_with(entry::HIDDEN));
        if whole || p.error.is_some() || !p.pending.is_empty() {
            return self.list(id, true);
        }
        // The one for the folder, which may still be counting what's in the ones it holds.
        let stop = p.stop.clone();
        p.refreshing = true;
        p.since = Instant::now();
        self.work(
            "look again",
            move || entry::again(&dir, some),
            move |s, seen, _| {
                let left = stop.load(Relaxed);
                let Some(p) = s.find_mut(id).filter(|_| !left) else {
                    s.still = true;
                    return;
                };
                p.refreshing = false;
                let again = std::mem::take(&mut p.again);
                // A folder changed, or something that may have gone into one.
                p.counted_dirs = p.counted_dirs.filter(|_| seen.iter().all(|(_, e)| e.as_ref().is_some_and(|e| !e.is_dir)));
                let changed = p.patch(seen);
                if changed {
                    s.arrange(id);
                }
                if counts {
                    s.count(id, hidden);
                }
                s.look_again(id, &again);
                s.still = !changed;
            },
        );
    }

    /// Looks again at everything on screen, after a change this program made.
    pub fn refresh(&mut self) {
        let ids: Vec<u32> = self.tabs.iter().flat_map(|t| &t.panes).map(|p| p.id).collect();
        for id in ids {
            self.list(id, true);
        }
        self.load_places();
    }

    pub fn load_places(&mut self) {
        // These don't wait for the disks, which another program is asked about.
        self.work(
            "places",
            || (places::user_dirs(), places::bookmarks(), !fs::trash::is_empty(), places::templates()),
            |s, (users, bookmarks, full, templates), _| {
                s.still = (&s.users, &s.bookmarks, s.trash_full, &s.templates) == (&users, &bookmarks, full, &templates);
                s.templates = templates;
                s.users = users;
                s.bookmarks = bookmarks;
                s.trash_full = full;
            },
        );
        self.work("volumes", places::volumes, |s, volumes, _| {
            s.still = s.volumes == volumes;
            s.volumes = volumes;
        });
    }

    // ---- Search ----

    pub fn open_search(&mut self, text: &str) {
        self.location = None;
        let p = self.pane_mut();
        match &mut p.search {
            Some(s) => s.edit.focused = true,
            None => {
                let mut edit = rune::TextEdit::new(text);
                edit.focused = true;
                p.search = Some(Search { edit, days: None, contents: false, running: false, cut_short: false, base: None });
            }
        }
        if !text.is_empty() {
            let id = self.pane().id;
            self.search_now(id);
        }
    }

    pub fn close_search(&mut self) {
        let p = self.pane_mut();
        let id = p.id;
        if p.search.take().is_some() {
            // Keep the chosen result selected in the folder when it's directly in it.
            p.pending = p.cursor.iter().cloned().collect();
            p.stale = true;
            self.list(id, false);
        }
    }

    /// Starts the search again after its words or filters changed.
    pub fn search_now(&mut self, id: u32) {
        let hidden = self.prefs.hidden;
        let Some(p) = self.find_mut(id) else { return };
        let Some(q) = p.query(hidden) else {
            // Emptied: the folder's own contents come back.
            p.stale = true;
            if let Some(s) = &mut p.search {
                s.running = false;
                s.base = None;
            }
            return self.list(id, false);
        };
        let stop = p.restart();
        p.loading = false;
        p.error = None;
        if let Some(s) = &mut p.search {
            s.running = true;
            s.cut_short = false;
        }
        let root = match &p.loc {
            Location::Dir(d) => d.clone(),
            _ => fs::home(),
        };
        // Places that aren't folders are searched in what they list.
        if !matches!(p.loc, Location::Dir(_)) {
            let Some(s) = &mut p.search else { return };
            s.running = false;
            let base = s.base.get_or_insert_with(|| std::mem::take(&mut p.all));
            let m = search::Matcher::new(&q.text);
            let hits = base.iter().filter(|e| m.hits(&e.name)).cloned().collect();
            p.fill(hits, None);
            return self.arrange(id);
        }
        let (mail, flag) = (self.mail.clone(), stop.clone());
        let inline = self.inline;
        self.work(
            "search",
            move || {
                let stop = || flag.load(Relaxed);
                if !inline {
                    // Waits for a pause in the typing.
                    std::thread::sleep(Duration::from_millis(60));
                    if stop() {
                        return false;
                    }
                }
                let mut first = true;
                let cut = search::run(&root, &q, &stop, &mut |batch| {
                    let (first, flag) = (std::mem::take(&mut first), flag.clone());
                    mail.post(move |s, tx| {
                        s.still = flag.load(Relaxed);
                        if !s.still {
                            s.found(id, batch, first, tx);
                        }
                    });
                });
                if first && !stop() {
                    let flag = flag.clone();
                    mail.post(move |s, tx| {
                        s.still = flag.load(Relaxed);
                        if !s.still {
                            s.found(id, Vec::new(), true, tx);
                        }
                    });
                }
                cut
            },
            move |s, cut, _| {
                s.still = stop.load(Relaxed);
                if !s.still
                    && let Some(search) = s.find_mut(id).and_then(|p| p.search.as_mut())
                {
                    search.running = false;
                    search.cut_short = cut;
                }
            },
        );
    }

    fn found(&mut self, id: u32, mut batch: Vec<Entry>, first: bool, tx: &mut Tx) {
        let Some(p) = self.find_mut(id) else { return };
        if first {
            p.fill(Vec::new(), None);
            p.clear_selection();
            p.cursor = None;
            p.stale = false;
            tx.scroll_to_instant(format!("view-{id}"), 0.0, 0.0);
        }
        p.all.append(&mut batch);
        p.unsort();
        tx.instant();
        self.arrange(id);
        // Return opens the first result without reaching for the arrows.
        let p = self.pane_mut();
        if p.id == id && p.cursor.is_none() {
            p.cursor = p.at(0).map(|e| e.path.clone());
        }
    }

    // ---- Small news ----

    pub fn toast(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false, false, 4);
    }

    pub fn toast_bad(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), true, false, 8);
    }

    pub fn toast_undo(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false, true, 7);
    }

    fn push_toast(&mut self, text: String, bad: bool, undo: bool, secs: u64) {
        let id = self.id();
        // Only the newest change can be undone from its toast.
        if undo {
            self.toasts.iter_mut().for_each(|t| t.undo = false);
        }
        self.toasts.push(Toast { id, text, bad, undo, until: Instant::now() + Duration::from_secs(secs) });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    // ---- Stars and tags ----

    pub fn toggle_star(&mut self, paths: &[PathBuf]) {
        let on = !paths.iter().all(|p| self.marks.stars.contains_key(p));
        for p in paths {
            if on {
                self.marks.stars.entry(p.clone()).or_insert(self.now);
            } else {
                self.marks.stars.remove(p);
            }
        }
        self.marked();
    }

    pub fn toggle_tag(&mut self, paths: &[PathBuf], bit: usize) {
        let on = !paths.iter().all(|p| self.marks.tags_of(p) >> bit & 1 == 1);
        for p in paths {
            let t = self.marks.tags.entry(p.clone()).or_default();
            *t = if on { *t | 1 << bit } else { *t & !(1 << bit) };
        }
        self.marks.tags.retain(|_, b| *b != 0);
        self.marked();
    }

    fn marked(&mut self) {
        self.save_marks();
        let ids: Vec<u32> = self
            .tabs
            .iter_mut()
            .flat_map(|t| &mut t.panes)
            .filter_map(|p| {
                p.version += 1;
                matches!(p.loc, Location::Starred | Location::Tag(_)).then_some(p.id)
            })
            .collect();
        for id in ids {
            self.list(id, true);
        }
    }

    /// The address typed or pasted into the path bar: a folder opens, a file is shown in its
    /// folder, a server is connected to.
    pub fn visit(&mut self, text: &str) {
        let base = self.pane().loc.dir().map_or_else(fs::home, Path::to_path_buf);
        let text = text.trim().to_owned();
        if text.contains("://") && !text.starts_with("file://") {
            return self.connect(text);
        }
        let target = fs::expand(&text, &base);
        self.work(
            "visit",
            move || {
                let clean = target.canonicalize().unwrap_or_else(|_| target.clone());
                // Keep the way it was typed through links, but not `..` or doubled slashes.
                let shown = if target.components().any(|c| c == std::path::Component::ParentDir) { clean } else { target.components().collect() };
                (shown.is_dir(), shown.exists(), shown)
            },
            |s, (dir, exists, path), _| {
                if dir {
                    s.location = None;
                    s.go(Location::Dir(path));
                } else if exists {
                    s.location = None;
                    s.reveal(&path);
                } else if let Some(l) = &mut s.location {
                    l.error = Some(format!("There's nothing at {}", fs::tilde(&path)));
                } else {
                    s.toast_bad(format!("There's nothing at {}", fs::tilde(&path)));
                }
            },
        );
    }
}
