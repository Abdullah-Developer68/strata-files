//! One folder view: where it is, what it shows, in what order, and what's selected.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use rune::TextEdit;

use crate::fs::entry::{self, Entry, GroupBy, SortBy};
use crate::fs::meta::TAGS;
use crate::fs::mime::Cat;
use crate::fs::search::{self, Query};

/// Anything a view can show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Location {
    Dir(PathBuf),
    Recent,
    Starred,
    Trash,
    Network,
    /// An index into [`TAGS`].
    Tag(usize),
}

impl Location {
    pub fn title(&self) -> String {
        match self {
            Location::Dir(p) if *p == crate::fs::home() => "Home".into(),
            Location::Dir(p) if p == Path::new("/") => "Computer".into(),
            Location::Dir(p) => crate::fs::display_name(p),
            Location::Recent => "Recent".into(),
            Location::Starred => "Starred".into(),
            Location::Trash => "Trash".into(),
            Location::Network => "Network".into(),
            Location::Tag(i) => TAGS[*i].into(),
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        match self {
            Location::Dir(p) => Some(p),
            _ => None,
        }
    }

    /// As written in the preferences file.
    pub fn code(&self) -> String {
        match self {
            Location::Dir(p) => crate::fs::path_to_uri(p),
            other => other.title().to_lowercase(),
        }
    }
}

/// How a folder is laid out. Each folder keeps its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub grid: bool,
    pub sort: SortBy,
    pub descending: bool,
    pub group: GroupBy,
}

impl Default for Look {
    fn default() -> Look {
        Look { grid: false, sort: SortBy::Name, descending: false, group: GroupBy::None }
    }
}

impl Look {
    pub fn code(&self) -> String {
        let way = if self.descending { "down" } else { "up" };
        format!("{}|{}|{way}|{}", if self.grid { "grid" } else { "list" }, self.sort.label(), self.group.label())
    }

    pub fn parse(s: &str) -> Option<Look> {
        let mut f = s.split('|');
        Some(Look {
            grid: f.next()? == "grid",
            sort: SortBy::from_label(f.next()?)?,
            descending: f.next()? == "down",
            group: GroupBy::from_label(f.next()?)?,
        })
    }
}

/// The filter tabs over a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Show {
    All,
    Folders,
    Documents,
    Images,
    Media,
    Code,
    Archives,
}

impl Show {
    pub const ALL: [Show; 7] = [Show::All, Show::Folders, Show::Documents, Show::Images, Show::Media, Show::Code, Show::Archives];

    pub fn label(self) -> &'static str {
        match self {
            Show::All => "All",
            Show::Folders => "Folders",
            Show::Documents => "Documents",
            Show::Images => "Images",
            Show::Media => "Media",
            Show::Code => "Code",
            Show::Archives => "Archives",
        }
    }

    pub fn cat(self) -> Option<Cat> {
        match self {
            Show::All => None,
            Show::Folders => Some(Cat::Folder),
            Show::Documents => Some(Cat::Text),
            Show::Images => Some(Cat::Image),
            Show::Media => Some(Cat::Video),
            Show::Code => Some(Cat::Code),
            Show::Archives => Some(Cat::Archive),
        }
    }
}

/// A search in progress, or its results.
pub struct Search {
    pub edit: TextEdit,
    pub days: Option<u32>,
    pub contents: bool,
    /// Whether results have replaced the folder's own contents.
    pub running: bool,
    pub cut_short: bool,
    /// What the place listed before the search, for places that aren't folders.
    pub base: Option<Vec<Entry>>,
}

/// A heading or an item, in the order they're drawn: places in [`Pane::sections`] and in
/// [`Pane::all`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Head(u32),
    Item(u32),
}

/// One group of a grid: its heading (none when ungrouped) and its items.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub label: String,
    pub count: usize,
    pub folded: bool,
    pub items: Vec<u32>,
}

/// Somewhere this view has been, with what was under the cursor there.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub loc: Location,
    pub at: Option<PathBuf>,
}

/// What the footer, the menus and the palette ask about the selected entries each time they're
/// drawn, added up once.
#[derive(Clone, Copy, Debug, Default)]
pub struct Totals {
    pub count: usize,
    pub dirs: usize,
    pub archives: usize,
    /// Folders count for nothing.
    pub bytes: u64,
}

/// The selected paths. Every change to them goes through `deref_mut`, which forgets which rows
/// they were, so [`Pane::chosen`] can remember its answer between two changes.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    paths: HashSet<PathBuf>,
    rows: RefCell<Option<(Shown, Vec<u32>, Totals)>>,
}

/// What entries are sorted by, whether from the end, and whether folders come first.
pub type Order = (SortBy, bool, bool);

/// The name of a type, how many entries are of it, and their bytes.
pub type Kind = (&'static str, usize, u64);

/// The entries a remembered answer is about: the version of the rows, and where they are.
type Shown = (u64, *const Entry, usize);

impl std::ops::Deref for Selection {
    type Target = HashSet<PathBuf>;

    fn deref(&self) -> &HashSet<PathBuf> {
        &self.paths
    }
}

impl std::ops::DerefMut for Selection {
    fn deref_mut(&mut self) -> &mut HashSet<PathBuf> {
        *self.rows.get_mut() = None;
        &mut self.paths
    }
}

impl From<HashSet<PathBuf>> for Selection {
    fn from(paths: HashSet<PathBuf>) -> Selection {
        Selection { paths, rows: RefCell::default() }
    }
}

impl FromIterator<PathBuf> for Selection {
    fn from_iter<T: IntoIterator<Item = PathBuf>>(paths: T) -> Selection {
        HashSet::from_iter(paths).into()
    }
}

/// The ends of a selection's names, a bit each. Rules out most rows of a big folder at a glance,
/// where hashing every path to look it up would take far longer.
struct Ends {
    bits: Vec<u64>,
    /// One of the paths can be spelled in more than one way, so nothing is ruled out.
    any: bool,
}

impl Ends {
    fn of<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> Ends {
        let mut ends = Ends { bits: vec![0; 1024], any: false };
        for p in paths {
            match Ends::bit(p) {
                Some(b) => ends.bits[b / 64] |= 1 << (b % 64),
                None => ends.any = true,
            }
        }
        ends
    }

    /// False only for a path that isn't among them.
    fn may_have(&self, p: &Path) -> bool {
        self.any || Ends::bit(p).is_none_or(|b| self.bits[b / 64] >> (b % 64) & 1 == 1)
    }

    /// The same for paths that are equal. `None` for one that ends in `/` or `/.`, say.
    fn bit(p: &Path) -> Option<usize> {
        let p = p.as_os_str().as_bytes();
        if !plain(p) {
            return None;
        }
        let end = &p[p.len().saturating_sub(8)..];
        let name = end.iter().rposition(|c| *c == b'/').map_or(end, |i| &end[i + 1..]);
        let hash = name.iter().fold(0u64, |h, c| h << 8 | *c as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        Some((hash >> 48) as usize)
    }
}

pub struct Pane {
    pub id: u32,
    pub loc: Location,
    pub back: Vec<Visit>,
    pub forward: Vec<Visit>,
    pub all: Vec<Entry>,
    pub rows: Vec<Row>,
    pub sections: Vec<Section>,
    /// The visible items in order, for the keyboard and ranges.
    pub shown: Vec<u32>,
    pub selected: Selection,
    /// Where a Shift range starts.
    pub anchor: Option<PathBuf>,
    pub cursor: Option<PathBuf>,
    pub look: Look,
    pub show: Show,
    pub search: Option<Search>,
    pub folded: HashSet<String>,
    /// How far down the view is scrolled, kept while files are dragged over it.
    pub top: std::rc::Rc<std::cell::Cell<f32>>,
    /// How many hidden files the view leaves out.
    pub hidden_out: usize,
    pub error: Option<String>,
    pub loading: bool,
    /// The listing on its way only looks for changes.
    pub refreshing: bool,
    /// What changed since that began, and is looked at once it's done.
    pub again: HashSet<PathBuf>,
    /// When the current listing was asked for.
    pub since: std::time::Instant,
    /// The contents on screen belong to the previous folder.
    pub stale: bool,
    /// Items to select once the next listing arrives.
    pub pending: Vec<PathBuf>,
    /// Asks the current listing or search to stop.
    pub stop: Arc<AtomicBool>,
    /// The same for counting what the folders here hold.
    pub counting: Arc<AtomicBool>,
    /// Nothing changed since that was counted, with hidden files or without.
    pub counted_dirs: Option<bool>,
    /// Goes up with every change to the rows, so the lists know when to look again.
    pub version: u64,
    /// Columns of the grid as last laid out.
    pub cols: Cell<usize>,
    /// The places in `all`, in the order [`Order`] says. Filtering, grouping and showing hidden
    /// files don't sort again. Every change to `all` has to go through [`Pane::fill`] or
    /// [`Pane::unsort`], which forget it.
    order: Vec<u32>,
    sorted: Option<Order>,
    /// Where the last path asked about was in `shown`, and at which `version`. The next question
    /// is often about the same row or the one beside it.
    near: Cell<(u64, usize)>,
    /// What [`Pane::kinds`] answered, and at which `version`.
    counted: RefCell<(u64, Vec<Kind>)>,
}

impl Pane {
    pub fn new(id: u32, loc: Location) -> Pane {
        Pane {
            id,
            loc,
            back: Vec::new(),
            forward: Vec::new(),
            all: Vec::new(),
            rows: Vec::new(),
            sections: Vec::new(),
            shown: Vec::new(),
            selected: Selection::default(),
            anchor: None,
            cursor: None,
            look: Look::default(),
            show: Show::All,
            search: None,
            folded: HashSet::new(),
            top: Default::default(),
            hidden_out: 0,
            error: None,
            loading: false,
            refreshing: false,
            again: HashSet::new(),
            since: std::time::Instant::now(),
            stale: false,
            pending: Vec::new(),
            stop: Arc::default(),
            counting: Arc::default(),
            counted_dirs: None,
            version: 0,
            cols: Cell::new(1),
            order: Vec::new(),
            sorted: None,
            near: Cell::new((0, 0)),
            counted: RefCell::default(),
        }
    }

    /// Puts new entries in the view, which `sorted` says are in some order already.
    pub fn fill(&mut self, all: Vec<Entry>, sorted: Option<Order>) {
        self.counted_dirs = None;
        self.order.clear();
        self.order.extend(0..all.len() as u32);
        self.sorted = sorted;
        self.all = all;
    }

    /// Takes in what became of a few of the folder's items: each is new, different, gone (`None`)
    /// or as it was. The rest keep their order, so nothing is read or sorted again for them.
    /// Returns whether anything changed; [`Pane::arrange`] comes next if so.
    pub fn patch(&mut self, seen: Vec<(PathBuf, Option<Entry>)>) -> bool {
        let mut at: HashMap<&Path, usize> = HashMap::new();
        let ends = Ends::of(seen.iter().map(|(p, _)| p));
        for (i, e) in self.all.iter().enumerate().filter(|(_, e)| ends.may_have(&e.path)) {
            at.insert(&e.path, i);
        }
        let (mut new, mut old): (Vec<Entry>, Vec<usize>) = Default::default();
        for (path, now) in seen {
            let was = at.get(path.as_path()).copied();
            let now = now.map(|mut e| {
                // Counted again after this, if it needs to be.
                e.items = was.and_then(|i| self.all[i].items);
                e
            });
            if was.map(|i| &self.all[i]) != now.as_ref() {
                old.extend(was);
                new.extend(now);
            }
        }
        if old.is_empty() && new.is_empty() {
            return false;
        }
        let order = self.sorted.filter(|_| self.order.len() == self.all.len());
        old.sort_unstable();
        self.order.retain(|i| old.binary_search(&(*i as usize)).is_err());
        // New ones take the places of old ones, then the end, or the last ones fill the gaps.
        let mut places = Vec::new();
        let mut gaps = old.into_iter();
        for e in new {
            let i = gaps.next().unwrap_or(self.all.len());
            if i == self.all.len() { self.all.push(e) } else { self.all[i] = e }
            places.push(i as u32);
        }
        for i in gaps.rev() {
            let last = self.all.len() - 1;
            self.all.swap_remove(i);
            for p in self.order.iter_mut().chain(&mut places).filter(|p| **p as usize == last) {
                *p = i as u32;
            }
        }
        match order {
            Some((by, descending, dirs_first)) => {
                for i in places {
                    let to = entry::place_of(&self.all, &self.order, i, by, descending, dirs_first);
                    self.order.insert(to, i);
                }
            }
            None => self.unsort(),
        }
        true
    }

    /// Lets go of the room a bigger folder before this one needed.
    pub fn rest(&mut self) {
        self.rows.shrink_to_fit();
        self.shown.shrink_to_fit();
        self.order.shrink_to_fit();
        if self.selected.is_empty() {
            self.selected = Selection::default();
        }
    }

    /// Has the next [`Pane::arrange`] sort again, after what the entries are sorted by changed.
    pub fn unsort(&mut self) {
        self.order.clear();
    }

    /// Stops whatever is filling this view, and returns the flag for what comes next.
    pub fn restart(&mut self) -> Arc<AtomicBool> {
        self.stop.store(true, Relaxed);
        self.counting.store(true, Relaxed);
        self.refreshing = false;
        self.again.clear();
        self.stop = Arc::new(AtomicBool::new(false));
        self.stop.clone()
    }

    /// How much longer the folder before this one stays in view, so quick ones switch without a
    /// blink.
    pub fn patience(&self) -> Duration {
        Duration::from_millis(180).saturating_sub(self.since.elapsed())
    }

    /// Whether the view shows that its folder is taking a while.
    pub fn waited_for(&self) -> bool {
        self.loading && self.stale && self.patience().is_zero()
    }

    /// Whether the rows come from a search and not from the folder.
    pub fn searching(&self) -> bool {
        self.search.as_ref().is_some_and(|s| !s.edit.text.trim().is_empty())
    }

    pub fn query(&self, hidden: bool) -> Option<Query> {
        let s = self.search.as_ref()?;
        let text = s.edit.text.trim();
        (!text.is_empty()).then(|| Query { text: text.to_owned(), cat: None, days: s.days, hidden, contents: s.contents })
    }

    /// Works out the visible rows again: what's hidden, filtered, ordered, grouped and folded.
    pub fn arrange(&mut self, hidden: bool, dirs_first: bool, now: i64) {
        self.version += 1;
        let cat = self.show.cat();
        let found = self.searching();
        let Look { sort, descending, group, .. } = self.look;
        // Search results keep the order they were found in: nearest first.
        let order = (!found || sort != SortBy::Name || descending).then_some((sort, descending, dirs_first));
        if self.sorted != order || self.order.len() != self.all.len() {
            self.order.clear();
            self.order.extend(0..self.all.len() as u32);
            if let Some((sort, descending, dirs_first)) = order {
                entry::sort_indices(&self.all, &mut self.order, sort, descending, dirs_first);
            }
            self.sorted = order;
        }
        self.hidden_out = 0;
        let mut ix: Vec<u32> = Vec::with_capacity(self.all.len());
        for &i in &self.order {
            let e = &self.all[i as usize];
            if e.hidden && !hidden {
                self.hidden_out += 1;
            } else if cat.is_none_or(|c| search::same_group(c, e.cat)) {
                ix.push(i);
            }
        }
        self.sections.clear();
        self.rows.clear();
        self.shown.clear();
        if group == GroupBy::None {
            self.rows.reserve(ix.len());
            self.rows.extend(ix.iter().map(|i| Row::Item(*i)));
            self.shown.clone_from(&ix);
            self.sections.push(Section { label: String::new(), count: ix.len(), folded: false, items: ix });
        } else {
            let mut groups: Vec<(i64, Section)> = Vec::new();
            let mut at: HashMap<i64, usize> = HashMap::new();
            let mut heading = entry::Grouper::new(group, now);
            for i in ix {
                let key = heading.key(&self.all[i as usize]);
                let slot = *at.entry(key.rank()).or_insert_with(|| {
                    let label = key.label();
                    groups.push((key.rank(), Section { count: 0, folded: self.folded.contains(&label), label, items: Vec::new() }));
                    groups.len() - 1
                });
                let g = &mut groups[slot].1;
                g.count += 1;
                if !g.folded {
                    g.items.push(i);
                }
            }
            groups.sort_by_key(|(rank, _)| *rank);
            let total_items: usize = groups.iter().map(|(_, g)| g.items.len()).sum();
            self.rows.reserve(groups.len() + total_items);
            self.shown.reserve(total_items);
            for (_, g) in groups {
                self.rows.push(Row::Head(self.sections.len() as u32));
                self.rows.extend(g.items.iter().map(|i| Row::Item(*i)));
                self.shown.extend_from_slice(&g.items);
                self.sections.push(g);
            }
        }
        // Nothing stays selected out of sight.
        if !self.selected.is_empty() {
            let mut selected = std::mem::take(&mut self.selected);
            let visible = self.visible(&*selected);
            selected.retain(|p| visible.contains(p.as_path()));
            self.selected = selected;
        }
    }

    /// Those of `paths` that are in view, and maybe others: this only rules most of them out.
    pub fn visible<'a>(&self, paths: impl IntoIterator<Item = &'a PathBuf>) -> HashSet<&Path> {
        let ends = Ends::of(paths);
        self.shown.iter().map(|i| self.all[*i as usize].path.as_path()).filter(|p| ends.may_have(p)).collect()
    }

    pub fn entry(&self, path: &Path) -> Option<&Entry> {
        let (version, i) = self.near.get();
        let near = self.at(i).filter(|e| version == self.version && same(&e.path, path));
        near.or_else(|| self.all.iter().find(|e| same(&e.path, path)))
    }

    /// The rows of the selected entries, in the order they're shown, and what they come to.
    fn picked(&self) -> std::cell::Ref<'_, (Shown, Vec<u32>, Totals)> {
        let now: Shown = (self.version, self.all.as_ptr(), self.all.len());
        if self.selected.rows.borrow().as_ref().is_none_or(|(at, ..)| *at != now) {
            let rows = self.chosen_rows();
            let mut t = Totals { count: rows.len(), ..Totals::default() };
            for e in rows.iter().map(|i| &self.all[*i as usize]) {
                t.dirs += usize::from(e.is_dir);
                t.archives += usize::from(crate::fs::mime::is_archive(e.mime));
                t.bytes += if e.is_dir { 0 } else { e.size };
            }
            *self.selected.rows.borrow_mut() = Some((now, rows, t));
        }
        std::cell::Ref::map(self.selected.rows.borrow(), |r| r.as_ref().expect("filled in above"))
    }

    /// The selected entries, in the order they're shown.
    pub fn chosen(&self) -> Vec<&Entry> {
        self.first_chosen(usize::MAX)
    }

    /// The first few of [`Pane::chosen`].
    pub fn first_chosen(&self, most: usize) -> Vec<&Entry> {
        if self.selected.is_empty() {
            return Vec::new();
        }
        self.picked().1.iter().take(most).map(|i| &self.all[*i as usize]).collect()
    }

    /// What the selected entries come to.
    pub fn totals(&self) -> Totals {
        if self.selected.is_empty() { Totals::default() } else { self.picked().2 }
    }

    /// Finds the selected entries among the visible ones.
    fn chosen_rows(&self) -> Vec<u32> {
        // One is all the arrow keys select, and it's beside the last one.
        if let (1, Some(p)) = (self.selected.len(), self.selected.iter().next())
            && let Some(i) = self.position(p)
        {
            return vec![self.shown[i]];
        }
        let ends = Ends::of(&*self.selected);
        let chosen = |p: &Path| ends.may_have(p) && self.selected.contains(p);
        self.shown.iter().copied().filter(|i| chosen(&self.all[*i as usize].path)).collect()
    }

    pub fn chosen_paths(&self) -> Vec<PathBuf> {
        self.chosen().iter().map(|e| e.path.clone()).collect()
    }

    /// What's on show by type, the commonest first.
    pub fn kinds(&self) -> std::cell::Ref<'_, [Kind]> {
        if self.counted.borrow().0 != self.version {
            let mut kinds: Vec<Kind> = Vec::new();
            for e in self.shown.iter().map(|i| &self.all[*i as usize]) {
                let label = e.cat.label();
                match kinds.iter_mut().find(|k| k.0 == label) {
                    Some(k) => {
                        k.1 += 1;
                        k.2 += e.size;
                    }
                    None => kinds.push((label, 1, e.size)),
                }
            }
            kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
            *self.counted.borrow_mut() = (self.version, kinds);
        }
        std::cell::Ref::map(self.counted.borrow(), |c| c.1.as_slice())
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        let is = |i: &usize| self.at(*i).is_some_and(|e| same(&e.path, path));
        let (version, i) = self.near.get();
        let near = if version == self.version { [i, i + 1, i.saturating_sub(1)].into_iter().find(is) } else { None };
        let i = near.or_else(|| (0..self.shown.len()).find(is))?;
        self.near.set((self.version, i));
        Some(i)
    }

    pub fn at(&self, i: usize) -> Option<&Entry> {
        self.shown.get(i).map(|i| &self.all[*i as usize])
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    pub fn select_only(&mut self, path: &Path) {
        self.selected.clear();
        self.selected.insert(path.to_path_buf());
        self.anchor = Some(path.to_path_buf());
        self.cursor = Some(path.to_path_buf());
    }

    /// A click or a cursor move, as desktops read the modifiers: Ctrl toggles, Shift extends
    /// from the anchor, Ctrl+Shift adds a range.
    pub fn select(&mut self, path: &Path, toggle: bool, extend: bool) {
        if extend && let Some(to) = self.position(path) {
            let from = self.anchor.as_deref().and_then(|a| self.position(a)).unwrap_or(to);
            if !toggle {
                self.selected.clear();
            }
            for i in from.min(to)..=from.max(to) {
                let p = self.all[self.shown[i] as usize].path.clone();
                self.selected.insert(p);
            }
            if self.anchor.is_none() {
                self.anchor = Some(path.to_path_buf());
            }
            self.cursor = Some(path.to_path_buf());
        } else if toggle {
            if !self.selected.remove(path) {
                self.selected.insert(path.to_path_buf());
            }
            self.anchor = Some(path.to_path_buf());
            self.cursor = Some(path.to_path_buf());
        } else {
            self.select_only(path);
        }
    }

    pub fn select_all(&mut self) {
        self.selected = self.shown.iter().map(|i| self.all[*i as usize].path.clone()).collect();
    }

    pub fn invert(&mut self) {
        let next: HashSet<PathBuf> = self.shown.iter().map(|i| &self.all[*i as usize].path).filter(|p| !self.selected.contains(*p)).cloned().collect();
        self.selected = Selection::from(next);
    }

    /// Selects names matching a shell pattern such as `*.jpg`. Returns how many matched.
    pub fn select_matching(&mut self, pattern: &str) -> usize {
        let hits: HashSet<PathBuf> =
            self.shown.iter().map(|i| &self.all[*i as usize]).filter(|e| glob(pattern, &e.name)).map(|e| e.path.clone()).collect();
        let n = hits.len();
        self.cursor = self.shown.iter().map(|i| &self.all[*i as usize].path).find(|p| hits.contains(*p)).cloned();
        self.anchor = self.cursor.clone();
        self.selected = hits.into();
        n
    }

    /// The item an arrow key reaches from the cursor. `dx` and `dy` are steps, in rows or tiles.
    pub fn step(&self, dx: i32, dy: i32) -> Option<PathBuf> {
        if self.shown.is_empty() {
            return None;
        }
        let Some(now) = self.cursor.as_deref().and_then(|c| self.position(c)) else {
            let at = if dy < 0 || dx < 0 { self.shown.len() - 1 } else { 0 };
            return self.at(at).map(|e| e.path.clone());
        };
        let last = self.shown.len() as i32 - 1;
        let to = if !self.look.grid || dy == 0 {
            (now as i32 + dy + dx).clamp(0, last) as usize
        } else {
            self.grid_step(now, dy)
        };
        self.at(to).map(|e| e.path.clone())
    }

    /// Up or down in the grid, keeping the column across headings and short rows.
    fn grid_step(&self, now: usize, dy: i32) -> usize {
        let cols = self.cols.get().max(1);
        // Every line of tiles, as (first item, how many).
        let mut lines = Vec::new();
        let mut start = 0;
        for s in &self.sections {
            for line in s.items.chunks(cols) {
                lines.push((start, line.len()));
                start += line.len();
            }
        }
        let Some(line) = lines.iter().position(|(at, n)| (*at..at + n).contains(&now)) else { return now };
        let col = now - lines[line].0;
        let to = line as i32 + dy;
        if to < 0 {
            return now;
        }
        match lines.get(to as usize) {
            Some((at, n)) => at + col.min(n - 1),
            // Below the last line: the end of it, when this is the line above a short one.
            None => now,
        }
    }
}

/// Whether equal paths also end in the same name, letter for letter. One can end in `/` or `/.`
/// and still be equal to one that doesn't.
fn plain(path: &[u8]) -> bool {
    path.last().is_some_and(|c| !matches!(c, b'/' | b'.'))
}

/// `a == b`, quick to say no for the paths of one folder: they start alike and differ at the end.
fn same(a: &Path, b: &Path) -> bool {
    let (x, y) = (a.as_os_str().as_bytes(), b.as_os_str().as_bytes());
    if plain(x) && plain(y) {
        for (c, d) in x.iter().rev().zip(y.iter().rev()) {
            if c != d {
                return false;
            }
            // Past the last name, slashes can be doubled.
            if *c == b'/' {
                break;
            }
        }
    }
    a == b
}

/// Whether `name` matches a shell pattern of `*` and `?`, ignoring case. A pattern with neither
/// matches anywhere in the name.
pub fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    if p.is_empty() {
        return false;
    }
    if !p.contains(&'*') && !p.contains(&'?') {
        return name.to_lowercase().contains(&pattern.to_lowercase());
    }
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < n.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, sj + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// A tab: one view, or two side by side.
pub struct Tab {
    pub id: u32,
    pub panes: Vec<Pane>,
    pub active: usize,
}

impl Tab {
    pub fn pane(&self) -> &Pane {
        &self.panes[self.active.min(self.panes.len() - 1)]
    }

    pub fn pane_mut(&mut self) -> &mut Pane {
        let i = self.active.min(self.panes.len() - 1);
        &mut self.panes[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::Temp;

    fn pane(t: &Temp, names: &[&str]) -> Pane {
        for n in names {
            if let Some(d) = n.strip_suffix('/') {
                t.dir(d);
            } else {
                t.file(n, "");
            }
        }
        let mut p = Pane::new(1, Location::Dir(t.0.clone()));
        p.all = entry::list(&t.0, &|| false).unwrap();
        p.arrange(false, true, entry::now());
        p
    }

    fn names(p: &Pane) -> Vec<&str> {
        p.shown.iter().map(|i| p.all[*i as usize].name.as_str()).collect()
    }

    fn chosen(p: &Pane) -> Vec<&str> {
        p.chosen().iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn a_patched_folder_is_as_a_newly_read_one() {
        let t = Temp::new();
        let mut n = 7u64;
        let mut any = move |below: u64| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (n >> 33) % below
        };
        for (i, sort) in SortBy::ALL.into_iter().enumerate() {
            let mut p = pane(&t, &["first.txt"]);
            p.look = Look { sort, descending: i % 2 == 1, group: GroupBy::ALL[i % GroupBy::ALL.len()], ..p.look };
            let (hidden, dirs_first) = (i % 3 == 0, i % 2 == 0);
            p.arrange(hidden, dirs_first, 0);
            for _ in 0..40 {
                let mut paths = Vec::new();
                for _ in 0..any(6) {
                    let path = t.0.join(["a 1.txt", "a 10.png", ".b", "c.rs", "D", "e", "f.pdf", "G.zip"][any(8) as usize]);
                    match (any(3), path.is_dir()) {
                        (0, true) => std::fs::remove_dir(&path).unwrap(),
                        (0, false) => drop(std::fs::remove_file(&path)),
                        (1, _) if !path.exists() => std::fs::create_dir(&path).unwrap(),
                        (_, false) => std::fs::write(&path, vec![b'x'; any(9) as usize]).unwrap(),
                        _ => {}
                    }
                    paths.push(path);
                }
                paths.sort();
                paths.dedup();
                let before = p.all.clone();
                let changed = p.patch(entry::again(&t.0, paths));
                p.arrange(hidden, dirs_first, 0);
                let mut q = pane(&t, &[]);
                q.look = p.look;
                q.arrange(hidden, dirs_first, 0);
                let shown = |p: &Pane| p.shown.iter().map(|i| p.all[*i as usize].clone()).collect::<Vec<_>>();
                assert_eq!(shown(&p), shown(&q));
                assert_eq!((p.all.len(), p.hidden_out), (q.all.len(), q.hidden_out));
                assert!(changed || before == p.all);
            }
        }
    }

    #[test]
    fn arranging_filters_sorts_and_groups() {
        let t = Temp::new();
        let mut p = pane(&t, &["b.png", "a.txt", "dir/", ".hid", "c.rs"]);
        assert_eq!(names(&p), ["dir", "a.txt", "b.png", "c.rs"]);
        assert_eq!(p.hidden_out, 1);
        p.show = Show::Images;
        p.arrange(false, true, 0);
        assert_eq!(names(&p), ["b.png"]);
        p.show = Show::All;
        p.look.group = GroupBy::Kind;
        p.arrange(false, true, 0);
        let heads: Vec<_> = p.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(heads, ["Folders", "Images", "Documents", "Code"]);
        p.folded.insert("Images".into());
        p.arrange(false, true, 0);
        assert_eq!(names(&p), ["dir", "a.txt", "c.rs"]);
        assert_eq!(p.rows.len(), 7);
    }

    #[test]
    fn selection_follows_the_modifiers() {
        let t = Temp::new();
        let mut p = pane(&t, &["a", "b", "c", "d", "e"]);
        let at = |n: &str| t.0.join(n);
        p.select(&at("b"), false, false);
        p.select(&at("d"), false, true);
        assert_eq!(chosen(&p), ["b", "c", "d"]);
        p.select(&at("a"), false, true);
        assert_eq!(chosen(&p), ["a", "b"], "a range turns around its anchor");
        p.select(&at("e"), true, false);
        assert_eq!(chosen(&p), ["a", "b", "e"]);
        p.select(&at("a"), true, false);
        assert_eq!(chosen(&p), ["b", "e"]);
        p.invert();
        assert_eq!(chosen(&p), ["a", "c", "d"]);
        assert_eq!(p.select_matching("[x"), 0);
        assert_eq!(p.select_matching("?"), 5);
    }

    #[test]
    fn the_chosen_follow_every_change() {
        let t = Temp::new();
        let mut p = pane(&t, &["a", "b", "c", "d", "e", "f", "g"]);
        p.select_all();
        assert_eq!(chosen(&p).len(), 7);
        assert_eq!(chosen(&p).len(), 7, "asked twice");
        p.selected.remove(&t.0.join("c"));
        assert_eq!(chosen(&p), ["a", "b", "d", "e", "f", "g"]);
        p.look.descending = true;
        p.arrange(false, true, 0);
        assert_eq!(chosen(&p), ["g", "f", "e", "d", "b", "a"]);
        p.all.retain(|e| e.name != "e");
        p.arrange(false, true, 0);
        assert_eq!(chosen(&p), ["g", "f", "d", "b", "a"]);
        assert_eq!(p.selected.len(), 5, "what's gone isn't selected");
        p.clear_selection();
        assert!(chosen(&p).is_empty());
        p.select_only(&t.0.join("b"));
        assert_eq!(chosen(&p), ["b"]);
    }

    #[test]
    fn quick_path_comparison_agrees_with_the_slow_one() {
        let v = ["/a/b", "/a/b/", "/a//b", "/a/./b", "/a/b/.", "/a/b/..", "/a/bb", "/c/b", "a/b", "b", "/a/.b", "/a/b.", "/", "", ".", "/a/b/c", "/ab"];
        for a in v {
            for b in v {
                let (a, b) = (Path::new(a), Path::new(b));
                assert_eq!(same(a, b), a == b, "{a:?} and {b:?}");
                assert!(a != b || Ends::of(&HashSet::from([a.to_path_buf()])).may_have(b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn arrows_keep_their_column_across_groups() {
        let t = Temp::new();
        let mut p = pane(&t, &["a/", "b/", "c/", "d/", "e.png", "f.png", "g.txt"]);
        p.look = Look { grid: true, group: GroupBy::Kind, ..Look::default() };
        p.arrange(false, true, 0);
        p.cols.set(3);
        let go = |p: &mut Pane, dx, dy| {
            p.cursor = p.step(dx, dy);
            crate::fs::display_name(p.cursor.as_ref().unwrap())
        };
        p.cursor = Some(t.0.join("b"));
        assert_eq!(go(&mut p, 0, 1), "d", "a short line gives its last tile");
        assert_eq!(go(&mut p, 0, 1), "e.png");
        assert_eq!(go(&mut p, 1, 0), "f.png");
        assert_eq!(go(&mut p, 0, 1), "g.txt");
        assert_eq!(go(&mut p, 0, 1), "g.txt");
        assert_eq!(go(&mut p, 0, -1), "e.png");
    }

    #[test]
    fn patterns_match_like_a_shell() {
        assert!(glob("*.JPG", "photo.jpg") && glob("a?c*", "abcd") && glob("*", "x"));
        assert!(!glob("*.jpg", "photo.jpeg") && !glob("a?c", "ac") && !glob("", "x"));
        assert!(glob("oto", "photo.jpg"), "plain text matches anywhere");
    }

    #[test]
    fn looks_round_trip() {
        let l = Look { grid: true, sort: SortBy::Modified, descending: true, group: GroupBy::Modified };
        assert_eq!(Look::parse(&l.code()), Some(l));
        assert_eq!(Look::parse("nonsense"), None);
    }
}
