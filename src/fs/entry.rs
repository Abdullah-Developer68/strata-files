//! A folder's contents, and the orders they can be shown in.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::mime::{self, Cat};

/// One file or folder as the lists show it.
#[derive(Hash, Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub is_link: bool,
    /// A link whose target is gone.
    pub broken: bool,
    pub hidden: bool,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: i64,
    pub accessed: i64,
    pub created: i64,
    pub mode: u32,
    pub cat: Cat,
    pub mime: &'static str,
    /// How many things a folder holds, once counted.
    pub items: Option<u32>,
    /// Where a trashed or recent item came from, and when it got there.
    pub origin: Option<PathBuf>,
    pub stamp: i64,
}

impl Entry {
    /// Reads one path. Links show what they point at, with `is_link` set.
    pub fn read(path: PathBuf) -> io::Result<Entry> {
        let own = path.symlink_metadata()?;
        let name = super::display_name(&path);
        Ok(Entry::from_meta(path, name, &own))
    }

    pub fn from_meta(path: PathBuf, name: String, own: &std::fs::Metadata) -> Entry {
        let is_link = own.file_type().is_symlink();
        let target = if is_link { path.metadata().ok() } else { None };
        let broken = is_link && target.is_none();
        let meta = target.as_ref().unwrap_or(own);
        let is_dir = meta.is_dir();
        let mode = meta.mode();
        let mime = if is_dir {
            "inode/directory"
        } else if broken {
            "inode/symlink"
        } else if !meta.is_file() {
            special(mode)
        } else {
            match mime::from_name(&name) {
                Some(m) => m,
                None if meta.len() == 0 => "application/x-zerosize",
                None if mode & 0o111 != 0 => "application/x-executable",
                None => "application/octet-stream",
            }
        };
        Entry {
            hidden: name.starts_with('.') || (name.ends_with('~') && !is_dir),
            is_dir,
            is_link,
            broken,
            size: if is_dir { 0 } else { meta.len() },
            modified: meta.mtime(),
            accessed: meta.atime(),
            created: meta.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(meta.ctime(), |d| d.as_secs() as i64),
            mode,
            cat: if is_dir { Cat::Folder } else { mime::category(mime) },
            mime,
            items: None,
            origin: None,
            stamp: 0,
            path,
            name,
        }
    }

    /// Names the entry's row or tile among everything in the window.
    pub fn key(&self) -> String {
        key(&self.path)
    }
}

/// The same for a path. It has no `/`, which Rune takes for a step from one element into another:
/// it would spell every such key out again, and compare it piece by piece, each time it looks
/// for a row.
pub fn key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\u{1f}")
}

fn special(mode: u32) -> &'static str {
    match mode & libc::S_IFMT {
        libc::S_IFIFO => "inode/fifo",
        libc::S_IFSOCK => "inode/socket",
        libc::S_IFCHR => "inode/chardevice",
        libc::S_IFBLK => "inode/blockdevice",
        _ => "application/octet-stream",
    }
}

/// Everything directly in `dir`. `stop` is asked now and then so a folder left behind stops
/// being read.
pub fn list(dir: &Path, stop: super::Stop) -> io::Result<Vec<Entry>> {
    let hidden = std::fs::read_to_string(dir.join(HIDDEN)).unwrap_or_default();
    let hidden = names(&hidden);
    let mut items = Vec::new();
    for (i, item) in std::fs::read_dir(dir)?.enumerate() {
        if i % 256 == 255 && stop() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        items.extend(item);
    }
    // Asking about each file takes most of the time, and can be done side by side.
    let parts: Vec<&[std::fs::DirEntry]> = items.chunks(512).collect();
    let mut out = Vec::with_capacity(items.len());
    for part in super::spread(&parts, |part, _| if stop() { Vec::new() } else { part.iter().filter_map(|i| read(i, &hidden)).collect() }) {
        out.extend(part);
    }
    if stop() { Err(io::ErrorKind::Interrupted.into()) } else { Ok(out) }
}

/// The file in a folder that names others to hide there, one on each line.
pub const HIDDEN: &str = ".hidden";

fn names(text: &str) -> HashSet<&str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect()
}

/// `None` for a file that went between being listed and being read.
fn read(item: &std::fs::DirEntry, hidden: &HashSet<&str>) -> Option<Entry> {
    let meta = item.metadata().ok()?;
    let name = item.file_name().to_string_lossy().into_owned();
    let mut e = Entry::from_meta(item.path(), name, &meta);
    e.hidden |= hidden.contains(e.name.as_str());
    Some(e)
}

/// Some of what's directly in `dir`, as [`list`] would have it now: `None` for what's gone.
pub fn again(dir: &Path, paths: Vec<PathBuf>) -> Vec<(PathBuf, Option<Entry>)> {
    let hidden = std::fs::read_to_string(dir.join(HIDDEN)).unwrap_or_default();
    let hidden = names(&hidden);
    let look = |p: PathBuf| {
        let found = Entry::read(p.clone()).ok().map(|mut e| {
            e.hidden |= hidden.contains(e.name.as_str());
            e
        });
        (p, found)
    };
    paths.into_iter().map(look).collect()
}

/// How many things a folder holds, hidden ones included only when they're shown.
pub fn count(dir: &Path, hidden: bool) -> Option<u32> {
    let items = std::fs::read_dir(dir).ok()?.flatten();
    Some(if hidden {
        items.count() as u32
    } else {
        items.filter(|i| !i.file_name().as_encoded_bytes().starts_with(b".")).count() as u32
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortBy {
    Name,
    Size,
    Kind,
    Modified,
    Created,
    Accessed,
    /// When it was trashed, starred or last opened.
    Stamp,
}

impl SortBy {
    pub const ALL: [SortBy; 6] = [SortBy::Name, SortBy::Modified, SortBy::Size, SortBy::Kind, SortBy::Created, SortBy::Accessed];

    pub fn label(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::Size => "Size",
            SortBy::Kind => "Type",
            SortBy::Modified => "Modified",
            SortBy::Created => "Created",
            SortBy::Accessed => "Accessed",
            SortBy::Stamp => "Date",
        }
    }

    pub fn from_label(s: &str) -> Option<SortBy> {
        SortBy::ALL.into_iter().chain([SortBy::Stamp]).find(|x| x.label() == s)
    }

    /// Dates and sizes read best biggest first.
    pub fn starts_descending(self) -> bool {
        !matches!(self, SortBy::Name | SortBy::Kind)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupBy {
    None,
    Kind,
    Modified,
    Size,
    Letter,
}

impl GroupBy {
    pub const ALL: [GroupBy; 5] = [GroupBy::None, GroupBy::Kind, GroupBy::Modified, GroupBy::Size, GroupBy::Letter];

    pub fn label(self) -> &'static str {
        match self {
            GroupBy::None => "No grouping",
            GroupBy::Kind => "Type",
            GroupBy::Modified => "Date modified",
            GroupBy::Size => "Size",
            GroupBy::Letter => "First letter",
        }
    }

    pub fn from_label(s: &str) -> Option<GroupBy> {
        GroupBy::ALL.into_iter().find(|x| x.label() == s)
    }
}

/// Where each ASCII character sorts, in any case: punctuation before letters, as file managers do.
const ASCII_ORDER: [u8; 128] = {
    let mut t = [0; 128];
    let mut c = 0;
    while c < 128 {
        let lower = (c as u8).to_ascii_lowercase();
        t[c] = if lower.is_ascii_alphanumeric() { 128 | lower } else { lower };
        c += 1;
    }
    t
};

/// Case-insensitive order that reads runs of digits as numbers, so `file 9` is before `file 10`.
/// Sorting a big folder calls this millions of times, so it works on bytes and keeps nothing.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    // Both always stand at the start of a character.
    let (mut i, mut j) = (0, 0);
    loop {
        // Names in one folder often start alike. Numbers are left to be read whole.
        while i < x.len() && j < y.len() && x[i] == y[j] && x[i].is_ascii() && !x[i].is_ascii_digit() {
            i += 1;
            j += 1;
        }
        let (c, d) = match (x.get(i), y.get(j)) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) => (*c, *d),
        };
        if c.is_ascii_digit() && d.is_ascii_digit() {
            let (n, m) = (number(x, &mut i), number(y, &mut j));
            match n.len().cmp(&m.len()).then_with(|| n.cmp(m)) {
                Ordering::Equal => {}
                o => return o,
            }
        } else if c.is_ascii() && d.is_ascii() {
            let (kc, kd) = (ASCII_ORDER[c as usize], ASCII_ORDER[d as usize]);
            if kc != kd {
                return kc.cmp(&kd);
            }
            i += 1;
            j += 1;
        } else {
            let (Some(c), Some(d)) = (a[i..].chars().next(), b[j..].chars().next()) else { return a.cmp(b) };
            let (lc, ld) = (fold(c), fold(d));
            if lc != ld {
                return lc.is_alphanumeric().cmp(&ld.is_alphanumeric()).then(lc.cmp(&ld));
            }
            i += c.len_utf8();
            j += d.len_utf8();
        }
    }
}

/// The digits at `at` without their leading zeros. Leaves `at` after them.
fn number<'a>(s: &'a [u8], at: &mut usize) -> &'a [u8] {
    let run = s[*at..].iter().position(|c| !c.is_ascii_digit()).map_or(s.len(), |n| *at + n);
    let from = s[*at..run].iter().position(|c| *c != b'0').map_or(run, |n| *at + n);
    *at = run;
    &s[from..run]
}

fn fold(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

/// What sorting asks of an entry. A big folder's keys lie side by side, where going through the
/// entries themselves would keep the processor waiting for memory.
#[derive(Clone, Copy)]
struct Key<'a> {
    at: u32,
    dir: bool,
    rank: (i64, i64),
    ext: &'a str,
    name: &'a str,
}

impl<'a> Key<'a> {
    fn of(e: &'a Entry, at: u32, by: SortBy) -> Key<'a> {
        let rank = match by {
            SortBy::Name => (0, 0),
            // Folders have no size of their own, so they go by what they hold.
            SortBy::Size => (e.size as i64, e.items.map_or(-1, i64::from)),
            SortBy::Kind => (e.cat as i64, 0),
            SortBy::Modified => (e.modified, 0),
            SortBy::Created => (e.created, 0),
            SortBy::Accessed => (e.accessed, 0),
            SortBy::Stamp => (e.stamp, 0),
        };
        let ext = if by == SortBy::Kind { super::split_ext(&e.name).1 } else { "" };
        Key { at, dir: e.is_dir, rank, ext, name: &e.name }
    }

    fn cmp(&self, b: &Key, by: SortBy, descending: bool, dirs_first: bool) -> Ordering {
        if dirs_first && self.dir != b.dir {
            return b.dir.cmp(&self.dir);
        }
        let o = self.rank.cmp(&b.rank).then_with(|| self.ext.cmp(b.ext));
        let o = if descending { o.reverse() } else { o };
        // Ties always read A to Z; only a sort by name turns the names round.
        o.then_with(|| {
            let n = natural(self.name, b.name);
            if by == SortBy::Name && descending { n.reverse() } else { n }
        })
    }
}

/// A stable sort that halves the work between two threads, `times` over, and joins the halves.
fn sort_halves<T: Copy + Send + Sync>(v: &mut [T], cmp: &(impl Fn(&T, &T) -> Ordering + Sync), times: u32) {
    let mid = v.len() / 2;
    let (a, b) = v.split_at_mut(mid);
    let halved = times > 0
        && std::thread::scope(|s| {
            let other = std::thread::Builder::new().spawn_scoped(s, || sort_halves(a, cmp, times - 1));
            sort_halves(b, cmp, times - 1);
            other.is_ok()
        });
    if !halved {
        return v.sort_by(cmp);
    }
    if mid == 0 || cmp(&v[mid - 1], &v[mid]).is_le() {
        return;
    }
    let left = v[..mid].to_vec();
    let (mut i, mut j) = (0, mid);
    while i < left.len() {
        // What's written is always behind what's still to be read.
        let to = i + j - mid;
        if j < v.len() && cmp(&v[j], &left[i]).is_lt() {
            v[to] = v[j];
            j += 1;
        } else {
            v[to] = left[i];
            i += 1;
        }
    }
}

/// Puts `ix`, places in `entries`, in the order the entries are shown.
pub fn sort_indices(entries: &[Entry], ix: &mut [u32], by: SortBy, descending: bool, dirs_first: bool) {
    let mut keys: Vec<Key> = ix.iter().map(|i| Key::of(&entries[*i as usize], *i, by)).collect();
    let cmp = |a: &Key, b: &Key| a.cmp(b, by, descending, dirs_first);
    if keys.is_sorted_by(|a, b| cmp(a, b).is_gt()) {
        // The same names the other way round.
        keys.reverse();
    } else {
        sort_halves(&mut keys, &cmp, if ix.len() > 8192 { 3 } else { 0 });
    }
    for (i, k) in ix.iter_mut().zip(keys) {
        *i = k.at;
    }
}

/// Where one more entry belongs among `ix`, places in `entries` that are in the order given.
pub fn place_of(entries: &[Entry], ix: &[u32], new: u32, by: SortBy, descending: bool, dirs_first: bool) -> usize {
    let key = |i: u32| Key::of(&entries[i as usize], i, by);
    let new = key(new);
    ix.partition_point(|i| key(*i).cmp(&new, by, descending, dirs_first).is_le())
}

/// Sorts the entries themselves, moving each only once.
pub fn sort_entries(entries: &mut [Entry], by: SortBy, descending: bool, dirs_first: bool) {
    let mut ix: Vec<u32> = (0..entries.len() as u32).collect();
    sort_indices(entries, &mut ix, by, descending, dirs_first);
    for i in 0..ix.len() {
        // Follows the round of entries that take each other's places.
        let mut cur = i;
        loop {
            let next = ix[cur] as usize;
            ix[cur] = cur as u32;
            if next == i {
                break;
            }
            entries.swap(cur, next);
            cur = next;
        }
    }
}

/// The heading an entry falls under, with a rank that orders the headings.
pub fn group_of(e: &Entry, by: GroupBy, now: i64) -> (i64, String) {
    Grouper::new(by, now).of(e)
}

/// A heading before it's written out, which only the first entry under it needs.
#[derive(Clone, Copy)]
pub enum GroupKey {
    Static(i64, &'static str),
    Year(i64),
    Letter(char),
}

impl GroupKey {
    /// Orders the headings, and tells them apart.
    pub fn rank(self) -> i64 {
        match self {
            GroupKey::Static(r, _) => r,
            GroupKey::Year(y) => 10_000 - y,
            GroupKey::Letter(c) => c as i64,
        }
    }

    pub fn label(self) -> String {
        match self {
            GroupKey::Static(_, s) => s.to_owned(),
            GroupKey::Year(y) => y.to_string(),
            GroupKey::Letter(c) => c.to_string(),
        }
    }
}

/// [`group_of`] for many entries. The system answers slowly what the local time was at some
/// moment, so the dates of a whole folder are worked out from a few answers.
pub struct Grouper {
    by: GroupBy,
    zone: Zone,
    today: i64,
    year: i64,
}

impl Grouper {
    pub fn new(by: GroupBy, now: i64) -> Grouper {
        let l = rune::LocalTime::at(now * 1000);
        Grouper { by, zone: Zone::default(), today: (now + l.offset as i64).div_euclid(86_400), year: l.year as i64 }
    }

    pub fn of(&mut self, e: &Entry) -> (i64, String) {
        let k = self.key(e);
        (k.rank(), k.label())
    }

    pub fn key(&mut self, e: &Entry) -> GroupKey {
        if self.by == GroupBy::Modified { self.age_key(e.modified) } else { group_key(e, self.by) }
    }

    fn age_key(&mut self, t: i64) -> GroupKey {
        let offset = self.zone.offset(t);
        match self.today - (t + offset as i64).div_euclid(86_400) {
            i64::MIN..=0 => GroupKey::Static(0, "Today"),
            1 => GroupKey::Static(1, "Yesterday"),
            2..=6 => GroupKey::Static(2, "Previous 7 days"),
            7..=29 => GroupKey::Static(3, "Previous 30 days"),
            _ => {
                let year = rune::LocalTime::at_offset(t * 1000, offset).year as i64;
                if year == self.year { GroupKey::Static(4, "Earlier this year") } else { GroupKey::Year(year) }
            }
        }
    }
}

/// How far the local clock was from UTC at moments that are often on the same day.
#[derive(Default)]
struct Zone {
    /// The day asked about last, which is often asked about again.
    last: Option<(i64, Option<i32>)>,
    /// The offset on days that start and end with the same one; `None` where the clock changed.
    days: std::collections::HashMap<i64, Option<i32>>,
}

impl Zone {
    fn offset(&mut self, t: i64) -> i32 {
        let at = |t: i64| rune::LocalTime::at(t * 1000).offset;
        let day = t.div_euclid(86_400);
        let whole = match self.last {
            Some((d, whole)) if d == day => whole,
            _ => *self.days.entry(day).or_insert_with(|| {
                let start = at(day * 86_400);
                (start == at((day + 1) * 86_400)).then_some(start)
            }),
        };
        self.last = Some((day, whole));
        whole.unwrap_or_else(|| at(t))
    }
}

fn group_key(e: &Entry, by: GroupBy) -> GroupKey {
    match by {
        // Dates depend on today, which a [`Grouper`] knows.
        GroupBy::None | GroupBy::Modified => GroupKey::Static(0, ""),
        GroupBy::Kind => GroupKey::Static(e.cat as i64, e.cat.label()),
        GroupBy::Size => {
            const M: u64 = 1_000_000;
            if e.is_dir {
                return GroupKey::Static(0, "Folders");
            }
            match e.size {
                0 => GroupKey::Static(6, "Empty"),
                s if s >= 1000 * M => GroupKey::Static(1, "Over 1 GB"),
                s if s >= 100 * M => GroupKey::Static(2, "100 MB – 1 GB"),
                s if s >= 10 * M => GroupKey::Static(3, "10 – 100 MB"),
                s if s >= M => GroupKey::Static(4, "1 – 10 MB"),
                _ => GroupKey::Static(5, "Under 1 MB"),
            }
        }
        GroupBy::Letter => match e.name.trim_start_matches('.').chars().next() {
            Some(c) if c.is_alphabetic() => GroupKey::Letter(c.to_uppercase().next().unwrap_or(c)),
            Some(c) if c.is_ascii_digit() => GroupKey::Static(1, "0 – 9"),
            _ => GroupKey::Static(0, "Symbols"),
        },
    }
}

/// `1.2 MB`, in decimal units as GNOME shows sizes.
pub fn human_size(bytes: u64) -> String {
    if bytes < 1000 {
        return if bytes == 1 { "1 byte".into() } else { format!("{bytes} bytes") };
    }
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 999.95 && unit < 6 {
        v /= 1000.0;
        unit += 1;
    }
    let name = ["B", "kB", "MB", "GB", "TB", "PB", "EB"][unit];
    if v >= 100.0 { format!("{v:.0} {name}") } else { format!("{v:.1} {name}") }
}

/// `14:32` today, `Yesterday`, `12 Mar`, or `12 Mar 2023`.
pub fn human_date(t: i64, now: i64) -> String {
    if t <= 0 {
        return "—".into();
    }
    let l = rune::LocalTime::at(t * 1000);
    let n = rune::LocalTime::at(now * 1000);
    let day = |t: i64, off: i32| (t + off as i64).div_euclid(86_400);
    let age = day(now, n.offset) - day(t, l.offset);
    match age {
        0 => format!("{:02}:{:02}", l.hour, l.minute),
        1 => "Yesterday".into(),
        _ if l.year == n.year => format!("{} {}", l.day, MONTHS[l.month.clamp(1, 12) as usize - 1]),
        _ => format!("{} {} {}", l.day, MONTHS[l.month.clamp(1, 12) as usize - 1], l.year),
    }
}

/// `12 March 2024, 14:32:05`.
pub fn full_date(t: i64) -> String {
    if t <= 0 {
        return "Unknown".into();
    }
    let l = rune::LocalTime::at(t * 1000);
    format!("{} {} {}, {:02}:{:02}:{:02}", l.day, MONTHS[l.month.clamp(1, 12) as usize - 1], l.year, l.hour, l.minute, l.second)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `1 item`, `4 items`.
pub fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {one}s", thousands(n)) }
}

pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    #[test]
    fn numbers_sort_as_numbers() {
        let mut v = vec!["file 10", "File 9", "file 1", ".a", "apple", "_x"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, [".a", "_x", "apple", "file 1", "File 9", "file 10"]);
        assert_eq!(natural("a", "a"), Ordering::Equal);
        assert_ne!(natural("a", "A"), Ordering::Equal);
    }

    #[test]
    fn the_order_reads_characters_numbers_and_case() {
        /// The same order spelled out one character at a time.
        fn plain(a: &str, b: &str) -> Ordering {
            let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
            loop {
                match (x.peek().copied(), y.peek().copied()) {
                    (None, None) => return a.cmp(b),
                    (None, _) => return Ordering::Less,
                    (_, None) => return Ordering::Greater,
                    (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                        let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                            let n: String = std::iter::from_fn(|| it.next_if(char::is_ascii_digit)).collect();
                            n.trim_start_matches('0').to_owned()
                        };
                        let (n, m) = (take(&mut x), take(&mut y));
                        match n.len().cmp(&m.len()).then_with(|| n.cmp(&m)) {
                            Ordering::Equal => {}
                            o => return o,
                        }
                    }
                    (Some(c), Some(d)) => {
                        let (lc, ld) = (fold(c), fold(d));
                        if lc != ld {
                            return lc.is_alphanumeric().cmp(&ld.is_alphanumeric()).then(lc.cmp(&ld));
                        }
                        x.next();
                        y.next();
                    }
                }
            }
        }
        let parts = ["", "a", "A", "b", "0", "00", "7", "007", "10", "9", " ", "-", ".", "_", "é", "É", "ß", "İ", "日", "٣", "🙂", "~"];
        let mut names = Vec::new();
        for a in parts {
            for b in parts {
                names.push(format!("{a}{b}"));
                names.push(format!("x{a}1{b}"));
            }
        }
        for a in &names {
            for b in &names {
                assert_eq!(natural(a, b), plain(a, b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn lists_links_and_hidden_files() {
        let t = Temp::new();
        t.file("a.txt", "hello");
        t.file(".secret", "");
        t.file("listed.txt", "");
        t.file(".hidden", "listed.txt\n");
        t.dir("folder");
        std::os::unix::fs::symlink("folder", t.0.join("to-folder")).unwrap();
        std::os::unix::fs::symlink("nowhere", t.0.join("dangling")).unwrap();
        let v = list(&t.0, &|| false).unwrap();
        let get = |n: &str| v.iter().find(|e| e.name == n).unwrap();
        assert_eq!(get("a.txt").size, 5);
        assert!(get(".secret").hidden && get("listed.txt").hidden && !get("a.txt").hidden);
        assert!(get("to-folder").is_dir && get("to-folder").is_link);
        assert!(get("dangling").broken);
        assert!(list(&t.0.join("missing"), &|| false).is_err());
    }

    #[test]
    fn folders_stay_first_both_ways() {
        let t = Temp::new();
        t.file("a.txt", "");
        t.dir("z");
        let mut v = list(&t.0, &|| false).unwrap();
        for descending in [false, true] {
            sort_entries(&mut v, SortBy::Name, descending, true);
            assert_eq!(v[0].name, "z");
        }
        sort_entries(&mut v, SortBy::Name, false, false);
        assert_eq!(v[0].name, "a.txt");
    }

    #[test]
    fn sizes_and_counts_read_well() {
        assert_eq!(human_size(1), "1 byte");
        assert_eq!(human_size(999), "999 bytes");
        assert_eq!(human_size(1500), "1.5 kB");
        assert_eq!(human_size(999_960), "1.0 MB");
        assert_eq!(human_size(250_000_000), "250 MB");
        assert_eq!(plural(1, "item"), "1 item");
        assert_eq!(plural(12_345, "item"), "12,345 items");
    }

    #[test]
    fn dates_group_by_age() {
        let t = Temp::new();
        let mut e = Entry::read(t.file("a", "")).unwrap();
        let now = now();
        assert_eq!(group_of(&e, GroupBy::Modified, now).1, "Today");
        e.modified = now - 86_400;
        assert_eq!(group_of(&e, GroupBy::Modified, now).1, "Yesterday");
        e.modified = now - 86_400 * 800;
        assert!(group_of(&e, GroupBy::Modified, now).1.parse::<i32>().is_ok());
    }

    #[test]
    fn a_days_offset_is_the_offset_of_its_moments() {
        // Ten years by odd steps, over every change of the clocks this system has.
        let mut z = Zone::default();
        for t in (1_300_000_000..1_620_000_000).step_by(86_400 / 5 + 7) {
            assert_eq!(z.offset(t), rune::LocalTime::at(t * 1000).offset, "{t}");
        }
    }

    /// The order in plain words, to check the quick one against.
    fn plainly(a: &Entry, b: &Entry, by: SortBy, descending: bool, dirs_first: bool) -> Ordering {
        if dirs_first && a.is_dir != b.is_dir {
            return b.is_dir.cmp(&a.is_dir);
        }
        let o = match by {
            SortBy::Name => Ordering::Equal,
            SortBy::Size => a.size.cmp(&b.size).then(a.items.cmp(&b.items)),
            SortBy::Kind => a.cat.cmp(&b.cat).then_with(|| super::super::split_ext(&a.name).1.cmp(super::super::split_ext(&b.name).1)),
            SortBy::Modified => a.modified.cmp(&b.modified),
            SortBy::Created => a.created.cmp(&b.created),
            SortBy::Accessed => a.accessed.cmp(&b.accessed),
            SortBy::Stamp => a.stamp.cmp(&b.stamp),
        };
        let o = if descending { o.reverse() } else { o };
        let n = natural(&a.name, &b.name);
        o.then(if by == SortBy::Name && descending { n.reverse() } else { n })
    }

    #[test]
    fn a_big_folder_sorts_as_a_small_one_does() {
        // Enough for several threads, with many ties: whole names repeat, as in the trash.
        let all: Vec<Entry> = (0..20_000u64)
            .map(|i| {
                let k = (i.wrapping_mul(2_654_435_761) >> 16) % 9_000;
                let is_dir = k % 17 == 0;
                let name = format!("{}{k}{}", ["item ", "Item_", "é"][k as usize % 3], ["", ".txt", ".tar.gz", ".PNG", "~"][k as usize % 5]);
                Entry {
                    path: PathBuf::from(format!("/{i}/{name}")),
                    is_dir,
                    is_link: false,
                    broken: false,
                    hidden: false,
                    size: if is_dir { 0 } else { k % 50 },
                    modified: (k % 100) as i64,
                    accessed: (k % 7) as i64,
                    created: -((k % 9) as i64),
                    mode: 0o644,
                    cat: if is_dir { Cat::Folder } else { mime::category(mime::from_name(&name).unwrap_or_default()) },
                    mime: "",
                    items: (is_dir && k % 3 > 0).then_some((k % 10) as u32),
                    origin: None,
                    stamp: (k % 11) as i64,
                    name,
                }
            })
            .collect();
        for by in [SortBy::Name, SortBy::Size, SortBy::Kind, SortBy::Modified, SortBy::Created, SortBy::Accessed, SortBy::Stamp] {
            for (descending, dirs_first) in [(false, true), (true, true), (false, false), (true, false)] {
                let mut want: Vec<&Entry> = all.iter().collect();
                want.sort_by(|a, b| plainly(a, b, by, descending, dirs_first));
                let mut got = all.clone();
                sort_entries(&mut got, by, descending, dirs_first);
                assert!(got.iter().eq(want), "{by:?}, descending {descending}, folders first {dirs_first}");
            }
        }
    }

    #[test]
    fn a_folder_reads_the_same_on_many_threads() {
        let t = Temp::new();
        for i in 0..1_500 {
            t.file(&format!("{i}.txt"), "");
        }
        t.file(".hidden", "7.txt\n");
        let all = list(&t.0, &|| false).unwrap();
        let on_disk: Vec<PathBuf> = std::fs::read_dir(&t.0).unwrap().map(|i| i.unwrap().path()).collect();
        assert!(all.iter().map(|e| &e.path).eq(&on_disk));
        assert_eq!(all.iter().filter(|e| e.hidden).count(), 2);
        assert_eq!(list(&t.0, &|| true).unwrap_err().kind(), io::ErrorKind::Interrupted);
    }
}
