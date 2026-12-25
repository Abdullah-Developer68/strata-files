//! Pictures for the files on screen. The view asks while it draws; a small crew of threads finds
//! or makes the picture, newest request first, and the window draws again when it's there.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use rune::{Image, ImageCache, Waker};

use super::Mail;
use crate::fs::entry::Entry;
use crate::fs::{mime, thumbs};

enum State {
    Asked,
    None,
    /// Where the picture is, and it decoded at each size asked for, with when it was last drawn.
    Ready(PathBuf, HashMap<u32, (Image, u64)>),
}

/// One picture at a size of its own.
struct Large {
    path: PathBuf,
    modified: i64,
    image: Image,
    drawn: u64,
}

struct Request {
    path: PathBuf,
    mime: &'static str,
    cat: mime::Cat,
    size: u64,
    modified: i64,
}

#[derive(Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    ready: Condvar,
}

#[derive(Default)]
struct Waiting {
    /// In the order they're drawn, which is the order the crew takes them.
    list: VecDeque<Request>,
    /// The window has gone, and nobody wants the rest.
    closed: bool,
}

impl Queue {
    /// Sleeps until there's something to do. `None` once the window has closed.
    fn next(&self) -> Option<Request> {
        let waiting = self.waiting.lock().unwrap();
        let mut waiting = self.ready.wait_while(waiting, |w| w.list.is_empty() && !w.closed).unwrap();
        if waiting.closed { None } else { waiting.list.pop_front() }
    }
}

pub struct Thumbs {
    mail: Mail,
    images: RefCell<Option<ImageCache>>,
    known: RefCell<HashMap<PathBuf, (i64, State)>>,
    /// How many of those there may be before the ones without a picture in memory are forgotten.
    limit: Cell<usize>,
    icons: RefCell<HashMap<(String, u32), Image>>,
    /// The one image being looked at closely.
    large: RefCell<Option<Large>>,
    /// Goes up with every picture drawn.
    clock: Cell<u64>,
    /// What that was when the last drawing of the window began.
    began: Cell<u64>,
    /// The memory the decoded pictures in `known` take, at most.
    held: Cell<usize>,
    /// Pictures still being read. The window draws again as they finish.
    loading: RefCell<Vec<Image>>,
    queue: Arc<Queue>,
    crew: Cell<bool>,
    /// Makes each picture when it is asked for, so that a snapshot has them all.
    pub at_once: Cell<bool>,
}

/// The most threads that make pictures. The machine keeps a third of its cores for the rest.
const CREW: usize = 8;
/// Pictures remembered at least.
const KNOWN: usize = 4000;
/// The memory decoded pictures may take before the ones drawn longest ago are let go. What they
/// are cut back to is still more than fills a large screen several times over.
const HELD: usize = 320 << 20;

impl Thumbs {
    pub fn new(mail: Mail) -> Thumbs {
        Thumbs {
            mail,
            images: RefCell::new(None),
            known: RefCell::default(),
            limit: Cell::new(KNOWN),
            icons: RefCell::default(),
            large: RefCell::new(None),
            clock: Cell::new(0),
            began: Cell::new(0),
            held: Cell::new(0),
            loading: RefCell::default(),
            queue: Arc::default(),
            crew: Cell::new(false),
            at_once: Cell::new(false),
        }
    }

    pub fn attach(&self, waker: Waker) {
        *self.images.borrow_mut() = Some(ImageCache::new(waker));
    }

    fn hire(&self) {
        if self.crew.replace(true) {
            return;
        }
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        for _ in 0..(cores * 2 / 3).clamp(2, CREW) {
            let (queue, mail) = (self.queue.clone(), self.mail.clone());
            std::thread::spawn(move || {
                // Drawing the window goes first. The programs this thread starts take after it.
                unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
                while let Some(r) = queue.next() {
                    let found = thumbs::source(&r.path, r.mime, r.cat, r.size, r.modified);
                    mail.post(move |s, _| s.thumbs.arrived(r.path, r.modified, found));
                }
            });
        }
    }

    /// Starts a new drawing of the window. What it shows is asked for again as it's drawn, so
    /// files that have gone by since the last one don't hold up the ones in view.
    pub fn drawing(&self) {
        self.began.set(self.clock.get());
        let mut waiting = self.queue.waiting.lock().unwrap();
        if !waiting.list.is_empty() {
            let mut known = self.known.borrow_mut();
            for r in waiting.list.drain(..) {
                known.remove(&r.path);
            }
        }
    }

    /// Keeps only the pictures on screen. The others are read again if they come back to it.
    pub fn rest(&self) {
        self.held.set(let_go(&mut self.known.borrow_mut(), |drawn, _| drawn > self.began.get()));
        let mut large = self.large.borrow_mut();
        if large.as_ref().is_some_and(|l| l.drawn <= self.began.get()) {
            *large = None;
        }
    }

    fn arrived(&self, path: PathBuf, modified: i64, found: Option<PathBuf>) {
        let state = found.map_or(State::None, |p| State::Ready(p, HashMap::new()));
        self.known.borrow_mut().insert(path, (modified, state));
    }

    /// Whether pictures asked for earlier can be drawn now.
    pub fn arriving(&self) -> bool {
        let mut loading = self.loading.borrow_mut();
        let before = loading.len();
        loading.retain(|i| !i.is_ready());
        loading.len() != before
    }

    fn start(&self, image: Image) -> Image {
        self.loading.borrow_mut().push(image.clone());
        image
    }

    /// The picture for a file at `side` points, when there is one yet. Asks for it otherwise.
    pub fn get(&self, e: &Entry, side: f32, scale: f32) -> Option<Image> {
        if !thumbs::wants(e.cat, e.mime, e.size) {
            return None;
        }
        let images = self.images.borrow();
        let images = images.as_ref()?;
        let mut known = self.known.borrow_mut();
        if known.len() > self.limit.get() {
            known.retain(|_, (_, state)| match state {
                State::Asked => true,
                State::None => false,
                State::Ready(_, sizes) => !sizes.is_empty(),
            });
            self.limit.set(KNOWN.max(known.len() * 2));
        }
        if self.held.get() > HELD {
            self.held.set(let_go(&mut known, |_, taken| taken <= HELD / 4 * 3));
        }
        let at_once = self.at_once.get();
        if at_once && !known.contains_key(&e.path) {
            let state = thumbs::source(&e.path, e.mime, e.cat, e.size, e.modified).map_or(State::None, |p| State::Ready(p, HashMap::new()));
            known.insert(e.path.clone(), (e.modified, state));
        }
        match known.get_mut(&e.path) {
            Some((at, State::Ready(p, sizes))) if *at == e.modified => {
                self.clock.set(self.clock.get() + 1);
                let (image, drawn) = sizes.entry(side.to_bits()).or_insert_with(|| {
                    self.held.set(self.held.get() + weight(side * scale));
                    (self.start(images.file_scaled(&*p, side, scale)), 0)
                });
                *drawn = self.clock.get();
                if at_once {
                    let _ = image.wait();
                }
                return (image.size().is_some()).then(|| image.clone());
            }
            Some((at, _)) if *at == e.modified => return None,
            _ => {}
        }
        known.insert(e.path.clone(), (e.modified, State::Asked));
        self.hire();
        let mut waiting = self.queue.waiting.lock().unwrap();
        waiting.list.push_back(Request { path: e.path.clone(), mime: e.mime, cat: e.cat, size: e.size, modified: e.modified });
        self.queue.ready.notify_one();
        None
    }

    /// A picture as sharp as `side` points allow, for looking at one file: the image itself when
    /// it can be read, otherwise its thumbnail. The thumbnail stands in while the image loads.
    pub fn full(&self, e: &Entry, side: f32, scale: f32) -> Option<Image> {
        let small = self.get(e, 256.0, scale);
        if !thumbs::decodes(e.mime) || e.size > 200 << 20 {
            return small;
        }
        // The copy that's kept of a large picture is as sharp as a small view of it can be.
        let kept = |s: &(i64, State)| matches!(&s.1, State::Ready(p, _) if thumbs::is_kept(p));
        if side * scale <= thumbs::SIDE as f32 && self.known.borrow().get(&e.path).is_some_and(kept) {
            return self.get(e, side, scale).or(small);
        }
        let images = self.images.borrow();
        let images = images.as_ref()?;
        let mut large = self.large.borrow_mut();
        if large.as_ref().is_none_or(|l| l.path != e.path || l.modified != e.modified) {
            let image = self.start(images.file_scaled(&*e.path, side, scale));
            *large = Some(Large { path: e.path.clone(), modified: e.modified, image, drawn: 0 });
        }
        let l = large.as_mut()?;
        self.clock.set(self.clock.get() + 1);
        l.drawn = self.clock.get();
        if self.at_once.get() {
            let _ = l.image.wait();
        }
        l.image.size().is_some().then(|| l.image.clone()).or(small)
    }

    /// An installed application's icon.
    pub fn icon(&self, name: &str, side: f32, scale: f32) -> Option<Image> {
        if name.is_empty() {
            return None;
        }
        let images = self.images.borrow();
        let images = images.as_ref()?;
        let mut icons = self.icons.borrow_mut();
        let image = icons.entry((name.to_owned(), side.to_bits())).or_insert_with(|| {
            self.start(if name.starts_with('/') { images.file_scaled(Path::new(name), side, scale) } else { images.themed_icon(&[name], None, side, scale) })
        });
        image.size().is_some().then(|| image.clone())
    }
}

/// The bytes a square picture takes with its smaller copies. Others take less.
fn weight(px: f32) -> usize {
    (px * px * 4.0 * 4.0 / 3.0) as usize
}

/// Drops the decoded pictures drawn longest ago, from the first that `keep` turns down, and
/// returns what the rest take. It's asked with when each was drawn, and what those up to it take.
/// Where each came from stays known, so one that's looked at again only decodes.
fn let_go(known: &mut HashMap<PathBuf, (i64, State)>, keep: impl Fn(u64, usize) -> bool) -> usize {
    let mut all = Vec::new();
    for (_, state) in known.values_mut() {
        if let State::Ready(_, sizes) = state {
            all.extend(sizes.values().map(|(i, drawn)| (*drawn, i.size().map_or(0, |[w, h]| weight((w as f32 * h as f32).sqrt())))));
        }
    }
    all.sort_unstable_by(|a, b| b.cmp(a));
    let (mut kept, mut since) = (0, 0);
    for (drawn, bytes) in all {
        if !keep(drawn, kept + bytes) {
            since = drawn;
            break;
        }
        kept += bytes;
    }
    for (_, state) in known.values_mut() {
        if let State::Ready(_, sizes) = state {
            sizes.retain(|_, (_, drawn)| *drawn > since);
        }
    }
    kept
}

impl Drop for Thumbs {
    /// Sends the crew home with the window.
    fn drop(&mut self) {
        if let Ok(mut w) = self.queue.waiting.lock() {
            w.closed = true;
        }
        self.queue.ready.notify_all();
    }
}
