//! Right-click menus, and the ones that drop from buttons.

use std::path::{Path, PathBuf};

use rune::{El, Tx};
use rune_kit::{Kit, Menu, MenuEntry, MenuItem, Placement};

use super::look::Ui;
use super::{icons as ic, widgets as w};
use crate::app::act::{Act, keys, spec};
use crate::app::pane::Location;
use crate::app::show::Naming;
use crate::app::{Files, MenuKind};
use crate::fs;
use crate::fs::entry::SortBy;
use crate::fs::meta::TAGS;
use crate::fs::places::{self, VolumeKind};

/// A menu entry for a command.
fn cmd(act: Act) -> MenuItem {
    named(act, spec(act).label)
}

fn named(act: Act, label: &str) -> MenuItem {
    let i = MenuItem::new(label).icon(spec(act).icon).on_select_tx(move |s: &mut Files, tx: &mut Tx| s.act(act, tx));
    let k = keys(act);
    if k.is_empty() { i } else { i.shortcut(w::keyline(k)) }
}

/// An entry that does something and closes the menu.
fn item(label: &str, icon: &'static rune::Icon, f: impl Fn(&mut Files) + 'static) -> MenuItem {
    MenuItem::new(label).icon(icon).on_select(move |s: &mut Files| {
        s.menu = None;
        f(s);
    })
}

/// Adds the commands that are possible now, with separators between the groups that have any.
fn fill(s: &Files, mut m: Menu, groups: &[&[Act]]) -> Menu {
    let mut first = true;
    for g in groups {
        let acts: Vec<Act> = g.iter().copied().filter(|a| s.can(*a)).collect();
        if acts.is_empty() {
            continue;
        }
        if !std::mem::take(&mut first) {
            m = m.separator();
        }
        for a in acts {
            m = m.item(cmd(a).danger(matches!(a, Act::Delete | Act::EmptyTrash)));
        }
    }
    m
}

/// An entry that opens onto more of them.
fn more(s: &Files, id: &'static str, label: &str, icon: &'static rune::Icon, entries: Vec<MenuEntry>) -> MenuItem {
    let open = s.menu.as_ref().is_some_and(|m| m.sub == Some(id));
    MenuItem::new(label).key(id).icon(icon).submenu(entries, open).submenu_min_width(180.0).on_submenu(move |s: &mut Files, open| {
        if let Some(m) = &mut s.menu {
            if open {
                m.sub = Some(id);
            } else if m.sub == Some(id) {
                m.sub = None;
            }
        }
    })
}

/// The menu that was asked for with a right click.
pub fn context(s: &Files, u: &Ui, k: &Kit, layer: &mut Vec<El>) {
    let Some(menu) = &s.menu else { return };
    let Some(at) = menu.at else { return };
    // Beside the pointer rather than below it, so that a long menu moves up to fit. The point
    // takes the place of the button a menu usually hangs from.
    layer.push(rune::el().key("context-trigger").absolute(at.x, at.y).size(0.0, 0.0).a11y_hidden());
    let m = Menu::new("context").placement(Placement::RightStart).gutter(0.0).open(true).min_width(232.0).on_close(|s: &mut Files| s.menu = None);
    let m = match &menu.kind {
        MenuKind::Items => items(s, m, u),
        MenuKind::Background => background(s, m),
        MenuKind::Place(p) => place(s, m, p),
        MenuKind::Volume(key) => volume(s, m, key),
        MenuKind::TrashPlace => m
            .item(item("Open", &ic::TRASH, |s| s.go(Location::Trash)))
            .item(item("Open in new tab", &ic::PLUS, |s| s.open_tab(Location::Trash, false)))
            .separator()
            .item(cmd(Act::EmptyTrash).danger(true).aria_disabled(!s.trash_full)),
        MenuKind::TabStrip(id) => tab(s, m, *id),
        MenuKind::App | MenuKind::Display | MenuKind::New | MenuKind::Crumbs => return,
    };
    m.build_overlay(k, layer);
}

fn tags(s: &Files) -> Vec<MenuEntry> {
    let chosen = s.pane().chosen_paths();
    TAGS.iter()
        .enumerate()
        .map(|(i, name)| {
            let on = !chosen.is_empty() && chosen.iter().all(|p| s.marks.tags_of(p) >> i & 1 == 1);
            let u = Ui::new(s.dark.get(), 1.0);
            let dot = rune::row().size(14.0, 14.0).center().child(rune::el().size(9.0, 9.0).radius(5.0).fill(u.tag(i)));
            MenuEntry::item(MenuItem::new(*name).lead(dot).checked(on).on_select(move |s: &mut Files| {
                s.menu = None;
                let v = s.pane().chosen_paths();
                s.toggle_tag(&v, i);
            }))
        })
        .collect()
}

fn items(s: &Files, m: Menu, _: &Ui) -> Menu {
    if s.in_trash() {
        return fill(s, m, &[&[Act::Restore, Act::QuickLook], &[Act::Copy, Act::CopyPath], &[Act::Delete], &[Act::Properties]]);
    }
    let p = s.pane();
    let found = p.searching() || !matches!(p.loc, Location::Dir(_));
    let mut m = fill(s, m, &[&[Act::Open, Act::OpenTab, Act::OpenWindow, Act::OpenWith, Act::QuickLook]]);
    if found && p.selected.len() == 1 {
        m = m.item(item("Show in its folder", &ic::FOLDER_OPEN, |s| {
            if let Some(p) = s.pane().chosen_paths().pop() {
                s.reveal(&p);
            }
        }));
    }
    let all = p.chosen_paths();
    let starred = !all.is_empty() && all.iter().all(|p| s.marks.stars.contains_key(p));
    let copies = [Act::CopyPath, Act::CopyName].map(|a| MenuEntry::item(cmd(a))).to_vec_entries();
    m = fill(s, m.separator(), &[&[Act::Cut, Act::Copy]]);
    m = m.item(more(s, "copy-as", "Copy as", &ic::LINK, copies));
    m = m.item(cmd(Act::MoveTo)).item(cmd(Act::CopyTo)).item(cmd(Act::Duplicate));
    m = m.separator();
    m = m.item(if p.selected.len() > 1 { named(Act::Rename, "Rename several…") } else { cmd(Act::Rename) });
    m = m.item(named(Act::Star, if starred { "Remove star" } else { "Star" }));
    m = m.item(more(s, "tags", "Tags", &ic::TAG, tags(s)));
    m = m.separator();
    for a in [Act::Extract, Act::ExtractTo, Act::Compress] {
        if s.can(a) {
            m = m.item(cmd(a));
        }
    }
    if s.can(Act::NewFolderWith) {
        m = m.item(cmd(Act::NewFolderWith));
    }
    if let [dir] = all.as_slice()
        && p.entry(dir).is_some_and(|e| e.is_dir)
    {
        let (term, mark) = (dir.clone(), dir.clone());
        m = m.item(item("Open in terminal", &ic::TERMINAL, move |s| s.start_terminal(term.clone())));
        if !s.bookmarks.iter().any(|b| b.path == *dir) {
            m = m.item(item("Bookmark", &ic::PLUS, move |s| {
                let d = mark.clone();
                s.work("bookmark", move || places::add_bookmark(&d), |s, r, _| s.places_changed(r));
            }));
        }
    }
    m.separator().item(cmd(Act::Trash)).item(cmd(Act::Delete).danger(true)).separator().item(cmd(Act::Properties))
}

/// `[T; N]` to a list of entries, which aren't `Clone`.
trait Entries {
    fn to_vec_entries(self) -> Vec<MenuEntry>;
}

impl<const N: usize> Entries for [MenuEntry; N] {
    fn to_vec_entries(self) -> Vec<MenuEntry> {
        self.into_iter().collect()
    }
}

fn background(s: &Files, m: Menu) -> Menu {
    if s.in_trash() {
        return fill(s, m, &[&[Act::EmptyTrash], &[Act::SelectAll, Act::Reload]]);
    }
    let look = s.look();
    let sort = SortBy::ALL
        .iter()
        .map(|by| {
            let by = *by;
            MenuEntry::item(MenuItem::new(by.label()).radio(look.sort == by).on_select(move |s: &mut Files| {
                s.menu = None;
                s.sort_by(by);
            }))
        })
        .collect();
    let dir = s.pane().loc.dir().is_some();
    let mut m = m;
    if dir {
        m = m.item(cmd(Act::NewFolder)).item(more(s, "new-file", "New file", &ic::FILE_PLUS, files(s))).separator();
    }
    m = fill(s, m, &[&[Act::Paste, Act::PasteLink], &[Act::SelectAll, Act::SelectPattern]]);
    m = m.separator().item(more(s, "sort", "Sort by", &ic::FILTER, sort));
    m = m.item(MenuItem::new("Show hidden files").icon(&ic::EYE).checked(s.prefs.hidden).shortcut(w::keyline(keys(Act::Hidden))).on_select_tx(|s: &mut Files, tx: &mut Tx| s.act(Act::Hidden, tx)));
    if dir {
        m = m.separator();
    }
    fill(s, m, &[&[Act::Terminal, Act::Usage, Act::Bookmark], &[Act::Properties]])
}

/// An empty file, and one for each of the user's templates.
fn files(s: &Files) -> Vec<MenuEntry> {
    let mut v = vec![MenuEntry::item(item("Empty file…", &ic::FILE, |s| s.ask_name(Naming::File(None))))];
    if !s.templates.is_empty() {
        v.push(MenuEntry::Separator);
    }
    for t in &s.templates {
        let path = t.clone();
        v.push(MenuEntry::item(item(&fs::display_name(t), &ic::TEXT, move |s| s.ask_name(Naming::File(Some(path.clone()))))));
    }
    v
}

pub fn new_items(s: &Files, m: Menu) -> Menu {
    let mut m = m;
    if s.can(Act::NewFolder) {
        m = m.item(cmd(Act::NewFolder)).item(more(s, "new-file", "New file", &ic::FILE_PLUS, files(s))).separator();
    }
    m.item(cmd(Act::NewTab)).item(cmd(Act::NewWindow)).separator().item(cmd(Act::Connect))
}

fn place(s: &Files, m: Menu, p: &Path) -> Menu {
    let at = || p.to_path_buf();
    let (open, tab, win, term, props) = (at(), at(), at(), at(), at());
    let mut m = m
        .item(item("Open", &ic::FOLDER_OPEN, move |s| s.go(Location::Dir(open.clone()))))
        .item(item("Open in new tab", &ic::PLUS, move |s| s.open_tab(Location::Dir(tab.clone()), false)))
        .item(item("Open in new window", &ic::PANEL, move |_| super::open_window(Location::Dir(win.clone()))))
        .item(item("Open in terminal", &ic::TERMINAL, move |s| s.start_terminal(term.clone())))
        .separator();
    if s.bookmarks.iter().any(|b| b.path == p) {
        let (name, gone) = (at(), at());
        m = m.item(item("Rename bookmark…", &ic::PENCIL, move |s| s.ask_name(Naming::Bookmark(name.clone())))).item(item("Remove bookmark", &ic::X, move |s| {
            let p = gone.clone();
            s.work("bookmark", move || places::remove_bookmark(&p), |s, r, _| s.places_changed(r));
        }));
    } else {
        let add = at();
        m = m.item(item("Bookmark", &ic::PLUS, move |s| {
            let p = add.clone();
            s.work("bookmark", move || places::add_bookmark(&p), |s, r, _| s.places_changed(r));
        }));
    }
    m.separator().item(item("Properties", &ic::INFO, move |s| about(s, props.clone())))
}

fn about(s: &mut Files, path: PathBuf) {
    if let Ok(e) = fs::entry::Entry::read(path) {
        s.open_properties(vec![e]);
    }
}

fn volume(s: &Files, m: Menu, key: &str) -> Menu {
    let Some(v) = s.volumes.iter().find(|v| v.key() == key) else { return m };
    let k = || key.to_owned();
    let (open, tab, off, out) = (k(), k(), k(), k());
    let mounted = v.mount.is_some();
    let mut m = m
        .item(item(if mounted { "Open" } else { "Mount and open" }, &ic::FOLDER_OPEN, move |s| s.open_volume(&open, false)))
        .item(item("Open in new tab", &ic::PLUS, move |s| s.open_volume(&tab, true)));
    if v.can_unmount() {
        m = m.separator();
        m = m.item(item(if v.kind == VolumeKind::Network { "Disconnect" } else { "Unmount" }, &ic::EJECT, move |s| s.release_volume(&off, false)));
        if v.kind == VolumeKind::Removable {
            m = m.item(item("Eject", &ic::EJECT, move |s| s.release_volume(&out, true)));
        }
    }
    if let Some(at) = &v.mount {
        let (term, usage, props) = (at.clone(), at.clone(), at.clone());
        m = m
            .separator()
            .item(item("Open in terminal", &ic::TERMINAL, move |s| s.start_terminal(term.clone())))
            .item(item("Show disk usage", &ic::DRIVE, move |s| s.open_usage(usage.clone())))
            .item(item("Properties", &ic::INFO, move |s| about(s, props.clone())));
    }
    m
}

fn tab(s: &Files, m: Menu, id: u32) -> Menu {
    let many = s.tabs.len() > 1;
    m.item(item("Duplicate tab", &ic::COPY, move |s| {
        if let Some(t) = s.tabs.iter().position(|t| t.id == id) {
            let loc = s.tabs[t].pane().loc.clone();
            s.show_tab(t);
            s.open_tab(loc, true);
        }
    }))
    .item(item("Move to new window", &ic::PANEL, move |s| {
        if let Some(t) = s.tabs.iter().find(|t| t.id == id) {
            super::open_window(t.pane().loc.clone());
            s.close_tab(id);
        }
    }))
    .separator()
    .item(item("Close tab", &ic::X, move |s| {
        s.close_tab(id);
    }))
    .item(
        item("Close other tabs", &ic::X, move |s| {
            let others: Vec<u32> = s.tabs.iter().map(|t| t.id).filter(|t| *t != id).collect();
            for t in others {
                s.close_tab(t);
            }
        })
        .aria_disabled(!many),
    )
}

/// The program's own menu, under its name.
pub fn app(s: &Files, k: &Kit, layer: &mut Vec<El>, trigger: El) -> El {
    let open = matches!(&s.menu, Some(m) if m.kind == MenuKind::App);
    let m = Menu::new("app").trigger(trigger).open(open).min_width(240.0).on_toggle(move |s: &mut Files| {
        if open { s.menu = None } else { s.open_menu(MenuKind::App, None) }
    });
    let m = m.on_close(|s: &mut Files| s.menu = None).item(cmd(Act::NewWindow)).item(cmd(Act::NewTab)).separator();
    fill(s, m, &[&[Act::Undo, Act::Redo], &[Act::Palette, Act::Location, Act::Connect], &[Act::Preferences, Act::Shortcuts, Act::About], &[Act::Close]]).build(k, layer)
}

/// The folders that didn't fit in the path.
pub fn crumbs(s: &Files, hidden: &[(PathBuf, String)], u: &Ui, k: &Kit, layer: &mut Vec<El>) -> El {
    let open = matches!(&s.menu, Some(m) if m.kind == MenuKind::Crumbs);
    let b = w::icon_button("crumb-more", &ic::MORE, "Folders above", "", open, true, u);
    let mut m = Menu::new("crumbs-menu").trigger(b).open(open).min_width(180.0).on_close(|s: &mut Files| s.menu = None).on_toggle(move |s: &mut Files| {
        if open { s.menu = None } else { s.open_menu(MenuKind::Crumbs, None) }
    });
    for (path, label) in hidden.iter().rev() {
        let go = path.clone();
        m = m.item(item(label, super::header::place_icon(&Location::Dir(path.clone())), move |s| s.go(Location::Dir(go.clone()))));
    }
    m.build(k, layer)
}
