//! The window: everything here is a function from [`Files`] to elements.

mod dialogs;
mod grid;
mod header;
pub mod icons;
mod inspector;
mod list;
mod look;
mod menus;
mod palette;
#[cfg(debug_assertions)]
pub mod scenes;
mod sidebar;
pub mod tokens;
mod widgets;

use rune::{App, AppSpec, Cx, El, KeyEvent, Tx, WindowSpec, col, row};

use crate::app::pane::Location;
use crate::app::{Files, Theme, keys};
use look::Ui;

pub const APP_ID: &str = "dev.strata.Files";
pub const NAME: &str = "Strata Files";

/// The room around the content panel.
const MARGIN: f32 = 8.0;

/// What the panel leaves for a view, worked out from the window so it's right on the first frame.
#[derive(Clone, Copy)]
struct Room {
    /// The panel's width inside its border.
    panel: f32,
    /// One view's width.
    pane: f32,
    sidebar: f32,
    details: f32,
}

fn room(s: &Files, window: f32) -> Room {
    let sidebar = if s.prefs.sidebar && window > 620.0 { s.prefs.sidebar_w } else { 0.0 };
    let left = if sidebar > 0.0 { 0.0 } else { MARGIN };
    let panel = window - sidebar - left - MARGIN;
    let split = s.tab().panes.len() as f32;
    let details = if s.prefs.details && split < 2.0 && panel > 620.0 { s.prefs.details_w } else { 0.0 };
    Room { panel, pane: (panel - details) / split, sidebar, details }
}

pub fn view(s: &Files, cx: &mut Cx<Files>) -> El {
    s.thumbs.drawing();
    let dark = match s.prefs.theme {
        Theme::System => cx.system_dark(),
        Theme::Dark => true,
        Theme::Light => false,
    };
    s.dark.set(dark);
    // Return presses the button in focus, as everywhere else on this desktop.
    cx.press_on_return();
    let (window, height) = cx.window_size();
    let zone = rune::LocalTime::at(s.now * 1000).offset;
    let day = ((s.now + zone as i64).div_euclid(86_400), zone);
    let u = Ui { window, tall: height, day, ..Ui::new(dark, cx.env().scale) };
    let kit = look::kit(&u);
    cx.caption_color(u.c.text_tertiary);
    let room = room(s, window);
    let tabs = s.tabs.len() > 1;
    // The window's own buttons sit in the middle of whatever is at the top.
    cx.titlebar_height(if tabs { 40.0 } else { widgets::HEADER + MARGIN * 2.0 });
    let insets = cx.chrome_insets();
    let mut layer: Vec<El> = Vec::new();

    let panes = &s.tab().panes;
    let mut views = row().w_full().grow(1.0).min_h(0.0);
    for (i, p) in panes.iter().enumerate() {
        if i > 0 {
            views = views.child(row().w(1.0).h_full().fill(u.c.border_panel));
        }
        let front = p.id == s.pane().id;
        views = views.child(list::pane(s, p, front, panes.len() > 1, room.pane, &u));
    }
    if room.details > 0.0 {
        views = views.child(inspector::panel(s, room.details, &u));
    }
    let panel = col()
        .key("panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(tokens::radius::PANEL)
        .fill(u.c.bg_base)
        .border(1.0, u.c.border_panel)
        .shadow(0.5, 1.0, u.shadow(0.3))
        .clip_rounded(tokens::radius::PANEL)
        .child(header::bar(s, room, if tabs { 0.0 } else { insets.trailing }, &u, &kit, &mut layer))
        .child(header::filters(s, room, &u, &kit, &mut layer))
        .child(views)
        .child(header::footer(s, &u));
    let mut main = col().grow(1.0).min_w(0.0).h_full().pr(MARGIN).pb(MARGIN);
    if room.sidebar == 0.0 {
        main = main.pl(MARGIN);
    }
    if tabs {
        main = main.child(header::tabs(s, insets.trailing, &u));
    } else {
        main = main.pt(MARGIN);
    }
    main = main.child(panel);
    let mut base = row()
        .w_full()
        .h_full()
        .fill(u.c.bg_sidebar)
        .on_drop_move_within(|s: &mut Files, at, _: &mut Tx| s.drag_at(Some((at.x, at.y))))
        .on_drop_hover_within(|s: &mut Files, on, _: &mut Tx| {
            if !on {
                s.drag_at(None);
            }
        });
    if room.sidebar > 0.0 {
        base = base.child(sidebar::bar(s, room.sidebar, insets.leading, &u, &kit, &mut layer));
    }
    base = base.child(main);

    menus::context(s, &u, &kit, &mut layer);
    dialogs::open(s, window, height, &u, &mut layer);
    dialogs::ask(s, &u, &mut layer);
    layer.push(widgets::toasts(s, &u));
    layer.extend(list::in_hand(s));
    rune_kit::root(base, layer)
}

fn poll(s: &mut Files, _: f64, tx: &mut Tx) -> bool {
    let changed = s.poll(tx);
    let title = s.pane().loc.title();
    if s.title != title {
        tx.set_title(if title == "Home" { NAME.to_owned() } else { format!("{title} – {NAME}") });
        s.title = title;
    }
    changed
}

fn on_key(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    keys::rest(s, ev, tx)
}

/// A window on a location, with everything but its key.
pub fn window(start: Vec<Location>, scenes: &'static [(&'static str, fn(&mut Files))]) -> App<Files> {
    let spec = AppSpec {
        min_size: Some((460.0, 400.0)),
        poll: Some(poll),
        on_key: Some(on_key),
        setup: Some(|s: &mut Files, waker| {
            s.attach(waker);
            s.start();
        }),
        scenes,
        ..AppSpec::new(NAME, (1120.0, 720.0), || Files::new(Location::Dir(crate::fs::home())), view)
    };
    App::new(spec)
        .init(move || {
            let mut places = start.into_iter();
            let mut s = Files::new(places.next().unwrap_or_else(|| Location::Dir(crate::fs::home())));
            s.also = places.collect();
            // Snapshots want everything there on the first frame.
            s.inline = rune::is_headless();
            s.thumbs.at_once.set(s.inline);
            s.system_drag = !s.inline && std::env::var_os("WAYLAND_DISPLAY").is_some();
            s
        })
        .app_id(APP_ID)
        .titlebar(rune::Titlebar::new(widgets::HEADER + MARGIN * 2.0).own_frame(true))
        .on_key_capture(keys::capture)
        .on_rest(|s: &mut Files, _: &mut Tx| {
            s.rest();
            false
        })
        .on_open_args(|_: &mut Files, launch: rune::LaunchArgs, _| {
            open_window_on(crate::args::places(&launch.args, launch.cwd.as_deref()));
        })
        .on_close_request(|s: &mut Files, _| if s.may_close() { rune::CloseResponse::Close } else { rune::CloseResponse::Defer })
}

/// Opens another window in this process.
pub fn open_window(loc: Location) {
    open_window_on(vec![loc]);
}

fn open_window_on(start: Vec<Location>) {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static NEXT: AtomicU32 = AtomicU32::new(2);
    let key = format!("window-{}", NEXT.fetch_add(1, Relaxed));
    rune::open_window(WindowSpec::from_app(key, window(start, &[])));
}
