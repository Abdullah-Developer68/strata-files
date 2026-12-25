//! Above and below the files: tabs, the path, view options and counts.

use std::path::{Path, PathBuf};

use rune::{El, Key, KeyEvent, Side, Tx, col, el, row, text};
use rune_kit::Kit;

use super::look::Ui;
use super::sidebar::{droppable, takes};
use super::tokens::{radius, size, ty};
use super::{Room, icons as ic, menus, widgets as w};
use crate::app::act::{Act, keys};
use crate::app::jobs::Drop;
use crate::app::pane::{Location, Pane, Show};
use crate::app::{Files, MenuKind, Rest, keys as input};
use crate::fs;
use crate::fs::entry::{GroupBy, SortBy, human_size, plural};

/// Runs a command from a button.
pub fn run(act: Act) -> impl Fn(&mut Files, &mut Tx) + 'static {
    move |s, tx| s.act(act, tx)
}

pub fn tool(key: &str, act: Act, on: bool, s: &Files, u: &Ui) -> El {
    let spec = crate::app::act::spec(act);
    w::icon_button(key, spec.icon, spec.label, &w::keyline(keys(act)), on, s.can(act), u).on_press(run(act))
}

/// The open tabs, along the top of the window. Dragging one along the strip moves it.
pub fn tabs(s: &Files, inset: f32, u: &Ui) -> El {
    let mut strip = row().key("tabs").grow(1.0).min_w(0.0).h_full().gap(4.0).center_y();
    for (i, t) in s.tabs.iter().enumerate() {
        let on = i == s.tab;
        let id = t.id;
        let p = t.pane();
        let k = format!("tab-{id}");
        let c = if on { u.c.text_primary } else { u.c.text_tertiary };
        let mut b = row()
            .key(k.clone())
            .h(size::BUTTON)
            .min_w(0.0)
            .max_w(200.0)
            .grow(1.0)
            .shrink()
            .pl(10.0)
            .pr(4.0)
            .gap(6.0)
            .center_y()
            .radius(radius::FULL)
            .role("tab")
            .checked(on)
            .hover_group()
            .no_window_drag()
            .focusable(true).keyboard_focus_only()
            .focus_ring(2.0, -1.0, u.c.accent_base)
            .child(u.icon(place_icon(&p.loc), size::ICON, c))
            .child(text(p.loc.title()).font(ty::small()).color(c).truncate().grow(1.0).min_w(0.0))
            .child(
                w::small_button("close", &ic::X, "Close tab", u)
                    .radius(radius::FULL)
                    .group_opacity(if on { 1.0 } else { 0.0 }, 1.0)
                    .on_press(move |s: &mut Files| {
                        s.close_tab(id);
                    }),
            )
            .on_press(move |s: &mut Files| {
                if let Some(i) = s.tabs.iter().position(|t| t.id == id) {
                    s.show_tab(i);
                }
            })
            .on_middle_press(move |s: &mut Files| {
                s.close_tab(id);
            })
            .on_secondary_press(move |s: &mut Files, at, _: &mut Tx| s.open_menu(MenuKind::TabStrip(id), Some(at)))
            .on_drag(move |_: &mut Files, d: &mut rune::Drag, tx: &mut Tx| {
                if d.phase == rune::Phase::Move && (d.dx.abs() > 4.0 || d.dy.abs() > 4.0) {
                    // Along the strip, however far above or below it the pointer strays.
                    let (x, y) = (d.window[0], d.window[1] - d.y + d.h / 2.0);
                    tx.elements_at_in("tabs", x, y, move |s: &mut Files, under, _| {
                        let to = under.iter().find_map(|p| p.key.as_deref()?.strip_prefix("tab-")?.parse().ok());
                        if let Some(to) = to.filter(|&to| to != id) {
                            s.move_tab(id, to);
                        }
                    });
                }
            });
        b = if s.over.as_deref() == Some(k.as_str()) {
            b.fill(u.c.accent_base.alpha(0.25)).border(1.0, u.c.accent_base)
        } else if on {
            b.fill(u.c.bg_control_active)
        } else {
            b.fill(u.c.bg_control).hover_fill(u.c.bg_control_active)
        };
        strip = strip.child(match p.loc.dir() {
            Some(d) => takes(b, k, Drop::Dir(d.to_path_buf()), Some(Rest::Tab(id))),
            None => b,
        });
    }
    row()
        .w_full()
        .h(40.0)
        .gap(6.0)
        .pr(inset)
        .center_y()
        .window_drag()
        .child(strip)
        .child(w::icon_button("new-tab", &ic::PLUS, "New tab", &w::keyline(keys(Act::NewTab)), false, true, u).on_press(run(Act::NewTab)))
}

pub fn place_icon(l: &Location) -> &'static rune::Icon {
    match l {
        Location::Dir(d) if *d == fs::home() => &ic::HOME,
        Location::Dir(d) if d == Path::new("/") => &ic::DRIVE,
        Location::Dir(_) => &ic::FOLDER,
        Location::Recent => &ic::CLOCK,
        Location::Starred => &ic::STAR,
        Location::Trash => &ic::TRASH,
        Location::Network => &ic::NETWORK,
        Location::Tag(_) => &ic::TAG,
    }
}

/// The first line of the panel.
pub fn bar(s: &Files, room: Room, inset: f32, u: &Ui, k: &Kit, layer: &mut Vec<El>) -> El {
    let mut r = row().key("header").w_full().h(w::HEADER).pl(8.0).pr(8.0 + inset).gap(4.0).center_y().window_drag();
    if room.sidebar == 0.0 {
        r = r.child(tool("sidebar", Act::Sidebar, false, s, u));
    }
    r = r.child(tool("back", Act::Back, false, s, u)).child(tool("forward", Act::Forward, false, s, u));
    let middle = if s.pane().search.is_some() {
        search(s, u)
    } else if s.location.is_some() {
        address(s, u, layer)
    } else {
        crumbs(s, room, u, k, layer)
    };
    r = r.child(middle.grow(1.0).min_w(0.0));
    r = r.child(tool("search", Act::Search, s.pane().search.is_some(), s, u));
    if room.panel > 560.0 {
        r = r.child(tool("split", Act::Split, s.tab().panes.len() > 1, s, u)).child(tool("details", Act::Details, s.prefs.details, s, u));
    }
    r.child(w::icon_button("commands", &ic::COMMAND, "Command menu", &w::keyline(keys(Act::Palette)), false, true, u).on_press(run(Act::Palette)))
}

/// The folders above this one, each a way back to it.
fn crumbs(s: &Files, room: Room, u: &Ui, k: &Kit, layer: &mut Vec<El>) -> El {
    let p = s.pane();
    let mut r = row().key("crumbs").h_full().gap(0.0).center_y().no_window_drag();
    let Some(dir) = p.loc.dir() else {
        return r.pl(6.0).gap(8.0).child(u.icon(place_icon(&p.loc), size::ICON, u.c.text_tertiary)).child(text(p.loc.title()).font(ty::ui()).color(u.c.text_primary)).child(space());
    };
    let trail = trail(s, dir);
    // As many of the nearest as fit, by a rough count of letters.
    let room = room.panel - 330.0;
    let mut width = 0.0;
    let mut first = trail.len() - 1;
    for (i, (_, label)) in trail.iter().enumerate().rev() {
        width += label.chars().count().min(24) as f32 * 7.4 + 26.0;
        if width > room && i + 1 < trail.len() {
            break;
        }
        first = i;
    }
    if first > 0 {
        r = r.child(menus::crumbs(s, &trail[..first], u, k, layer)).child(chevron(u));
    }
    let last = trail.len() - 1;
    for (i, (path, label)) in trail.into_iter().enumerate().skip(first) {
        let here = i == last;
        let key = format!("crumb-{}", path.display());
        let mut b = row()
            .key(key.clone())
            .h(size::BUTTON)
            .px(6.0)
            .gap(6.0)
            .center_y()
            .min_w(0.0)
            .shrink()
            .radius(radius::TAB)
            .hover_fill(u.c.bg_control)
            .role("link")
            .focusable(true).keyboard_focus_only()
            .focus_ring(2.0, -1.0, u.c.accent_base);
        if i == 0 {
            b = b.child(u.icon(place_icon(&Location::Dir(path.clone())), size::ICON, if here { u.c.text_primary } else { u.c.text_tertiary }));
        }
        b = b.child(text(label).font(ty::ui()).color(if here { u.c.text_primary } else { u.c.text_tertiary }).truncate().min_w(0.0).shrink());
        if s.over.as_deref() == Some(key.as_str()) {
            b = b.fill(u.c.accent_base.alpha(0.25)).border(1.0, u.c.accent_base);
        }
        let (go, tab, menu) = (path.clone(), path.clone(), path.clone());
        b = b
            .on_press(move |s: &mut Files, tx: &mut Tx| {
                if here {
                    s.edit_location(None);
                } else if tx.mods().cmd {
                    s.open_tab(Location::Dir(go.clone()), false);
                } else {
                    s.go(Location::Dir(go.clone()));
                }
            })
            .on_middle_press(move |s: &mut Files| s.open_tab(Location::Dir(tab.clone()), false))
            .on_secondary_press(move |s: &mut Files, at, _: &mut Tx| s.open_menu(MenuKind::Place(menu.clone()), Some(at)));
        if here {
            b = b.help(format!("Type a location  {}", w::keyline(keys(Act::Location))));
        }
        r = r.child(droppable(b, key, Drop::Dir(path)));
        if !here {
            r = r.child(chevron(u));
        }
    }
    if s.marks.stars.contains_key(dir) {
        r = r.child(row().px(4.0).child(u.icon(&ic::STAR, 12.0, u.c.status_yellow)));
    }
    r.child(space())
}

/// The empty rest of the path bar still moves the window.
fn space() -> El {
    el().grow(1.0).h_full().window_drag()
}

fn chevron(u: &Ui) -> El {
    u.icon(&ic::CHEVRON_RIGHT, 10.0, u.c.text_quaternary)
}

/// The folders from the nearest root down to `dir`: home, a disk, or the whole computer.
pub fn trail(s: &Files, dir: &Path) -> Vec<(PathBuf, String)> {
    let home = fs::home();
    let disk = s.volumes.iter().filter_map(|v| Some((v.mount.clone()?, v.name.clone()))).filter(|(m, _)| m != Path::new("/") && dir.starts_with(m)).max_by_key(|(m, _)| m.as_os_str().len());
    let (root, label) = if dir.starts_with(&home) {
        (home, "Home".to_owned())
    } else {
        disk.unwrap_or_else(|| ("/".into(), "Computer".to_owned()))
    };
    let mut out = vec![(root.clone(), label)];
    let mut at = root.clone();
    for c in dir.strip_prefix(&root).into_iter().flat_map(Path::components) {
        at.push(c);
        out.push((at.clone(), c.as_os_str().to_string_lossy().into_owned()));
    }
    out
}

/// The path as text.
fn address(s: &Files, u: &Ui, layer: &mut Vec<El>) -> El {
    let Some(l) = &s.location else { return el() };
    let field = w::bare_field("address-text", &l.edit, "Type a folder or an address such as smb://server", ty::body(), u, |s| match &mut s.location {
        Some(l) => &mut l.edit,
        None => &mut s.spare,
    })
    .on_input_change(|s: &mut Files, _: &mut Tx| s.hint_location())
    .on_input_key(address_key)
    .on_submit(|s: &mut Files, _: &mut Tx| s.submit_location())
    .on_focus_change(|s: &mut Files, on, _: &mut Tx| {
        if !on {
            s.location = None;
        }
    });
    let b = row()
        .key("address")
        .h(size::BUTTON)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(radius::CONTROL)
        .fill(u.c.bg_field)
        .border(1.0, if l.error.is_some() { u.c.status_red } else { u.c.accent_base })
        .no_window_drag()
        .child(field);
    if l.error.is_some() || !l.hints.is_empty() {
        let mut list = col()
            .key("address-hints")
            .anchored("address", Side::Bottom, rune::Align::Start, 6.0)
            .min_w(280.0)
            .max_w(560.0)
            .padding(4.0)
            .radius(radius::PANEL)
            .fill(u.c.bg_popover)
            .border(1.0, u.c.border_popover)
            .shadow(8.0, 24.0, u.shadow(0.4));
        if let Some(e) = &l.error {
            list = list.child(text(e.clone()).font(ty::body()).color(u.c.status_red).px(10.0).py(6.0).wrap());
        }
        for (i, h) in l.hints.iter().enumerate() {
            let go = h.clone();
            let mut r = row()
                .key(format!("hint-{i}"))
                .w_full()
                .h(size::MENU_ROW)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(radius::CONTROL)
                .hover_fill(u.c.bg_menu_hover)
                .focusable(false)
                .child(u.icon(&ic::FOLDER, size::ICON, u.c.status_blue))
                .child(text(fs::tilde(h)).font(ty::body()).color(u.c.text_secondary).truncate_middle().min_w(0.0))
                .on_press(move |s: &mut Files, _: &mut Tx| s.go(Location::Dir(go.clone())));
            if l.picked == Some(i) {
                r = r.fill(u.c.bg_menu_hover);
            }
            list = list.child(r);
        }
        layer.push(list);
    }
    b
}

fn address_key(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(l) = &mut s.location else { return false };
    let n = l.hints.len();
    match ev.key {
        Key::Escape => {
            s.location = None;
            tx.blur();
        }
        Key::Tab if n > 0 => s.complete_location(),
        Key::Down if n > 0 => l.picked = Some(l.picked.map_or(0, |i| (i + 1) % n)),
        Key::Up if n > 0 => l.picked = Some(l.picked.map_or(n - 1, |i| (i + n - 1) % n)),
        _ => return false,
    }
    true
}

/// The search field, with what narrows it.
fn search(s: &Files, u: &Ui) -> El {
    let p = s.pane();
    let Some(q) = &p.search else { return el() };
    let hint = format!("Search {}", p.loc.title());
    row()
        .key("search-box")
        .h(size::BUTTON)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(radius::CONTROL)
        .fill(u.c.bg_field)
        .border(1.0, u.c.border_control)
        .no_window_drag()
        .child(u.icon(&ic::SEARCH, size::ICON, u.c.text_tertiary))
        .child(
            w::bare_field("search-text", &q.edit, &hint, ty::body(), u, |s| {
                if s.pane().search.is_none() {
                    return &mut s.spare;
                }
                &mut s.pane_mut().search.as_mut().expect("just seen").edit
            })
            .on_input_change(|s: &mut Files, _: &mut Tx| {
                let id = s.pane().id;
                s.search_now(id);
            })
            .on_input_key(search_key)
            .on_submit(|s: &mut Files, tx: &mut Tx| {
                if s.pane().selected.is_empty()
                    && let Some(c) = s.pane().cursor.clone()
                {
                    s.pane_mut().select_only(&c);
                }
                s.act(Act::Open, tx);
            }),
        )
        .child(w::small_button("clear", &ic::X, "Close search", u).on_press(|s: &mut Files, tx: &mut Tx| {
            s.close_search();
            tx.blur();
        }))
}

fn search_key(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        // The arrows move through the results while the typing goes on.
        Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Escape => input::move_key(s, ev, tx),
        Key::Tab if !ev.mods.shift => {
            tx.blur();
            true
        }
        _ => false,
    }
}

/// The second line: what's shown, and how.
pub fn filters(s: &Files, room: Room, u: &Ui, k: &Kit, layer: &mut Vec<El>) -> El {
    let p = s.pane();
    let mut left = row().key("filters").grow(1.0).min_w(0.0).gap(4.0).center_y().scroll_x();
    if p.loc == Location::Trash {
        left = left
            .child(text("Items stay here until you empty the trash").font(ty::meta()).color(u.c.text_tertiary).pl(8.0))
            .child(el().grow(1.0))
            .child(w::button("restore-selected", "Restore", Some(&ic::UNDO), u).disabled(!s.can(Act::Restore)).opacity(if s.can(Act::Restore) { 1.0 } else { 0.5 }).on_press(run(Act::Restore)))
            .child(w::button("empty", "Empty trash", Some(&ic::TRASH), u).disabled(!s.can(Act::EmptyTrash)).opacity(if s.can(Act::EmptyTrash) { 1.0 } else { 0.5 }).on_press(run(Act::EmptyTrash)));
    } else if p.loc != Location::Network {
        for show in Show::ALL {
            left = left.child(w::pill(&format!("show-{}", show.label()), show.label(), p.show == show, u).on_press(move |s: &mut Files| {
                s.pane_mut().show = show;
                s.arrange_active();
            }));
        }
    }
    if let Some(q) = &p.search {
        left = left.child(el().w(1.0).h(16.0).mx(4.0).fill(u.c.border_control));
        for (label, days) in [("Any time", None), ("Today", Some(1)), ("Past week", Some(7)), ("Past month", Some(30)), ("Past year", Some(365))] {
            left = left.child(w::pill(&format!("days-{label}"), label, q.days == days, u).on_press(move |s: &mut Files| {
                let id = s.pane().id;
                if let Some(q) = &mut s.pane_mut().search {
                    q.days = days;
                }
                s.search_now(id);
            }));
        }
        left = left.child(
            w::pill("contents", "Inside files", q.contents, u).help("Also look at the text in files").on_press(|s: &mut Files| {
                let id = s.pane().id;
                if let Some(q) = &mut s.pane_mut().search {
                    q.contents = !q.contents;
                }
                s.search_now(id);
            }),
        );
    }
    let open = matches!(&s.menu, Some(m) if m.kind == MenuKind::Display);
    let mut right = row().gap(4.0).center_y();
    if room.panel > 480.0 {
        right = right.child(tool("as-list", Act::List, !p.look.grid, s, u)).child(tool("as-grid", Act::Grid, p.look.grid, s, u));
    }
    right = right.child(w::icon_button("display", &ic::SLIDERS, "Display options", "", open, true, u).on_press(move |s: &mut Files| {
        if open { s.menu = None } else { s.open_menu(MenuKind::Display, None) }
    }));
    if open {
        layer.push(display(s, u));
    }
    let _ = k;
    row().key("view-bar").w_full().h(size::HEADER).px(8.0).gap(8.0).center_y().child(left).child(right)
}

/// How this folder is drawn: layout, order, groups and columns.
fn display(s: &Files, u: &Ui) -> El {
    let look = s.look();
    let title = |t: &str| text(t.to_owned()).font(ty::small()).color(u.c.text_tertiary);
    let part = || col().w_full().gap(8.0).px(12.0).py(12.0);
    let line = || el().w_full().h(1.0).fill(u.c.border_popover);

    let half = |key: &str, i, label: &str, on: bool, act| {
        let b = col()
            .key(key.to_owned())
            .grow(1.0)
            .h(52.0)
            .center()
            .gap(4.0)
            .radius(radius::CONTROL)
            .role("button")
            .checked(on)
            .focusable(true).keyboard_focus_only()
            .focus_ring(2.0, 1.0, u.c.accent_base)
            .child(u.icon(i, size::ICON_LG, if on { u.c.text_primary } else { u.c.text_tertiary }))
            .child(text(label.to_owned()).font(ty::small()).color(if on { u.c.text_primary } else { u.c.text_tertiary }))
            .on_press(move |s: &mut Files, tx: &mut Tx| {
                s.act(act, tx);
                s.open_menu(MenuKind::Display, None);
            });
        if on { b.fill(u.c.bg_chip_on) } else { b.fill(u.c.bg_popover_field) }
    };
    let layout = part().child(row().w_full().gap(6.0).child(half("layout-list", &ic::LIST, "List", !look.grid, Act::List)).child(half("layout-grid", &ic::GRID, "Grid", look.grid, Act::Grid)));

    let mut order = row().w_full().gap(4.0).flex_wrap();
    for by in SortBy::ALL {
        order = order.child(w::chip(&format!("by-{}", by.label()), by.label(), look.sort == by, u).on_press(move |s: &mut Files| {
            s.set_look(|l| {
                l.sort = by;
                l.descending = by.starts_descending();
            });
        }));
    }
    let way = w::chip("way", if look.descending { "Descending" } else { "Ascending" }, false, u)
        .gap(4.0)
        .child(u.icon(if look.descending { &ic::ARROW_DOWN } else { &ic::ARROW_UP }, 11.0, u.c.text_tertiary))
        .on_press(|s: &mut Files| s.set_look(|l| l.descending = !l.descending));
    let mut group = row().w_full().gap(4.0).flex_wrap();
    for by in GroupBy::ALL {
        group = group.child(w::chip(&format!("group-{}", by.label()), by.label(), look.group == by, u).on_press(move |s: &mut Files| s.set_look(|l| l.group = by)));
    }
    let ordering = part()
        .gap(10.0)
        .child(row().w_full().center_y().justify_between().child(title("Ordering")).child(way))
        .child(order)
        .child(title("Grouping"))
        .child(group);

    let toggle = |key: &str, label: &str, on: bool, f: fn(&mut Files)| {
        row()
            .key(key.to_owned())
            .w_full()
            .h(24.0)
            .center_y()
            .justify_between()
            .role("switch")
            .checked(on)
            .label(label.to_owned())
            .focusable(true).keyboard_focus_only()
            .focus_ring(2.0, 3.0, u.c.accent_base)
            .child(text(label.to_owned()).font(ty::body()).color(u.c.text_secondary))
            .child(w::switch(on, u))
            .on_press(f)
    };
    let switches = part()
        .child(toggle("hidden", "Show hidden files", s.prefs.hidden, |s| {
            s.prefs.hidden = !s.prefs.hidden;
            s.save_prefs();
            s.arrange_all();
        }))
        .child(toggle("dirs-first", "Folders before files", s.prefs.dirs_first, |s| {
            s.prefs.dirs_first = !s.prefs.dirs_first;
            s.save_prefs();
            s.arrange_all();
        }));

    let steps = if look.grid { (s.prefs.grid_zoom, crate::app::GRID_TILES.len()) } else { (s.prefs.list_zoom, crate::app::LIST_ROWS.len()) };
    let mut dots = row().gap(4.0).center_y();
    for i in 0..steps.1 {
        dots = dots.child(el().size(6.0, 6.0).radius(3.0).fill(if i <= steps.0 { u.c.accent_base } else { u.c.bg_chip_on }));
    }
    let keep = |act: Act| {
        move |s: &mut Files, tx: &mut Tx| {
            s.act(act, tx);
            s.open_menu(MenuKind::Display, None);
        }
    };
    let zoom = part().child(
        row()
            .w_full()
            .center_y()
            .justify_between()
            .child(text("Size").font(ty::body()).color(u.c.text_secondary))
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(w::small_button("smaller", &ic::MINUS, "Smaller", u).on_press(keep(Act::ZoomOut)))
                    .child(dots)
                    .child(w::small_button("larger", &ic::PLUS, "Larger", u).on_press(keep(Act::ZoomIn))),
            ),
    );

    let mut cols = row().w_full().gap(4.0).flex_wrap();
    type Get = fn(&mut crate::app::Prefs) -> &mut bool;
    let list: [(&str, bool, Get); 5] = [
        ("Type", s.prefs.col_kind, |p| &mut p.col_kind),
        ("Size", s.prefs.col_size, |p| &mut p.col_size),
        ("Modified", s.prefs.col_modified, |p| &mut p.col_modified),
        ("Created", s.prefs.col_created, |p| &mut p.col_created),
        ("Permissions", s.prefs.col_mode, |p| &mut p.col_mode),
    ];
    for (label, on, get) in list {
        cols = cols.child(w::chip(&format!("col-{label}"), label, on, u).on_press(move |s: &mut Files| {
            let v = get(&mut s.prefs);
            *v = !*v;
            s.save_prefs();
        }));
    }
    let mut panel = col()
        .key("display-panel")
        .anchored("display", Side::Bottom, rune::Align::End, 6.0)
        .w(300.0)
        .radius(radius::PANEL)
        .fill(u.c.bg_popover)
        .border(1.0, u.c.border_popover)
        .shadow(12.0, 32.0, u.shadow(0.45))
        .modal(true, |s: &mut Files| s.menu = None)
        .child(layout)
        .child(line())
        .child(ordering)
        .child(line())
        .child(switches)
        .child(line())
        .child(zoom);
    if !look.grid {
        panel = panel.child(line()).child(part().child(title("Columns")).child(cols));
    }
    panel
}

/// Counts and room on the disk, along the bottom.
pub fn footer(s: &Files, u: &Ui) -> El {
    let p = s.pane();
    let left = summary(s, p);
    let mut r = row()
        .key("footer")
        .w_full()
        .h(32.0)
        .px(16.0)
        .gap(12.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], u.c.border_panel)
        .child(text(left).key("summary").font(ty::meta()).color(u.c.text_tertiary).truncate().min_w(0.0).shrink())
        .child(el().grow(1.0));
    if let Some(d) = p.loc.dir()
        && let Some(v) = s.volumes.iter().filter(|v| v.size > 0 && v.mount.as_ref().is_some_and(|m| d.starts_with(m))).max_by_key(|v| v.mount.as_ref().map_or(0, |m| m.as_os_str().len()))
    {
        r = r.child(text(format!("{} free", human_size(v.free))).font(ty::meta()).color(u.c.text_tertiary));
    }
    r
}

fn summary(s: &Files, p: &Pane) -> String {
    if p.loc == Location::Network {
        return String::new();
    }
    let (chosen, some) = (p.totals(), p.first_chosen(2));
    if !some.is_empty() {
        let mut out = match some.as_slice() {
            [e] => format!("“{}” selected", e.name),
            _ => format!("{} selected", plural(chosen.count, "item")),
        };
        if let [e] = some.as_slice()
            && let Some(n) = e.items
        {
            out += &format!(", {}", plural(n as usize, "item"));
        } else if chosen.bytes > 0 {
            out += &format!(", {}", human_size(chosen.bytes));
        }
        return out;
    }
    let mut out = plural(p.shown.len(), if p.searching() { "result" } else { "item" });
    if p.searching() {
        let q = p.search.as_ref();
        if q.is_some_and(|q| q.running) {
            out += ", still looking…";
        } else if q.is_some_and(|q| q.cut_short) {
            out = format!("First {out}. Type more to narrow it down.");
        }
    }
    if p.hidden_out > 0 && !s.prefs.hidden {
        out += &format!(", {} hidden", fs::entry::thousands(p.hidden_out));
    }
    out
}

