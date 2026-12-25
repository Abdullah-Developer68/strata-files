//! The controls everything else is made of.

use std::sync::atomic::Ordering::Relaxed;

use rune::{Align, El, Icon, TextEdit, col, el, row, text, text_input};

use super::icons as ic;
use super::look::Ui;
use super::tokens::{radius, size, ty};
use crate::app::Files;
use crate::fs::entry::human_size;

pub const HEADER: f32 = size::HEADER;

/// A round button holding only an icon. `on` draws it as open or in effect.
pub fn icon_button(key: &str, i: &'static Icon, tip: &str, keys: &str, on: bool, enabled: bool, u: &Ui) -> El {
    let c = if !enabled {
        u.c.text_quaternary
    } else if on {
        u.c.text_primary
    } else {
        u.c.text_tertiary
    };
    let b = row()
        .key(key.to_owned())
        .size(size::ICON_BUTTON, size::ICON_BUTTON)
        .center()
        .radius(radius::FULL)
        .role("button")
        .label(tip.to_owned())
        .focusable(true).keyboard_focus_only()
        .no_window_drag()
        .focus_ring(2.0, 1.0, u.c.accent_base)
        .disabled(!enabled)
        .help(if keys.is_empty() { tip.to_owned() } else { format!("{tip}  {keys}") })
        .child(u.icon(i, size::ICON_LG, c));
    if on {
        b.fill(u.c.bg_control_active)
    } else if enabled {
        b.hover_fill(u.c.bg_control_active)
    } else {
        b
    }
}

/// A button with a label, in the outlined style of toolbars and dialogs.
pub fn button(key: &str, label: &str, i: Option<&'static Icon>, u: &Ui) -> El {
    let mut b = row()
        .key(key.to_owned())
        .h(size::BUTTON)
        .px(12.0)
        .gap(6.0)
        .center()
        .radius(radius::FULL)
        .fill(u.c.bg_control)
        .hover_fill(u.c.bg_control_active)
        .border(1.0, u.c.border_control)
        .role("button")
        .no_window_drag()
        .focus_ring(2.0, 1.0, u.c.accent_base);
    if let Some(i) = i {
        b = b.pl(9.0).child(u.icon(i, size::ICON, u.c.text_tertiary));
    }
    b.child(text(label.to_owned()).font(ty::small()).color(u.c.text_secondary))
}

/// The one button a dialog is about.
pub fn primary(key: &str, label: &str, danger: bool, enabled: bool, u: &Ui) -> El {
    let fill = if danger { u.c.status_red } else { u.c.accent_base };
    let b = row()
        .key(key.to_owned())
        .h(size::BUTTON_LG)
        .px(14.0)
        .center()
        .radius(radius::FULL)
        .role("button")
        .disabled(!enabled)
        .focusable(true)
        .focus_ring(2.0, 2.0, u.c.accent_base)
        .child(text(label.to_owned()).font(ty::ui()).color(if enabled { u.c.accent_on } else { u.c.text_quaternary }));
    if enabled { b.fill(fill).hover_fill(if danger { fill.brightness(1.1) } else { u.c.accent_hover }) } else { b.fill(u.c.bg_control_active) }
}

pub fn secondary(key: &str, label: &str, u: &Ui) -> El {
    row()
        .key(key.to_owned())
        .h(size::BUTTON_LG)
        .px(14.0)
        .center()
        .radius(radius::FULL)
        .fill(u.c.bg_control_active)
        .hover_fill(u.c.bg_chip_on)
        .role("button")
        .focusable(true)
        .focus_ring(2.0, 2.0, u.c.accent_base)
        .child(text(label.to_owned()).font(ty::ui()).color(u.c.text_secondary))
}

/// One of a row of choices.
pub fn pill(key: &str, label: &str, on: bool, u: &Ui) -> El {
    let b = row()
        .key(key.to_owned())
        .h(size::BUTTON)
        .px(12.0)
        .center()
        .radius(radius::FULL)
        .role("button")
        .checked(on)
        .no_window_drag()
        .focusable(true).keyboard_focus_only()
        .focus_ring(2.0, 1.0, u.c.accent_base)
        .child(text(label.to_owned()).font(ty::small()).color(if on { u.c.text_primary } else { u.c.text_tertiary }));
    if on { b.fill(u.c.bg_control_active) } else { b.fill(u.c.bg_control).hover_fill(u.c.bg_control_active) }
}

/// A smaller choice inside a popover or dialog.
pub fn chip(key: &str, label: &str, on: bool, u: &Ui) -> El {
    let b = row()
        .key(key.to_owned())
        .h(size::BUTTON_SM)
        .px(9.0)
        .center()
        .radius(radius::TAB)
        .role("button")
        .checked(on)
        .focusable(true).keyboard_focus_only()
        .focus_ring(2.0, 1.0, u.c.accent_base)
        .child(text(label.to_owned()).font(ty::small()).color(if on { u.c.text_primary } else { u.c.text_tertiary }));
    if on {
        b.fill(u.c.bg_chip_on)
    } else {
        b.border(1.0, u.c.border_popover).hover_fill(u.c.bg_popover_field)
    }
}

/// Shortcut keys, each in its own cap.
pub fn keycaps(keys: &str, u: &Ui) -> El {
    let mut r = row().gap(3.0);
    if keys.is_empty() {
        return r;
    }
    // `Ctrl++` is Ctrl and the plus key.
    let parts: Vec<&str> = match keys.strip_suffix("++") {
        Some(rest) => rest.split('+').chain(["+"]).collect(),
        None => keys.split('+').collect(),
    };
    for p in parts {
        r = r.child(
            row()
                .h(18.0)
                .min_w(18.0)
                .px(5.0)
                .center()
                .radius(radius::KBD)
                .border(1.0, u.c.border_popover)
                .child(text(symbol(p).to_owned()).font(ty::micro()).color(u.c.text_tertiary)),
        );
    }
    r
}

fn symbol(key: &str) -> &str {
    match key {
        "Shift" => "⇧",
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        "Enter" => "↵",
        "Backspace" => "⌫",
        k => k,
    }
}

/// Shortcut keys on one line, for menus.
pub fn keyline(keys: &str) -> String {
    let parts: Vec<&str> = match keys.strip_suffix("++") {
        Some(rest) => rest.split('+').chain(["+"]).collect(),
        None => keys.split('+').collect(),
    };
    parts.into_iter().map(symbol).collect::<Vec<_>>().join(" ")
}

/// A one-line text field. `lens` finds its text in the state.
pub fn field(key: &str, edit: &TextEdit, hint: &str, bad: bool, u: &Ui, lens: impl Fn(&mut Files) -> &mut TextEdit + 'static) -> El {
    text_input(edit, ty::body())
        .key(key.to_owned())
        .single_line()
        .align_y(rune::Align::Center)
        .w_full()
        .h(size::BUTTON_LG)
        .px(10.0)
        .radius(radius::CONTROL)
        .fill(u.c.bg_field)
        .border(1.0, if bad { u.c.status_red } else { u.c.border_control })
        .color(u.c.text_primary)
        .caret_color(u.c.accent_hover)
        .selection_color(u.c.accent_base.alpha(0.4))
        .placeholder(hint.to_owned(), u.c.text_quaternary)
        .label(hint.to_owned())
        .focus_ring(1.0, 0.0, if bad { u.c.status_red } else { u.c.accent_base })
        .on_edit(lens)
}

/// A field with no box of its own, for the palette and search.
pub fn bare_field(key: &str, edit: &TextEdit, hint: &str, font: rune::tok::TextStyle, u: &Ui, lens: impl Fn(&mut Files) -> &mut TextEdit + 'static) -> El {
    text_input(edit, font)
        .key(key.to_owned())
        .single_line()
        .align_y(rune::Align::Center)
        .grow(1.0)
        .min_w(0.0)
        .color(u.c.text_primary)
        .caret_color(u.c.accent_hover)
        .selection_color(u.c.accent_base.alpha(0.4))
        .placeholder(hint.to_owned(), u.c.text_quaternary)
        .label(hint.to_owned())
        .no_focus_ring()
        .on_edit(lens)
}

pub fn switch(on: bool, u: &Ui) -> El {
    row()
        .size(size::SWITCH_W, size::SWITCH_H)
        .padding(2.0)
        .radius(radius::FULL)
        .fill(if on { u.c.accent_base } else { u.c.control_off })
        .child(el().w(if on { size::SWITCH_W - size::SWITCH_H } else { 0.0 }).h(1.0))
        .child(el().size(size::SWITCH_H - 4.0, size::SWITCH_H - 4.0).radius(radius::FULL).fill(rune::Color::WHITE))
}

pub fn checkbox(on: bool, u: &Ui) -> El {
    let b = row().size(14.0, 14.0).center().radius(3.5);
    if on {
        b.fill(u.c.accent_base).child(u.icon(&ic::CHECK, 11.0, u.c.accent_on))
    } else {
        b.border(1.0, u.c.border_checkbox)
    }
}

/// A label with its value, for details and properties.
pub fn fact(label: &str, value: El, u: &Ui) -> El {
    row()
        .w_full()
        .min_h(26.0)
        .gap(12.0)
        .items_start()
        .child(text(label.to_owned()).font(ty::meta().lh(20.0)).color(u.c.text_tertiary).w(92.0))
        .child(col().grow(1.0).min_w(0.0).child(value))
}

pub fn value(v: impl Into<String>, u: &Ui) -> El {
    text(v.into()).font(ty::meta().lh(20.0)).color(u.c.text_secondary).wrap().selectable(true).selection_color(u.c.accent_base.alpha(0.4))
}

/// A bar filled from the left.
pub fn meter(fraction: f32, c: rune::Color, u: &Ui) -> El {
    row()
        .w_full()
        .h(4.0)
        .radius(2.0)
        .fill(u.c.bg_control_active)
        .clip_rounded(2.0)
        .child(el().h_full().w_frac(fraction.clamp(0.0, 1.0)).radius(2.0).fill(c))
}

/// Messages that come and go in the corner.
pub fn toasts(s: &Files, u: &Ui) -> El {
    let mut stack = col().key("toasts").pin(None, None, Some(20.0), Some(48.0)).gap(8.0).items_end();
    for t in &s.toasts {
        let id = t.id;
        let mut r = row()
            .key(format!("toast-{id}"))
            .max_w(420.0)
            .min_h(40.0)
            .pl(12.0)
            .pr(6.0)
            .py(6.0)
            .gap(10.0)
            .center_y()
            .radius(radius::PANEL)
            .fill(u.c.bg_popover)
            .border(1.0, u.c.border_popover)
            .shadow(8.0, 24.0, u.shadow(0.4))
            .transition(rune::Transition::offset(0.0, 8.0).combined(rune::Transition::opacity()))
            .role("status")
            .child(if t.bad { u.icon(&ic::WARNING, 16.0, u.c.status_red) } else { u.icon(&ic::CHECK, 16.0, u.c.status_green) })
            .child(text(t.text.clone()).font(ty::body()).color(u.c.text_primary).max_lines(4).shrink());
        if t.undo {
            r = r.child(
                row()
                    .key("undo")
                    .h(size::BUTTON_SM)
                    .px(8.0)
                    .center()
                    .radius(radius::TAB)
                    .hover_fill(u.c.bg_menu_hover)
                    .role("button")
                    .focusable(true)
                    .keyboard_focus_only()
                    .child(text("Undo").font(ty::small()).color(u.c.accent_hover))
                    .on_press(move |s: &mut Files| {
                        s.toasts.retain(|t| t.id != id);
                        s.undo_last();
                    }),
            );
        }
        stack = stack.child(
            r.child(icon_button("close", &ic::X, "Dismiss", "", false, true, u).on_press(move |s: &mut Files| s.toasts.retain(|t| t.id != id))),
        );
    }
    stack
}

/// What's being copied, moved and made, at the foot of the sidebar.
pub fn operations(s: &Files, u: &Ui) -> Option<El> {
    let slow: Vec<_> = s.ops.iter().filter(|o| s.inline || o.started.elapsed() >= crate::app::jobs::BLINK).collect();
    if slow.is_empty() {
        return None;
    }
    let mut stack = col().key("operations").w_full().gap(8.0).pb(8.0);
    for o in slow {
        let id = o.id;
        let p = &o.progress;
        let (done, total) = (p.done.load(Relaxed), p.total.load(Relaxed));
        let detail = if total > 0 {
            let secs = o.started.elapsed().as_secs_f64();
            let rate = done as f64 / secs.max(0.1);
            let left = if secs > 2.0 && rate > 1.0 { remaining((total.saturating_sub(done)) as f64 / rate) } else { String::new() };
            format!("{} of {}{left}", human_size(done), human_size(total))
        } else {
            p.name.lock().map(|n| n.clone()).unwrap_or_default()
        };
        let paused = p.pause.load(Relaxed);
        stack = stack.child(
            col()
                .key(format!("op-{id}"))
                .w_full()
                .padding(10.0)
                .gap(8.0)
                .radius(radius::CARD)
                .fill(u.c.bg_raised)
                .border(1.0, u.c.border_control)
                .child(
                    row()
                        .w_full()
                        .gap(4.0)
                        .center_y()
                        .child(text(o.title.clone()).font(ty::small()).color(u.c.text_secondary).truncate().grow(1.0).min_w(0.0))
                        .child(small_button("cancel", &ic::X, "Cancel", u).on_press(move |s: &mut Files| s.cancel_op(id))),
                )
                .child(meter(p.fraction(), u.c.accent_base, u))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(text(detail).font(ty::micro()).color(u.c.text_tertiary).truncate().min_w(0.0))
                        .child(
                            text(if paused { "Resume" } else { "Pause" })
                                .key("pause")
                                .font(ty::micro())
                                .color(u.c.text_tertiary)
                                .hover_group()
                                .group_color(u.c.text_primary)
                                .role("button")
                                .on_press(move |s: &mut Files| {
                                    if let Some(o) = s.ops.iter().find(|o| o.id == id) {
                                        o.progress.pause.fetch_xor(true, Relaxed);
                                    }
                                }),
                        ),
                ),
        );
    }
    Some(stack)
}

fn remaining(secs: f64) -> String {
    match secs as u64 {
        0..=59 => format!(" · {} s left", (secs as u64).max(1)),
        60..=3599 => format!(" · {} min left", secs as u64 / 60 + 1),
        _ => format!(" · {} h left", secs as u64 / 3600 + 1),
    }
}

/// A 20 point icon button, for rows.
pub fn small_button(key: &str, i: &'static Icon, tip: &str, u: &Ui) -> El {
    row()
        .key(key.to_owned())
        .size(20.0, 20.0)
        .center()
        .radius(radius::TAB)
        .hover_fill(u.c.bg_menu_hover)
        .role("button")
        .label(tip.to_owned())
        .help(tip.to_owned())
        .focusable(true).keyboard_focus_only()
        .child(u.icon(i, 12.0, u.c.text_tertiary))
}

/// The picture of a file at `side` points, if it has one that's ready.
pub fn shown(s: &Files, e: &crate::fs::entry::Entry, side: f32, u: &Ui) -> Option<rune::Image> {
    s.prefs.thumbnails.then(|| s.thumbs.get(e, side, u.scale)).flatten()
}

/// A picture, or the icon that stands for it.
pub fn thumb(e: &crate::fs::entry::Entry, picture: Option<rune::Image>, side: f32, icon_size: f32, u: &Ui) -> El {
    if let Some(i) = picture {
        return el().size(side, side).radius((side * 0.1).clamp(3.0, 8.0)).pixels_fit(i.pixels(), rune::SurfaceFit::Fit);
    }
    let (g, c) = u.entry_glyph(e);
    let gap = (side - icon_size) / 2.0;
    u.icon(g, icon_size, c).mx(gap).my(gap)
}

/// A line of text centred under nothing else, for empty places.
pub fn empty(i: &'static Icon, title: &str, body: &str, u: &Ui) -> El {
    col()
        .gap(6.0)
        .items_center()
        .max_w(340.0)
        .child(row().size(48.0, 48.0).center().radius(radius::TILE).fill(u.c.bg_raised).mb(8.0).child(u.icon(i, 22.0, u.c.text_tertiary)))
        .child(text(title.to_owned()).font(ty::heading()).color(u.c.text_secondary))
        .child(text(body.to_owned()).font(ty::body()).color(u.c.text_tertiary).align(Align::Center).wrap())
}

