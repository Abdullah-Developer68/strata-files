//! One view of a folder, and its list layout.

use std::borrow::Cow;
use std::path::PathBuf;

use rune::{DragItem, DragPayload, El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};

use super::look::Ui;
use super::sidebar::{droppable, takes};
use super::tokens::{radius, size, ty};
use super::{grid, icons as ic, widgets as w};
use crate::app::act::Act;
use crate::app::jobs::Drop;
use crate::app::pane::{Location, Pane, Row};
use crate::app::{Files, LIST_ROWS, MenuKind};
use crate::fs;
use crate::fs::entry::{Entry, SortBy, human_date, human_size, thousands};
use crate::fs::meta::TAGS;

/// The room beside the rows, and around the tiles.
pub const SIDE: f32 = 8.0;
const COL_KIND: f32 = 104.0;
const COL_SIZE: f32 = 84.0;
const COL_DATE: f32 = 124.0;
const COL_MODE: f32 = 96.0;
const COL_WHERE: f32 = 180.0;

/// Which columns a list has room for.
#[derive(Clone, Copy, Hash)]
struct Cols {
    place: bool,
    kind: bool,
    size: bool,
    modified: bool,
    created: bool,
    mode: bool,
    /// The date shown under “Modified” is when it was trashed, starred or used.
    stamp: Option<&'static str>,
}

fn cols(s: &Files, p: &Pane, width: f32) -> Cols {
    let place = p.searching() || !matches!(p.loc, Location::Dir(_));
    let mut left = width - 260.0;
    let mut take = |want: bool, w: f32| {
        let fits = want && left >= w;
        if fits {
            left -= w;
        }
        fits
    };
    let stamp = match p.loc {
        Location::Trash => Some("Deleted"),
        Location::Recent => Some("Used"),
        _ => None,
    };
    Cols {
        modified: take(s.prefs.col_modified || stamp.is_some(), COL_DATE),
        size: take(s.prefs.col_size, COL_SIZE),
        place: take(place, COL_WHERE),
        kind: take(s.prefs.col_kind, COL_KIND),
        created: take(s.prefs.col_created, COL_DATE),
        mode: take(s.prefs.col_mode, COL_MODE),
        stamp,
    }
}

/// A view, with a line of its own over it when there are two.
pub fn pane(s: &Files, p: &Pane, front: bool, split: bool, width: f32, u: &Ui) -> El {
    let id = p.id;
    let mut c = col().key(format!("pane-{id}")).grow(1.0).min_w(0.0).h_full();
    if split {
        let ink = if front { u.c.text_primary } else { u.c.text_tertiary };
        let mut head = row()
            .key("pane-head")
            .w_full()
            .h(32.0)
            .px(16.0)
            .gap(8.0)
            .center_y()
            .border_sides([1.0, 0.0, 1.0, 0.0], u.c.border_panel)
            .child(u.icon(super::header::place_icon(&p.loc), size::ICON, ink))
            .child(text(p.loc.title()).font(ty::small()).color(ink).truncate().min_w(0.0).shrink())
            .child(el().grow(1.0))
            .on_press(move |s: &mut Files| s.focus_pane(id));
        if front {
            head = head.child(el().size(6.0, 6.0).radius(3.0).fill(u.c.accent_base));
        }
        c = c.child(head);
    }
    let body = if p.loc == Location::Network {
        network(s, u)
    } else if let Some(e) = &p.error {
        center(p, w::empty(&ic::WARNING, "This folder can't be shown", e, u))
    } else if p.waited_for() {
        skeleton(u)
    } else if p.shown.is_empty() && p.rows.is_empty() && !(p.loading && p.stale) {
        center(p, nothing(p, u))
    } else if p.look.grid {
        grid::tiles(s, p, front, width, u)
    } else {
        lines(s, p, front, width, u)
    };
    let mut body = col().key("body").w_full().grow(1.0).min_h(0.0).child(body);
    if p.selected.len() > 1 && front && s.dialog.is_none() {
        body = body.child(actions(s, p, u));
    }
    c.child(body)
}

fn nothing(p: &Pane, u: &Ui) -> El {
    if p.searching() {
        return if p.search.as_ref().is_some_and(|q| q.running) {
            w::empty(&ic::SEARCH, "Looking…", "Results appear as they're found.", u)
        } else {
            w::empty(&ic::SEARCH, "No results", "Try fewer words, or look inside files too.", u)
        };
    }
    match &p.loc {
        _ if p.show != crate::app::pane::Show::All && !p.all.is_empty() => {
            w::empty(&ic::FILTER, &format!("No {} here", p.show.label().to_lowercase()), "Pick “All” above to see everything in this folder.", u)
        }
        Location::Recent => w::empty(&ic::CLOCK, "Nothing recent", "Files you open show up here.", u),
        Location::Starred => w::empty(&ic::STAR, "Nothing starred", "Star files and folders to keep them close.", u),
        Location::Trash => w::empty(&ic::TRASH, "The trash is empty", "Things you delete wait here until you empty it.", u),
        Location::Tag(i) => w::empty(&ic::TAG, &format!("Nothing tagged {}", TAGS[*i]), "Drop files on a tag in the sidebar to add it.", u),
        _ if p.hidden_out > 0 => w::empty(&ic::EYE_OFF, "Only hidden files here", "Press Ctrl+H to show them.", u),
        _ => w::empty(&ic::FOLDER_OPEN, "This folder is empty", "Drop files here, or press Ctrl+Shift+N for a new folder.", u),
    }
}

/// Something in the middle of a view that still takes clicks and drops like the rest of it.
fn center(p: &Pane, e: El) -> El {
    surface(col().key(format!("view-{}", p.id)).w_full().h_full().center().pb(40.0).child(e), p)
}

/// What scrolls the items of a view.
pub fn scroller(s: &Files, p: &Pane, content: El) -> El {
    let id = p.id;
    let e = col()
        .key(format!("view-{id}"))
        .w_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_margin(8.0)
        .on_drop_move_within(move |s: &mut Files, at, _: &mut Tx| s.drag_along(id, at.y, at.h))
        .on_drop_hover_within(move |s: &mut Files, on, _: &mut Tx| {
            if !on {
                s.drag_along(id, 0.0, 0.0);
            }
        })
        .child(grid::banded(s, content, id));
    if s.over.is_none() {
        return e;
    }
    let top = p.top.clone();
    e.on_scroll_offset(move |at| top.set(at.offset[1]))
}

/// Clicks, right clicks and drops on the empty part of a view.
pub fn surface(e: El, p: &Pane) -> El {
    let id = p.id;
    let lands = match &p.loc {
        _ if p.error.is_some() => None,
        Location::Dir(d) => Some(Drop::Dir(d.clone())),
        Location::Trash => Some(Drop::Trash),
        Location::Starred => Some(Drop::Star),
        Location::Tag(i) => Some(Drop::Tag(*i)),
        Location::Recent | Location::Network => None,
    };
    let e = e
        .on_background_press(move |s: &mut Files, tx: &mut Tx| {
            s.focus_pane(id);
            let m = tx.mods();
            if !(m.cmd || m.shift) {
                s.pane_mut().clear_selection();
            }
            tx.blur();
        })
        .on_secondary_press(move |s: &mut Files, at, _: &mut Tx| {
            s.focus_pane(id);
            s.pane_mut().clear_selection();
            s.open_menu(MenuKind::Background, Some(at));
        });
    match lands {
        Some(to) => takes(e, format!("view-drop-{id}"), to, None),
        None => e,
    }
}

fn skeleton(u: &Ui) -> El {
    let mut c = col().w_full().px(SIDE).pt(8.0).gap(2.0);
    for i in 0..9 {
        c = c.child(
            row()
                .w_full()
                .h(36.0)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .opacity(1.0 - i as f32 * 0.1)
                .child(el().size(16.0, 16.0).radius(4.0).fill(u.c.bg_raised))
                .child(el().w(120.0 + (i * 53 % 140) as f32).h(8.0).radius(4.0).fill(u.c.bg_raised)),
        );
    }
    c
}

/// The list: column titles, then groups and rows.
fn lines(s: &Files, p: &Pane, front: bool, width: f32, u: &Ui) -> El {
    let id = p.id;
    let cols = cols(s, p, width - SIDE * 2.0);
    let h = LIST_ROWS[s.prefs.list_zoom.min(LIST_ROWS.len() - 1)];
    let u = *u;
    let rows = col()
        .key("rows")
        .w_full()
        .px(SIDE)
        .growth(GrowthSpec::default())
        .virtual_rows(
            p.rows.len(),
            h,
            move |s: &Files, i| match s.find(id).and_then(|p| Some((p, p.rows.get(i)?))) {
                Some((p, Row::Item(n))) => p.all.get(*n as usize).map_or(Cow::Borrowed("gone"), |e| Cow::Owned(e.key())),
                Some((p, Row::Head(n))) => Cow::Owned(format!("group:{}", p.sections.get(*n as usize).map_or("", |x| &x.label))),
                None => Cow::Borrowed("gone"),
            },
            move |s: &Files, i| {
                let Some(p) = s.find(id) else { return el() };
                match p.rows.get(i) {
                    Some(Row::Item(n)) => p.all.get(*n as usize).map_or_else(el, |e| line(s, p, e, front, h, cols, &u)),
                    Some(Row::Head(n)) => p.sections.get(*n as usize).map_or_else(el, |x| group(id, &x.label, x.count, x.folded, &u)),
                    None => el(),
                }
            },
        )
        .virtual_row_heights(move |s: &Files, i| match s.find(id).and_then(|p| p.rows.get(i)) {
            Some(Row::Head(_)) => GROUP + 4.0,
            _ => h,
        })
        // Without this every rebuild would ask for the height of every row.
        .virtual_row_heights_version((p.version, h.to_bits()))
        .virtual_rows_version(p.version)
        .instant_changes();
    let content = col().key("content").w_full().min_h_frac(1.0).pt(TOP).pb(if p.selected.len() > 1 { 64.0 } else { 24.0 }).child(rows);
    col()
        .w_full()
        .h_full()
        .child(titles(p, cols, h, &u))
        .child(surface(scroller(s, p, content).grow(1.0).min_h(0.0), p))
}

pub const GROUP: f32 = 34.0;
/// The room above the first row.
pub const TOP: f32 = 4.0;

/// Column titles that sort when pressed.
fn titles(p: &Pane, c: Cols, h: f32, u: &Ui) -> El {
    let look = p.look;
    let cell = |label: &'static str, by: Option<SortBy>, right: bool| {
        let on = by == Some(look.sort);
        let mut b = row()
            .key(format!("title-{label}"))
            .h(24.0)
            .gap(4.0)
            .center_y()
            .hover_group()
            .child(text(label).font(ty::meta()).color(if on { u.c.text_secondary } else { u.c.text_tertiary }).group_color(u.c.text_primary));
        if right {
            b = b.justify_end();
        }
        if on {
            b = b.child(u.icon(if look.descending { &ic::ARROW_DOWN } else { &ic::ARROW_UP }, 10.0, u.c.text_tertiary));
        }
        match by {
            Some(by) => b.role("button").focusable(true).keyboard_focus_only().on_press(move |s: &mut Files| s.sort_by(by)),
            None => b,
        }
    };
    let id = p.id;
    let mut r = row()
        .key("titles")
        .w_full()
        .h(28.0)
        .px(SIDE + 12.0)
        .gap(12.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], u.c.border_panel)
        .child(cell("Name", Some(SortBy::Name), false).grow(1.0).min_w(0.0).pl(face(h) + 10.0));
    if c.place {
        r = r.child(cell("Location", None, false).w(COL_WHERE - 12.0));
    }
    if c.kind {
        r = r.child(cell("Type", Some(SortBy::Kind), false).w(COL_KIND - 12.0));
    }
    if c.size {
        r = r.child(cell("Size", Some(SortBy::Size), true).w(COL_SIZE - 12.0));
    }
    if c.modified {
        r = r.child(match c.stamp {
            Some(label) => cell(label, Some(SortBy::Stamp), true).w(COL_DATE - 12.0),
            None => cell("Modified", Some(SortBy::Modified), true).w(COL_DATE - 12.0),
        });
    }
    if c.created {
        r = r.child(cell("Created", Some(SortBy::Created), true).w(COL_DATE - 12.0));
    }
    if c.mode {
        r = r.child(cell("Permissions", None, true).w(COL_MODE - 12.0));
    }
    r.on_press(move |s: &mut Files| s.focus_pane(id))
}

/// A group's heading, which folds it.
pub fn group(id: u32, label: &str, count: usize, folded: bool, u: &Ui) -> El {
    let name = label.to_owned();
    el().w_full().h(GROUP + 4.0).child(
        row()
            .w_full()
            .h(GROUP)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .radius(radius::CONTROL)
            .fill(u.c.bg_raised)
            .role("button")
            .expanded(!folded)
            .focusable(true).keyboard_focus_only()
            .child(u.icon(if folded { &ic::CHEVRON_RIGHT } else { &ic::CHEVRON_DOWN }, 10.0, u.c.text_tertiary))
            .child(text(label.to_owned()).font(ty::ui()).color(u.c.text_primary))
            .child(text(thousands(count)).font(ty::small()).color(u.c.text_tertiary))
            .on_press(move |s: &mut Files| {
                s.focus_pane(id);
                let p = s.pane_mut();
                if !p.folded.remove(&name) {
                    p.folded.insert(name.clone());
                }
                s.arrange_active();
            }),
    )
}

/// How an item stands: chosen, under the cursor, a place to drop, waiting to move.
#[derive(Clone, Copy, Hash)]
pub struct Stand {
    pub chosen: bool,
    pub cursor: bool,
    pub over: bool,
    pub cut: bool,
}

pub fn stand(s: &Files, p: &Pane, e: &Entry, front: bool) -> Stand {
    let over = s.over.as_ref().is_some_and(|k| *k == e.key());
    Stand {
        chosen: p.selected.contains(&e.path),
        cursor: front && p.cursor.as_deref() == Some(e.path.as_path()),
        over,
        cut: s.is_cut(&e.path),
    }
}

/// Builds an item with `f`, or uses the one built before when nothing it shows or does has
/// changed since: `more` is what else `f` reads.
pub fn kept(s: &Files, p: &Pane, e: &Entry, st: Stand, more: impl std::hash::Hash, u: &Ui, f: impl FnOnce() -> El) -> El {
    let marks = (s.marks.tags_of(&e.path), s.marks.stars.contains_key(&e.path));
    let trash = matches!(p.loc, Location::Trash);
    rune::memo(format!("{}:{}", p.id, e.path.display()), (e, st, marks, trash, s.prefs.single_click, u.dark, more), f)
}

/// Everything an item does under the pointer.
pub fn acts(r: El, s: &Files, id: u32, e: &Entry, trash: bool) -> El {
    let key = e.key();
    let path = || e.path.clone();
    let (press, twice, middle, menu, drag, out, held, preview) = (path(), path(), path(), path(), path(), path(), path(), path());
    let is_dir = e.is_dir;
    let single = s.prefs.single_click;
    let r = r
        .role("row")
        .label(e.name.clone())
        .focusable(false)
        .on_press(move |s: &mut Files, tx: &mut Tx| {
            s.focus_pane(id);
            let m = tx.mods();
            let ctrl = m.cmd || m.ctrl;
            s.pane_mut().select(&press, ctrl, m.shift);
            if !tx.text_focused() || !s.pane().searching() {
                tx.blur();
            }
            s.renaming = None;
            if single && !ctrl && !m.shift {
                s.act(Act::Open, tx);
            }
        })
        .on_double_press(move |s: &mut Files, tx: &mut Tx| {
            if !single && s.pane().selected.contains(&twice) {
                s.pane_mut().select_only(&twice);
                s.act(Act::Open, tx);
            }
        })
        .on_middle_press(move |s: &mut Files| {
            if is_dir && !trash {
                s.open_tab(Location::Dir(middle.clone()), false);
            }
        })
        .on_secondary_press(move |s: &mut Files, at, _: &mut Tx| {
            s.focus_pane(id);
            if !s.pane().selected.contains(&menu) {
                s.pane_mut().select_only(&menu);
            }
            s.open_menu(MenuKind::Items, Some(at));
        })
        .on_drag_payload(move |s: &Files| (!s.system_drag).then(|| DragPayload::new(s.dragged(&drag))))
        .drag_out(move |s: &Files| {
            let mut item = DragItem::new();
            for f in s.dragged(&out).0 {
                item = item.file(f);
            }
            Some(if s.system_drag { item.allow_move().within_app() } else { item.allow_move() })
        })
        .on_drag_start(move |s: &mut Files, _: &mut Tx| {
            if s.system_drag {
                s.carry(&held);
            }
        })
        .on_drag_end(|s: &mut Files, _, _: &mut Tx| s.carrying = None)
        .drag_preview(move |s: &Files| carried(s, &s.dragged(&preview).0, s.pane().entry(&preview)));
    if is_dir && !trash { droppable(r, key, Drop::Dir(e.path.clone())) } else { r }
}

/// The files in the system's hands, beside the pointer. GNOME shows nothing of the picture Rune
/// gives it, so the window draws its own.
pub fn in_hand(s: &Files) -> Option<El> {
    let c = s.carrying.as_ref()?;
    let (x, y) = c.at?;
    Some(carried(s, &c.files, c.first.as_ref()).key("in-hand").absolute(x + 14.0, y + 10.0).transition(rune::Transition::none()).inert())
}

/// What follows the pointer while files are dragged.
fn carried(s: &Files, files: &[PathBuf], first: Option<&Entry>) -> El {
    let u = Ui::new(s.dark.get(), 1.0);
    let n = files.len();
    let name = first.map(|e| e.name.clone()).unwrap_or_default();
    let (g, c) = first.map_or((&ic::FILE, u.c.text_tertiary), |e| u.entry_glyph(e));
    let mut r = row()
        .h(32.0)
        .max_w(260.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(radius::CONTROL)
        .fill(u.c.bg_popover)
        .border(1.0, u.c.border_popover)
        .shadow(8.0, 24.0, u.shadow(0.4))
        .child(u.icon(g, 16.0, c))
        .child(text(name).font(ty::ui()).color(u.c.text_primary).truncate().min_w(0.0).shrink());
    if n > 1 {
        r = r.child(row().h(18.0).min_w(18.0).px(5.0).center().radius(9.0).fill(u.c.accent_base).child(text(n.to_string()).font(ty::micro()).color(u.c.accent_on)));
    }
    r
}

/// The name as a text field.
pub fn rename_field(s: &Files, u: &Ui) -> Option<El> {
    let r = s.renaming.as_ref()?;
    Some(
        w::field("rename", &r.edit, "Name", r.error.is_some(), u, |s| match &mut s.renaming {
            Some(r) => &mut r.edit,
            None => &mut s.spare,
        })
        .h(26.0)
        .px(6.0)
        .radius(radius::TAB)
        .help(r.error.clone().unwrap_or_default())
        .on_input_change(|s: &mut Files, _: &mut Tx| s.check_rename())
        .on_input_key(|s: &mut Files, ev: &rune::KeyEvent, tx: &mut Tx| {
            if ev.key == rune::Key::Escape {
                s.renaming = None;
                tx.blur();
                return true;
            }
            false
        })
        .on_submit(|s: &mut Files, tx: &mut Tx| s.submit_rename(tx)),
    )
}

/// Dots for tags and a star, after a name.
pub fn marks(s: &Files, e: &Entry, u: &Ui) -> Option<El> {
    let tags = s.marks.tags_of(&e.path);
    let star = s.marks.stars.contains_key(&e.path);
    if tags == 0 && !star && !e.is_link {
        return None;
    }
    let mut r = row().gap(3.0).center_y();
    if e.is_link {
        r = r.child(u.icon(&ic::LINK, 11.0, u.c.text_quaternary));
    }
    for i in (0..TAGS.len()).filter(|i| tags >> i & 1 == 1) {
        r = r.child(el().size(7.0, 7.0).radius(4.0).fill(u.tag(i)));
    }
    if star {
        r = r.child(u.icon(&ic::STAR, 11.0, u.c.status_yellow));
    }
    Some(r)
}

/// The size of the picture in a row `h` high.
fn face(h: f32) -> f32 {
    (h - 14.0).clamp(16.0, 40.0)
}

fn line(s: &Files, p: &Pane, e: &Entry, front: bool, h: f32, c: Cols, u: &Ui) -> El {
    let st = stand(s, p, e, front);
    let face = w::shown(s, e, face(h), u);
    if front && s.renaming.as_ref().is_some_and(|r| r.path == e.path) {
        return built(s, p, e, st, face, front, h, c, u);
    }
    let more = (h.to_bits(), c, face.as_ref().map(rune::Image::id), u.day);
    kept(s, p, e, st, more, u, || built(s, p, e, st, face, front, h, c, u))
}

#[allow(clippy::too_many_arguments)]
fn built(s: &Files, p: &Pane, e: &Entry, st: Stand, picture: Option<rune::Image>, front: bool, h: f32, c: Cols, u: &Ui) -> El {
    let trash = matches!(p.loc, Location::Trash);
    let meta = |t: String, w: f32, right: bool| {
        let x = text(t).font(ty::meta()).color(u.c.text_tertiary).truncate().w(w - 12.0);
        if right { x.align(rune::Align::End) } else { x }
    };
    let side = face(h);
    let mut r = row().w_full().h(h).px(12.0).gap(12.0).center_y().radius(radius::CONTROL);
    r = if st.over {
        r.fill(u.c.accent_base.alpha(0.2)).border(1.0, u.c.accent_base)
    } else if st.chosen {
        r.fill(u.c.bg_row_selected)
    } else {
        r.hover_fill(u.c.bg_row_hover)
    };
    if st.cursor && !st.chosen {
        r = r.border(1.0, u.c.border_control);
    }
    if st.cut {
        r = r.opacity(0.5);
    }
    let mut name = row().grow(1.0).min_w(0.0).gap(10.0).center_y().child(w::thumb(e, picture, side, 16.0, u));
    let editing = s.renaming.as_ref().is_some_and(|r| r.path == e.path) && front;
    if editing && let Some(f) = rename_field(s, u) {
        name = name.child(f.grow(1.0).min_w(0.0));
    } else {
        name = name.child(text(e.name.clone()).font(ty::ui()).color(if e.hidden { u.c.text_tertiary } else { u.c.text_secondary }).truncate_middle().min_w(0.0).shrink());
        if let Some(m) = marks(s, e, u) {
            name = name.child(m);
        }
    }
    r = r.child(name);
    if c.place {
        let dir = e.origin.as_deref().unwrap_or(&e.path).parent().map(fs::tilde).unwrap_or_default();
        r = r.child(text(dir).font(ty::meta()).color(u.c.text_tertiary).truncate_middle().w(COL_WHERE - 12.0));
    }
    if c.kind {
        r = r.child(meta(fs::mime::short_kind(&e.name, e.cat), COL_KIND, false));
    }
    if c.size {
        let v = match (e.is_dir, e.items) {
            (true, Some(n)) => crate::fs::entry::plural(n as usize, "item"),
            (true, None) => "–".into(),
            _ => human_size(e.size),
        };
        r = r.child(meta(v, COL_SIZE, true));
    }
    if c.modified {
        r = r.child(meta(human_date(if c.stamp.is_some() { e.stamp } else { e.modified }, s.now), COL_DATE, true));
    }
    if c.created {
        r = r.child(meta(human_date(e.created, s.now), COL_DATE, true));
    }
    if c.mode {
        r = r.child(meta(fs::props::mode_text(e.mode), COL_MODE, true));
    }
    if editing { r } else { acts(r.checked(st.chosen), s, p.id, e, trash) }
}

/// The bar over the files while several are chosen.
fn actions(s: &Files, p: &Pane, u: &Ui) -> El {
    let mut b = row()
        .key("actions")
        .h(44.0)
        .pl(14.0)
        .pr(8.0)
        .gap(4.0)
        .center_y()
        .radius(radius::FULL)
        .fill(u.c.bg_popover)
        .border(1.0, u.c.border_popover)
        .shadow(8.0, 28.0, u.shadow(0.45))
        .transition(rune::Transition::offset(0.0, 10.0).combined(rune::Transition::opacity()))
        .child(text(format!("{} selected", thousands(p.selected.len()))).font(ty::ui()).color(u.c.text_primary).pr(8.0));
    let list: &[Act] = if s.in_trash() { &[Act::Restore, Act::Copy, Act::Delete] } else { &[Act::Copy, Act::Cut, Act::MoveTo, Act::Rename, Act::Compress, Act::Star, Act::Trash] };
    for a in list.iter().filter(|a| s.can(**a)) {
        b = b.child(super::header::tool(&format!("bar-{a:?}"), *a, false, s, u));
    }
    b = b
        .child(el().w(1.0).h(18.0).mx(4.0).fill(u.c.border_popover))
        .child(w::icon_button("bar-none", &ic::X, "Clear selection", "Esc", false, true, u).on_press(|s: &mut Files| s.pane_mut().clear_selection()));
    row().pin(Some(0.0), None, Some(0.0), Some(16.0)).justify_center().child(b)
}

/// The Network place: servers that are connected, and a way to connect to another.
fn network(s: &Files, u: &Ui) -> El {
    let mut list = col().w_full().max_w(560.0).gap(6.0);
    let shares: Vec<_> = s.volumes.iter().filter(|v| v.kind == fs::places::VolumeKind::Network).collect();
    for v in &shares {
        let key = v.key();
        let open = key.clone();
        list = list.child(
            row()
                .key(format!("share-{key}"))
                .w_full()
                .h(48.0)
                .px(14.0)
                .gap(12.0)
                .center_y()
                .radius(radius::CARD)
                .fill(u.c.bg_raised)
                .hover_fill(u.c.bg_control_active)
                .role("button")
                .child(u.icon(&ic::NETWORK, 16.0, u.c.status_blue))
                .child(text(v.name.clone()).font(ty::ui()).color(u.c.text_secondary).truncate().grow(1.0).min_w(0.0))
                .child(w::small_button("leave", &ic::EJECT, "Disconnect", u).on_press(move |s: &mut Files| s.release_volume(&key, false)))
                .on_press(move |s: &mut Files| s.open_volume(&open, false)),
        );
    }
    let intro = if shares.is_empty() {
        w::empty(&ic::NETWORK, "No servers connected", "Open files on another computer over SMB, SFTP, FTP or WebDAV.", u)
    } else {
        text("Connected servers").font(ty::heading()).color(u.c.text_primary)
    };
    col()
        .key("network")
        .w_full()
        .h_full()
        .center()
        .gap(20.0)
        .px(24.0)
        .pb(40.0)
        .child(intro)
        .child(list)
        .child(w::primary("connect", "Connect to server…", false, true, u).on_press(super::header::run(Act::Connect)))
}
