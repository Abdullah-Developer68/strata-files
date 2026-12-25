//! Runs commands: what each [`Act`] does, and when it's available.

use std::path::{Path, PathBuf};

use rune::{ClipboardOffer, PointerPress, Tx};

use super::act::Act;
use super::pane::{Location, Look};
use super::show::{Connect, Dialog, Naming, Purpose, field};
use super::{Files, GRID_TILES, LIST_ROWS, Menu, MenuKind, Theme};
use crate::fs::entry::Entry;
use crate::fs::mime::{self, Cat};
use crate::fs::ops::Verb;
use crate::fs::{self, apps, places};

/// The clipboard type GNOME's own file manager reads and writes: `copy` or `cut`, then URIs.
const GNOME: &str = "x-special/gnome-copied-files";

impl Files {
    /// Whether a command makes sense right now. Menus leave out or grey the ones that don't.
    pub fn can(&self, act: Act) -> bool {
        let p = self.pane();
        let n = p.selected.len();
        let dir = p.loc.dir().is_some();
        let trash = self.in_trash();
        let one = || (n == 1).then(|| p.chosen().first().copied()).flatten();
        match act {
            Act::Open | Act::OpenWith | Act::QuickLook if trash => n == 1 && act == Act::QuickLook,
            Act::Open | Act::CopyPath | Act::CopyName | Act::Properties => n > 0 || (act == Act::Properties && dir),
            Act::OpenTab | Act::OpenWindow => n > 0 && !trash && p.totals().dirs == p.totals().count,
            Act::OpenWith => n > 0 && p.totals().dirs == 0,
            Act::QuickLook => n == 1 || p.cursor.is_some(),
            Act::Cut | Act::Copy => n > 0,
            Act::MoveTo | Act::CopyTo => n > 0,
            Act::Star | Act::Duplicate | Act::Rename | Act::Compress | Act::Trash => n > 0 && !trash,
            Act::Delete => n > 0,
            Act::Restore => n > 0 && p.loc == Location::Trash,
            Act::EmptyTrash => self.trash_full,
            Act::Extract | Act::ExtractTo => !trash && n > 0 && p.totals().archives == p.totals().count && (n == 1 || act == Act::Extract),
            Act::Checksums => one().is_some_and(|e| !e.is_dir),
            Act::Paste | Act::PasteLink | Act::NewFolder | Act::NewFile | Act::Terminal | Act::Usage => dir && !trash,
            Act::NewFolderWith => dir && !trash && n > 0,
            Act::Bookmark => dir && p.loc.dir().is_some_and(|d| !self.bookmarks.iter().any(|b| b.path == d)),
            Act::Undo => !self.undo.is_empty(),
            Act::Redo => !self.redo.is_empty(),
            Act::SelectAll | Act::Invert | Act::SelectPattern => !p.shown.is_empty(),
            Act::SelectNone => n > 0,
            Act::Back => !p.back.is_empty() || p.search.is_some(),
            Act::Forward => !p.forward.is_empty(),
            Act::Up => p.loc.dir().is_none_or(|d| d.parent().is_some()),
            Act::ReopenTab => !self.closed.is_empty(),
            Act::NextTab | Act::PrevTab => self.tabs.len() > 1,
            Act::OtherPane => self.tab().panes.len() > 1,
            _ => true,
        }
    }

    pub fn in_trash(&self) -> bool {
        match &self.pane().loc {
            Location::Trash => true,
            Location::Dir(d) => fs::trash::is_in_trash(d),
            _ => false,
        }
    }

    /// The selection as entries of its own, or the item under the cursor.
    fn targets(&self) -> Vec<Entry> {
        let p = self.pane();
        let v: Vec<Entry> = p.chosen().into_iter().cloned().collect();
        if v.is_empty() { p.cursor.as_deref().and_then(|c| p.entry(c)).cloned().into_iter().collect() } else { v }
    }

    pub fn act(&mut self, act: Act, tx: &mut Tx) {
        self.menu = None;
        if !self.can(act) {
            return;
        }
        let here = self.pane().loc.dir().map(Path::to_path_buf);
        let paths = || self.pane().chosen_paths();
        match act {
            Act::Open => {
                let t = self.targets();
                self.open(t);
            }
            Act::OpenTab => {
                for p in paths().into_iter().rev() {
                    self.open_tab(Location::Dir(p), false);
                }
            }
            Act::OpenWindow => {
                for p in paths() {
                    crate::ui::open_window(Location::Dir(p));
                }
            }
            Act::OpenWith => {
                let t = self.targets();
                if let Some(e) = t.first() {
                    let mime = e.mime;
                    self.open_with(t.into_iter().map(|e| e.path).collect(), mime);
                }
            }
            Act::QuickLook => {
                if self.pane().selected.is_empty()
                    && let Some(c) = self.pane().cursor.clone()
                {
                    self.pane_mut().select_only(&c);
                }
                self.dialog = Some(Dialog::QuickLook);
            }
            Act::Cut => self.copy_files(true, tx),
            Act::Copy => self.copy_files(false, tx),
            Act::Paste => self.paste(false, tx),
            Act::PasteLink => self.paste(true, tx),
            Act::Duplicate => {
                let items = paths();
                let Some(dir) = items.first().and_then(|p| p.parent()).map(Path::to_path_buf) else { return };
                self.transfer(Verb::Copy, items, dir);
            }
            Act::CopyPath => {
                let v = paths();
                tx.copy(lines(v.iter().map(|p| p.to_string_lossy().into_owned())));
                self.toast(if v.len() == 1 { "Path copied".to_owned() } else { format!("{} paths copied", v.len()) });
            }
            Act::CopyName => {
                let v = paths();
                tx.copy(lines(v.iter().map(|p| fs::display_name(p))));
                self.toast(if v.len() == 1 { "Name copied".to_owned() } else { format!("{} names copied", v.len()) });
            }
            Act::MoveTo => self.open_palette(Purpose::MoveTo(paths())),
            Act::CopyTo => self.open_palette(Purpose::CopyTo(paths())),
            Act::Rename => {
                let mut t = self.targets();
                if t.len() > 1 {
                    self.start_batch(t);
                } else if let Some(e) = t.pop() {
                    self.start_rename(&e.path);
                    let id = self.pane().id;
                    tx.scroll_into_view_in(format!("view-{id}"), e.key().into_owned());
                }
            }
            Act::Trash => self.trash(paths()),
            Act::Delete => self.delete(paths()),
            Act::Restore => self.restore(paths()),
            Act::EmptyTrash => self.empty_trash(),
            Act::Compress => self.start_compress(paths()),
            Act::Extract => {
                for a in paths() {
                    if let Some(dir) = a.parent().map(Path::to_path_buf) {
                        self.extract(a, dir, None);
                    }
                }
            }
            Act::ExtractTo => {
                if let Some(a) = paths().pop() {
                    self.open_palette(Purpose::ExtractTo(a));
                }
            }
            Act::Star => self.toggle_star(&paths()),
            Act::Properties | Act::Checksums => {
                let mut t: Vec<Entry> = self.pane().chosen().into_iter().cloned().collect();
                if t.is_empty() {
                    t.extend(here.and_then(|d| Entry::read(d).ok()));
                }
                self.open_properties(t);
                if act == Act::Checksums {
                    self.compute_sums();
                }
            }
            Act::Undo => self.undo_last(),
            Act::Redo => self.redo_last(),
            Act::NewFolder => self.ask_name(Naming::Folder),
            Act::NewFolderWith => self.ask_name(Naming::FolderWith(paths())),
            Act::NewFile => self.ask_name(Naming::File(None)),
            Act::SelectAll => self.pane_mut().select_all(),
            Act::SelectNone => self.pane_mut().clear_selection(),
            Act::Invert => self.pane_mut().invert(),
            Act::SelectPattern => self.ask_name(Naming::Pattern),
            Act::Back => self.back(1),
            Act::Forward => self.forward(1),
            Act::Up => self.up(),
            Act::Home => self.go(Location::Dir(fs::home())),
            Act::Location => self.edit_location(None),
            Act::Reload => {
                let id = self.pane().id;
                self.pane_mut().stale = true;
                self.list(id, false);
                self.load_places();
            }
            Act::Bookmark => {
                if let Some(d) = here {
                    self.work("bookmark", move || places::add_bookmark(&d), |s, r, _| s.places_changed(r));
                    self.toast(format!("“{}” added to the sidebar", self.pane().loc.title()));
                }
            }
            Act::Terminal => {
                if let Some(d) = here {
                    self.start_terminal(d);
                }
            }
            Act::Usage => {
                if let Some(d) = here {
                    self.open_usage(d);
                }
            }
            Act::Search => {
                if self.pane().search.is_some() && self.pane().search.as_ref().is_some_and(|s| s.edit.focused) {
                    self.close_search();
                    tx.blur();
                } else {
                    self.open_search("");
                }
            }
            Act::SearchHome => {
                self.go(Location::Dir(fs::home()));
                self.open_search("");
            }
            Act::Palette => self.open_palette(Purpose::Command),
            Act::NewTab => {
                let loc = self.pane().loc.clone();
                self.open_tab(loc, true);
            }
            Act::CloseTab => {
                let id = self.tab().id;
                if self.tab().panes.len() > 1 {
                    self.toggle_split_off();
                } else if !self.close_tab(id) {
                    self.close_window(tx);
                }
            }
            Act::ReopenTab => {
                if let Some(l) = self.closed.pop() {
                    self.open_tab(l, true);
                }
            }
            Act::NextTab => self.show_tab((self.tab + 1) % self.tabs.len()),
            Act::PrevTab => self.show_tab((self.tab + self.tabs.len() - 1) % self.tabs.len()),
            Act::NewWindow => crate::ui::open_window(self.pane().loc.clone()),
            Act::Split => self.toggle_split(),
            Act::OtherPane => {
                let t = self.tab_mut();
                t.active = 1 - t.active.min(1);
            }
            Act::List => self.set_look(|l| l.grid = false),
            Act::Grid => self.set_look(|l| l.grid = true),
            Act::ZoomIn => self.zoom(1),
            Act::ZoomOut => self.zoom(-1),
            Act::ZoomReset => {
                if self.pane().look.grid { self.prefs.grid_zoom = 2 } else { self.prefs.list_zoom = 1 }
                self.save_prefs();
            }
            Act::Hidden => {
                self.prefs.hidden = !self.prefs.hidden;
                self.save_prefs();
                self.arrange_all();
                if self.pane().searching() {
                    let id = self.pane().id;
                    self.search_now(id);
                }
            }
            Act::Sidebar => {
                self.prefs.sidebar = !self.prefs.sidebar;
                self.save_prefs();
            }
            Act::Details => {
                self.prefs.details = !self.prefs.details;
                self.save_prefs();
            }
            Act::Theme => {
                self.prefs.theme = if self.dark.get() { Theme::Light } else { Theme::Dark };
                self.save_prefs();
            }
            Act::Connect => self.dialog = Some(Dialog::Connect(Connect { edit: field("", None), busy: false, error: None })),
            Act::Preferences => self.dialog = Some(Dialog::Preferences),
            Act::Shortcuts => self.dialog = Some(Dialog::Shortcuts(field("", None))),
            Act::About => self.dialog = Some(Dialog::About),
            Act::Close => self.close_window(tx),
        }
    }

    fn toggle_split_off(&mut self) {
        // Ctrl+W closes the pane it's pressed in and keeps the other.
        let t = self.tab_mut();
        t.active = 1 - t.active.min(1);
        self.toggle_split();
    }

    /// Closes the window, asking first when that would cut an operation short.
    pub fn close_window(&mut self, tx: &mut Tx) {
        if self.may_close() {
            tx.close_window();
        }
    }

    pub fn may_close(&mut self) -> bool {
        if self.ops.is_empty() {
            return true;
        }
        self.dialog = Some(Dialog::Confirm(super::show::Confirm {
            title: "Files are still being changed".into(),
            body: "Closing the window cancels what's running. Items that are finished stay where they are.".into(),
            button: "Cancel and close",
            danger: true,
            what: super::show::Sure::CloseWindow,
        }));
        false
    }

    pub fn zoom(&mut self, by: i32) {
        let grid = self.pane().look.grid;
        let (step, len) = if grid { (&mut self.prefs.grid_zoom, GRID_TILES.len()) } else { (&mut self.prefs.list_zoom, LIST_ROWS.len()) };
        let to = (*step as i32 + by).clamp(0, len as i32 - 1) as usize;
        if *step != to {
            *step = to;
            self.save_prefs();
        }
    }

    pub fn look(&self) -> Look {
        self.pane().look
    }

    // ---- Opening ----

    /// Opens items as a double click does: folders here, archives beside themselves, the rest
    /// in their applications.
    pub fn open(&mut self, items: Vec<Entry>) {
        let one = items.len() == 1;
        let mut files: Vec<Entry> = Vec::new();
        for e in items {
            if e.is_dir && one {
                return self.go(Location::Dir(e.path));
            } else if e.is_dir {
                self.open_tab(Location::Dir(e.path), false);
            } else if e.broken {
                self.toast_bad(format!("“{}” links to something that isn't there", e.name));
            } else {
                files.push(e);
            }
        }
        if files.is_empty() {
            return;
        }
        if one && mime::is_archive(files[0].mime) && files[0].path.parent().is_some_and(writable) {
            let a = files.remove(0).path;
            let dir = a.parent().map(Path::to_path_buf).unwrap_or_default();
            return self.extract(a, dir, None);
        }
        if one && runs(&files[0]) {
            let path = files.remove(0).path;
            return self.work("run", move || (apps::run(&path), path), |s, (r, path), _| {
                if let Err(e) = r {
                    s.toast_bad(format!("“{}” didn't start: {}", fs::display_name(&path), fs::explain(&e)));
                }
            });
        }
        let first = (files[0].path.clone(), files[0].mime);
        self.work(
            "open",
            move || {
                // Nothing opens this type yet: ask which application should.
                if one && apps::default_for(files[0].mime).is_none() {
                    return Err(None);
                }
                let v: Vec<(PathBuf, &str)> = files.iter().map(|e| (e.path.clone(), e.mime)).collect();
                apps::open(&v).map_err(Some)
            },
            move |s, r, _| match r {
                Ok(()) => {}
                Err(None) => s.open_with(vec![first.0], first.1),
                Err(Some(e)) => s.toast_bad(e),
            },
        );
    }

    pub fn start_terminal(&mut self, dir: PathBuf) {
        self.work("terminal", move || apps::terminal(&dir), |s, r, _| {
            if let Err(e) = r {
                s.toast_bad(format!("The terminal didn't start: {}", fs::explain(&e)));
            }
        });
    }

    // ---- The clipboard ----

    fn copy_files(&mut self, cut: bool, tx: &mut Tx) {
        let v = self.pane().chosen_paths();
        let uris: Vec<String> = v.iter().map(|p| fs::path_to_uri(p)).collect();
        let gnome = format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"));
        let offer = ClipboardOffer::new()
            .mime(GNOME, gnome.into_bytes())
            .mime("text/uri-list", uris.iter().map(|u| format!("{u}\r\n")).collect::<String>().into_bytes())
            .text(lines(v.iter().map(|p| p.to_string_lossy().into_owned())));
        tx.copy_formats(offer);
        let what = if v.len() == 1 { format!("“{}”", fs::display_name(&v[0])) } else { fs::entry::plural(v.len(), "item") };
        self.toast(if cut { format!("{what} will move when you paste") } else { format!("Copied {what}") });
        self.set_clip(Some((v, cut)));
    }

    fn paste(&mut self, link: bool, tx: &mut Tx) {
        let Some(dir) = self.pane().loc.dir().map(Path::to_path_buf) else { return };
        tx.read_clipboard_format(GNOME, move |s: &mut Files, bytes, tx| {
            if let Some((files, cut)) = bytes.as_deref().and_then(parse_gnome) {
                return s.paste_files(files, cut, link, dir, tx);
            }
            tx.read_clipboard(move |s: &mut Files, c, tx| {
                if !c.files().is_empty() {
                    let files = c.files().to_vec();
                    s.paste_files(files, false, link, dir, tx);
                } else if let Some(i) = c.image() {
                    let png = i.png().to_vec();
                    s.create("Pasted image.png".into(), move || {
                        let to = fs::unique_path(&dir, "Pasted image.png".as_ref());
                        std::fs::write(&to, png)?;
                        Ok(to)
                    });
                } else if let Some(files) = paths_in(c.text()) {
                    s.paste_files(files, false, link, dir, tx);
                } else if !c.text().trim().is_empty() {
                    let text = c.text().to_owned();
                    s.create("Pasted text.txt".into(), move || {
                        let to = fs::unique_path(&dir, "Pasted text.txt".as_ref());
                        std::fs::write(&to, text)?;
                        Ok(to)
                    });
                } else {
                    s.toast("There's nothing to paste");
                }
            });
        });
    }

    fn paste_files(&mut self, files: Vec<PathBuf>, cut: bool, link: bool, dir: PathBuf, tx: &mut Tx) {
        let verb = match (link, cut) {
            (true, _) => Verb::Link,
            (false, true) => Verb::Move,
            (false, false) => Verb::Copy,
        };
        if verb == Verb::Move {
            // Cut files paste once.
            self.set_clip(None);
            tx.copy("");
            if files.iter().all(|f| f.parent() == Some(&dir)) {
                return;
            }
        }
        self.transfer(verb, files, dir);
    }

    /// Notes what this program last put on the clipboard.
    pub(super) fn set_clip(&mut self, clip: Option<(Vec<PathBuf>, bool)>) {
        self.cut = clip.iter().filter(|(_, cut)| *cut).flat_map(|(v, _)| v.iter().cloned()).collect();
        self.clip = clip;
    }

    /// Whether this item is waiting to move, and so drawn faded.
    pub fn is_cut(&self, path: &Path) -> bool {
        self.cut.contains(path)
    }

    // ---- Menus ----

    pub fn open_menu(&mut self, kind: MenuKind, at: Option<PointerPress>) {
        self.menu = Some(Menu { kind, at, sub: None });
    }

    pub fn menu_from_keyboard(&mut self, _tx: &mut Tx) {
        let kind = if self.pane().selected.is_empty() { MenuKind::Background } else { MenuKind::Items };
        // With no pointer to hang from, the menu opens at the top of the files.
        self.open_menu(kind, Some(PointerPress { x: 280.0, y: 130.0 }));
    }
}

/// Programs run when opened. Scripts and everything else that happens to have the bit set open
/// in their application, so a double click can't surprise anyone.
fn runs(e: &Entry) -> bool {
    let program = matches!(e.mime, "application/x-executable" | "application/x-pie-executable" | "application/x-sharedlib" | "application/vnd.appimage");
    e.cat == Cat::App && program && e.mode & 0o111 != 0
}

fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY: `c` is a NUL-terminated string that outlives the call.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

fn lines(v: impl Iterator<Item = String>) -> String {
    v.collect::<Vec<_>>().join("\n")
}

/// Files another file manager put on the clipboard, and whether they were cut.
fn parse_gnome(bytes: &[u8]) -> Option<(Vec<PathBuf>, bool)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut l = text.lines();
    let cut = match l.next()?.trim() {
        "cut" => true,
        "copy" => false,
        _ => return None,
    };
    let files: Vec<PathBuf> = l.filter_map(|u| fs::uri_to_path(u.trim())).collect();
    (!files.is_empty()).then_some((files, cut))
}

/// Text that is nothing but the paths or addresses of files that exist.
fn paths_in(text: &str) -> Option<Vec<PathBuf>> {
    let v: Option<Vec<PathBuf>> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let p = if l.starts_with("file://") { fs::uri_to_path(l)? } else { PathBuf::from(l) };
            (p.is_absolute() && p.symlink_metadata().is_ok()).then_some(p)
        })
        .collect();
    v.filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::Temp;

    #[test]
    fn clipboards_from_other_programs() {
        assert_eq!(parse_gnome(b"cut\nfile:///a%20b\nfile:///c"), Some((vec!["/a b".into(), "/c".into()], true)));
        assert_eq!(parse_gnome(b"copy\nfile:///a\n"), Some((vec!["/a".into()], false)));
        assert_eq!(parse_gnome(b"hello"), None);
        let t = Temp::new();
        let f = t.file("x y.txt", "");
        let text = format!("{}\n{}\n", f.display(), fs::path_to_uri(&f));
        assert_eq!(paths_in(&text), Some(vec![f.clone(), f]));
        assert_eq!(paths_in("just words"), None);
        assert_eq!(paths_in("/nowhere/at/all"), None);
    }
}
