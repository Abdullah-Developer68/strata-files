//! The places down the left side.

use std::path::{Path, PathBuf};

use rune::{Drag, DragPayload, El, Icon, Phase, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, Menu};

use super::look::Ui;
use super::tokens::{radius, size, ty};
use super::{icons as ic, menus, widgets as w};
use crate::app::act::{Act, keys};
use crate::app::jobs::Drop;
use crate::app::pane::Location;
use crate::app::{Dragged, Files, MenuKind, Rest};
use crate::fs;
use crate::fs::meta::TAGS;
use crate::fs::places::{UserDir, VolumeKind};

struct Item {
    key: String,
    label: String,
    icon: &'static Icon,
    tint: Option<rune::Color>,
    loc: Location,
    drop: Option<Drop>,
}

pub fn bar(s: &Files, width: f32, inset: f32, u: &Ui, k: &Kit, layer: &mut Vec<El>) -> El {
    let here = &s.pane().loc;
    let tabs = s.tabs.len() > 1;
    let brand = menus::app(s, k, layer, {
        row()
            .key("app-menu")
            .h(size::NAV_ROW)
            .px(6.0)
            .gap(8.0)
            .center_y()
            .radius(radius::CONTROL)
            .hover_fill(u.c.bg_nav_hover)
            .role("button")
            .label("Strata Files menu")
            .no_window_drag()
            .focusable(true).keyboard_focus_only()
            .child(mark(18.0, u))
            .child(text("Strata").font(ty::ui()).color(u.c.text_primary))
            .child(u.icon(&ic::CHEVRON_DOWN, 10.0, u.c.text_tertiary))
    });
    let top = row()
        .w_full()
        .h(if tabs { 40.0 } else { w::HEADER + 16.0 })
        .pl(10.0 + inset)
        .pr(10.0)
        .gap(2.0)
        .center_y()
        .window_drag()
        .child(brand)
        .child(el().grow(1.0))
        .child(w::icon_button("find", &ic::SEARCH, "Search this folder", keys(Act::Search), false, true, u).on_press(|s: &mut Files, tx: &mut Tx| s.act(Act::Search, tx)))
        .child(new_button(s, u, k, layer));

    // All of it is in this version, and most drawings of the window leave it as it is.
    let folded = ["Places", "Bookmarks", "Devices", "Tags"].map(|n| s.folds.contains(n));
    let busy: Vec<bool> = s.volumes.iter().map(|v| s.busy.contains(&v.key())).collect();
    let version = (here, &s.over, &s.users, &s.bookmarks, &s.volumes, s.trash_full, folded, busy, u.dark);
    let list = rune::memo("sidebar-places", version, || places(s, here, u));

    let mut foot = col().w_full().px(10.0).pb(10.0).pt(8.0);
    if let Some(ops) = w::operations(s, u) {
        foot = foot.child(ops);
    }
    foot = foot.child(
        row()
            .key("settings")
            .w_full()
            .h(size::NAV_ROW)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(radius::CONTROL)
            .hover_fill(u.c.bg_nav_hover)
            .role("button")
            .label("Settings")
            .focusable(true)
            .keyboard_focus_only()
            .focus_ring(2.0, -2.0, u.c.accent_base)
            .child(u.icon(&ic::GEAR, size::ICON, u.c.text_tertiary))
            .child(text("Settings").font(ty::ui()).color(u.c.text_tertiary).grow(1.0))
            .on_press(|s: &mut Files, tx: &mut Tx| s.act(Act::Preferences, tx)),
    );

    col()
        .key("sidebar")
        .w(width)
        .h_full()
        .child(top)
        .child(list)
        .child(foot)
        .child(edge())
}

/// Everywhere the sidebar leads. It's drawn again only when something in the version its caller
/// gives it changes.
fn places(s: &Files, here: &Location, u: &Ui) -> El {
    let nav = |label: &str, icon, loc: Location, drop| Item { key: format!("nav-{label}"), label: label.into(), icon, tint: None, loc, drop };
    let mut list = col()
        .key("places")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(10.0)
        .pb(12.0)
        .gap(1.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(item(s, nav("Home", &ic::HOME, Location::Dir(fs::home()), Some(Drop::Dir(fs::home()))), here, u))
        .child(item(s, nav("Recent", &ic::CLOCK, Location::Recent, None), here, u))
        .child(item(s, nav("Starred", &ic::STAR, Location::Starred, Some(Drop::Star)), here, u));
    let trash = item(s, nav("Trash", &ic::TRASH, Location::Trash, Some(Drop::Trash)), here, u)
        .on_secondary_press(|s: &mut Files, at, _: &mut Tx| s.open_menu(MenuKind::TrashPlace, Some(at)));
    let trash = if s.trash_full {
        trash.child(el().grow(1.0)).child(el().size(6.0, 6.0).mr(4.0).radius(3.0).fill(u.c.text_quaternary).help("The trash has items in it"))
    } else {
        trash
    };
    list = list.child(trash);

    let user: Vec<Item> = s
        .users
        .iter()
        .map(|(kind, path)| Item {
            key: format!("place-{}", path.display()),
            label: fs::display_name(path),
            icon: match kind {
                UserDir::Desktop => &ic::DESKTOP,
                UserDir::Documents => &ic::TEXT,
                UserDir::Downloads => &ic::DOWNLOAD,
                UserDir::Music => &ic::MUSIC,
                UserDir::Pictures => &ic::IMAGE,
                UserDir::Videos => &ic::VIDEO,
            },
            tint: None,
            loc: Location::Dir(path.clone()),
            drop: Some(Drop::Dir(path.clone())),
        })
        .collect();
    if !user.is_empty() {
        list = section(s, list, "Places", None, u);
        if !s.folds.contains("Places") {
            for i in user {
                let path = i.loc.dir().map(Path::to_path_buf).unwrap_or_default();
                list = list.child(item(s, i, here, u).on_secondary_press(move |s: &mut Files, at, _: &mut Tx| s.open_menu(MenuKind::Place(path.clone()), Some(at))));
            }
        }
    }

    list = section(s, list, "Bookmarks", Some(Drop::Bookmarks), u);
    if !s.folds.contains("Bookmarks") {
        if s.bookmarks.is_empty() {
            list = list.child(
                text("Drop a folder here to keep it")
                    .key("bookmark-hint")
                    .font(ty::meta())
                    .color(u.c.text_quaternary)
                    .px(8.0)
                    .py(6.0),
            );
        }
        for b in &s.bookmarks {
            let path = b.path.clone();
            let (carried, target) = (path.clone(), path.clone());
            let i = Item {
                key: format!("bookmark-{}", path.display()),
                label: b.label.clone(),
                icon: &ic::FOLDER,
                tint: None,
                loc: Location::Dir(path.clone()),
                drop: None,
            };
            let k = i.key.clone();
            list = list.child(
                droppable(item(s, i, here, u), k, Drop::Dir(path.clone()))
                    .on_secondary_press(move |s: &mut Files, at, _: &mut Tx| s.open_menu(MenuKind::Place(target.clone()), Some(at)))
                    .on_drag(move |s: &mut Files, d: &mut Drag, tx: &mut Tx| slide(s, &carried, d, tx)),
            );
        }
    }

    if !s.volumes.is_empty() {
        list = section(s, list, "Devices", None, u);
        if !s.folds.contains("Devices") {
            for v in &s.volumes {
                list = list.child(volume(s, v, here, u));
            }
        }
    }

    list = section(s, list, "Tags", None, u);
    if !s.folds.contains("Tags") {
        for (n, name) in TAGS.iter().enumerate() {
            let loc = Location::Tag(n);
            let on = *here == loc;
            let k = format!("tag-{name}");
            let r = base(&k, on, s.over.as_deref() == Some(k.as_str()), u)
                .child(row().size(size::ICON, size::ICON).center().child(el().size(9.0, 9.0).radius(5.0).fill(u.tag(n))))
                .child(text(*name).font(ty::ui()).color(if on { u.c.text_primary } else { u.c.text_tertiary }));
            list = list.child(droppable(goes(r, loc), k, Drop::Tag(n)));
        }
    }
    list
}

/// The program's mark: three layers.
pub fn mark(side: f32, u: &Ui) -> El {
    row()
        .size(side, side)
        .center()
        .radius(side * 0.28)
        .fill(rune::Color::BLACK)
        .border(1.0, rune::Color::WHITE.alpha(0.16))
        .child(u.icon(&LAYERS, side * 0.72, rune::Color::WHITE))
}

static LAYERS: Icon = Icon {
    name: "strata-layers",
    view: 16.0,
    body: r#"<path d="M8 2.2L13.6 5.2L8 8.2L2.4 5.2Z" fill="currentColor"/><path d="M2.6 8.1L8 11L13.4 8.1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.8"/><path d="M2.6 10.9L8 13.8L13.4 10.9" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.5"/>"#,
};

fn new_button(s: &Files, u: &Ui, k: &Kit, layer: &mut Vec<El>) -> El {
    let open = matches!(&s.menu, Some(m) if m.kind == MenuKind::New && m.at.is_none());
    let b = w::icon_button("new", &ic::PLUS, "New", "", open, true, u);
    let m = Menu::new("new-menu")
        .trigger(b)
        .open(open)
        .on_toggle(|s: &mut Files| {
            let open = matches!(&s.menu, Some(m) if m.kind == MenuKind::New);
            if open { s.menu = None } else { s.open_menu(MenuKind::New, None) }
        })
        .on_close(|s: &mut Files| s.menu = None)
        .min_width(220.0);
    menus::new_items(s, m).build(k, layer)
}

/// The thin strip that resizes the sidebar.
fn edge() -> El {
    el().key("sidebar-edge")
        .pin(None, Some(0.0), Some(-3.0), Some(0.0))
        .w(6.0)
        .cursor(rune::Cursor::ResizeColumn)
        .on_drag(|s: &mut Files, d: &mut rune::Drag, tx: &mut Tx| {
            tx.instant();
            match d.phase {
                rune::Phase::Down => d.data = s.prefs.sidebar_w,
                rune::Phase::Move => s.prefs.sidebar_w = (d.data + d.dx).clamp(180.0, 380.0),
                rune::Phase::Up => s.save_prefs(),
            }
        })
}

fn section(s: &Files, list: El, name: &'static str, drop: Option<Drop>, u: &Ui) -> El {
    let folded = s.folds.contains(name);
    let k = format!("section-{name}");
    let over = s.over.as_deref() == Some(k.as_str());
    let mut head = row()
        .key(k.clone())
        .w_full()
        .h(size::NAV_ROW)
        .mt(14.0)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(radius::CONTROL)
        .hover_group()
        .role("button")
        .expanded(!folded)
        .focusable(true).keyboard_focus_only()
        .child(text(name).font(ty::small()).color(u.c.text_tertiary))
        .child(
            row()
                .group_opacity(if folded { 1.0 } else { 0.0 }, 1.0)
                .child(u.icon(if folded { &ic::CHEVRON_RIGHT } else { &ic::CHEVRON_DOWN }, 10.0, u.c.text_tertiary)),
        )
        .on_press(move |s: &mut Files| s.fold_section(name));
    if over {
        head = head.fill(u.c.bg_nav_active);
    }
    list.child(match drop {
        Some(d) => droppable(head, k, d),
        None => head,
    })
}

fn base(key: &str, on: bool, over: bool, u: &Ui) -> El {
    let r = row()
        .key(key.to_owned())
        .w_full()
        .h(size::NAV_ROW)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(radius::CONTROL)
        .role("link")
        .checked(on)
        .focusable(true).keyboard_focus_only()
        .focus_ring(2.0, -2.0, u.c.accent_base);
    if over {
        r.fill(u.c.accent_base.alpha(0.25)).border(1.0, u.c.accent_base)
    } else if on {
        r.fill(u.c.bg_nav_active)
    } else {
        r.hover_fill(u.c.bg_nav_hover)
    }
}

fn goes(r: El, loc: Location) -> El {
    let tab = loc.clone();
    r.on_press(move |s: &mut Files, tx: &mut Tx| {
        if tx.mods().cmd { s.open_tab(loc.clone(), false) } else { s.go(loc.clone()) }
    })
    .on_middle_press(move |s: &mut Files| s.open_tab(tab.clone(), false))
}

fn item(s: &Files, i: Item, here: &Location, u: &Ui) -> El {
    let on = *here == i.loc;
    let c = if on { u.c.text_primary } else { u.c.text_tertiary };
    let r = base(&i.key, on, s.over.as_deref() == Some(i.key.as_str()), u)
        .child(u.icon(i.icon, size::ICON, i.tint.unwrap_or(c)))
        .child(text(i.label).font(ty::ui()).color(c).truncate().min_w(0.0).shrink());
    let r = goes(r, i.loc);
    match i.drop {
        Some(d) => droppable(r, i.key, d),
        None => r,
    }
}

/// Moves a bookmark along its list while it's dragged, and keeps the new order once it's let go.
fn slide(s: &mut Files, path: &Path, d: &Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down => {}
        Phase::Move => {
            if d.dx.abs() > 4.0 || d.dy.abs() > 4.0 {
                let path = path.to_path_buf();
                let [x, y] = d.window;
                tx.elements_at(x, y, move |s: &mut Files, under, _| {
                    let over = under.iter().find_map(|p| Some(PathBuf::from(p.key.as_deref()?.strip_prefix("bookmark-")?)));
                    let find = |p: &Path| s.bookmarks.iter().position(|b| b.path == p);
                    if let (Some(from), Some(to)) = (find(&path), over.and_then(|o| find(&o)))
                        && from != to
                    {
                        let b = s.bookmarks.remove(from);
                        s.bookmarks.insert(to, b);
                    }
                });
            }
        }
        Phase::Up if d.cancelled() => s.places_changed(Ok(())),
        Phase::Up => {
            if let Some(n) = s.bookmarks.iter().position(|b| b.path == path) {
                let path = path.to_path_buf();
                s.work("bookmark", move || fs::places::move_bookmark(&path, n), |s, r, _| s.places_changed(r));
            }
        }
    }
}

/// Lets files land on an element, from this program or another. A folder opens when a drag
/// rests on it.
pub fn droppable(r: El, key: String, to: Drop) -> El {
    let rest = match &to {
        Drop::Dir(d) => Some(Rest::Dir(d.clone())),
        _ => None,
    };
    takes(r, key, to, rest)
}

/// [`droppable`], with what a drag resting there opens.
pub fn takes(r: El, key: String, to: Drop, rest: Option<Rest>) -> El {
    let (hover, outside, dropped) = (key.clone(), key, to.clone());
    let (accepts, held) = (to.clone(), rest.clone());
    r.accepts_payload(move |_: &Files, p: &DragPayload| p.downcast_ref::<Dragged>().is_some_and(|v| fits(&v.0, &accepts)))
        .on_payload_hover(move |s: &mut Files, h, _: &mut Tx| if h.left() { s.drag_off(&hover) } else { s.drag_over(&hover, rest.clone()) })
        .on_payload_drop(move |s: &mut Files, p: &DragPayload, _, tx: &mut Tx| {
            s.drag_at(None);
            if let Some(f) = p.downcast_ref::<Dragged>() {
                let m = tx.mods();
                s.drop_on(f.0.clone(), to.clone(), m.ctrl || m.cmd, m.shift);
            }
        })
        .on_drop_hover(move |s: &mut Files, on, _: &mut Tx| if on { s.drag_over(&outside, held.clone()) } else { s.drag_off(&outside) })
        .on_drop_files(move |s: &mut Files, files, tx: &mut Tx| {
            s.drag_at(None);
            if fits(files, &dropped) {
                let m = tx.drag_mods();
                s.drop_on(files.to_vec(), dropped.clone(), m.ctrl || m.cmd, m.shift);
            }
        })
}

/// A folder can't go into itself.
fn fits(files: &[PathBuf], to: &Drop) -> bool {
    match to {
        Drop::Dir(d) => !files.iter().any(|f| d.starts_with(f)),
        _ => true,
    }
}

fn volume(s: &Files, v: &fs::places::Volume, here: &Location, u: &Ui) -> El {
    let key = v.key();
    let on = v.mount.as_deref().is_some_and(|m| here.dir() == Some(m));
    let c = if on { u.c.text_primary } else { u.c.text_tertiary };
    let busy = s.busy.contains(&key);
    let icon = match v.kind {
        VolumeKind::Disk => &ic::DRIVE,
        VolumeKind::Removable => &ic::USB,
        VolumeKind::Network => &ic::NETWORK,
    };
    let k = format!("volume-{key}");
    let used = v.size.saturating_sub(v.free) as f32 / v.size.max(1) as f32;
    let tip = match (&v.mount, v.size) {
        (Some(_), s) if s > 0 => format!("{} free of {}", fs::entry::human_size(v.free), fs::entry::human_size(s)),
        (None, _) => "Not mounted. Click to mount and open it.".into(),
        _ => String::new(),
    };
    let mut names = col().grow(1.0).min_w(0.0).gap(4.0).child(text(v.name.clone()).font(ty::ui()).color(c).truncate());
    let mounted = v.mount.is_some() && v.size > 0;
    if mounted {
        let full = used > 0.92;
        names = names.child(el().w_full().h(3.0).radius(1.5).fill(u.c.bg_nav_active).child(el().h(3.0).w_frac(used).radius(1.5).fill(if full { u.c.status_red } else { u.c.text_quaternary })));
    }
    let (open, tab, menu) = (key.clone(), key.clone(), key.clone());
    let mut r = base(&k, on, s.over.as_deref() == Some(k.as_str()), u)
        .child(u.icon(icon, size::ICON, c))
        .child(names)
        .help(tip)
        .on_press(move |s: &mut Files, tx: &mut Tx| {
            let tab = tx.mods().cmd;
            s.open_volume(&open, tab);
        })
        .on_middle_press(move |s: &mut Files| s.open_volume(&tab, true))
        .on_secondary_press(move |s: &mut Files, at, _: &mut Tx| s.open_menu(MenuKind::Volume(menu.clone()), Some(at)));
    if mounted {
        r = r.h(36.0);
    }
    if busy {
        r = r.child(text("…").font(ty::ui()).color(u.c.text_tertiary));
    } else if v.can_unmount() {
        let removable = v.kind == VolumeKind::Removable;
        r = r.child(
            w::small_button("eject", &ic::EJECT, if removable { "Eject" } else { "Unmount" }, u).on_press(move |s: &mut Files| s.release_volume(&key, removable)),
        );
    }
    match &v.mount {
        Some(m) => droppable(r, k, Drop::Dir(m.clone())),
        None => r,
    }
}

