//! The command menu: every command and place behind one field.

use rune::{El, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};

use super::look::Ui;
use super::tokens::{radius, ty};
use super::{icons as ic, widgets as w};
use crate::app::Files;
use crate::app::act::{keys, spec};
use crate::app::pane::Location;
use crate::app::show::{Choice, Dialog, Palette, Purpose};
use crate::fs;

const ROW: f32 = 40.0;

pub fn open(p: &Palette, width: f32, height: f32, u: &Ui) -> El {
    let hint = match &p.purpose {
        Purpose::Command => "Type a command, a folder or a file…",
        Purpose::MoveTo(_) => "Move to which folder?",
        Purpose::CopyTo(_) => "Copy to which folder?",
        Purpose::ExtractTo(_) => "Extract to which folder?",
    };
    let what = match &p.purpose {
        Purpose::MoveTo(v) | Purpose::CopyTo(v) if v.len() == 1 => Some(fs::display_name(&v[0])),
        Purpose::MoveTo(v) | Purpose::CopyTo(v) => Some(fs::entry::plural(v.len(), "item")),
        Purpose::ExtractTo(a) => Some(fs::display_name(a)),
        Purpose::Command => None,
    };
    let field = w::bare_field("palette-text", &p.edit, hint, ty::palette(), u, |s| match &mut s.dialog {
        Some(Dialog::Palette(p)) => &mut p.edit,
        _ => &mut s.spare,
    })
    .h(56.0)
    .on_input_change(|s: &mut Files, tx: &mut Tx| {
        s.update_palette();
        tx.scroll_to_instant("palette-list", 0.0, 0.0);
    })
    .on_input_key(key)
    .on_submit(|s: &mut Files, tx: &mut Tx| s.submit_palette(tx));

    let u2 = *u;
    let n = p.results.len();
    let list = col()
        .key("palette-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_margin(8.0)
        .child(
            col()
                .key("palette-rows")
                .w_full()
                .px(8.0)
                .py(8.0)
                .growth(GrowthSpec::default())
                .virtual_rows(n, ROW, |_: &Files, i| format!("choice-{i}").into(), move |s: &Files, i| match &s.dialog {
                    Some(Dialog::Palette(p)) => p.results.get(i).map_or_else(el, |c| choice(s, c, i, p.picked == i, &u2)),
                    _ => el(),
                })
                .instant_changes(),
        );
    let mut head = col().w_full().px(20.0);
    if let Some(name) = what {
        head = head.child(
            row().pt(14.0).child(
                row()
                    .h(24.0)
                    .max_w(width - 60.0)
                    .px(8.0)
                    .center_y()
                    .radius(radius::TAB)
                    .fill(u.c.bg_popover_field)
                    .child(text(name).font(ty::small()).color(u.c.text_tertiary).truncate()),
            ),
        );
    }
    let head = head.child(row().w_full().gap(10.0).center_y().child(field));
    let body = if n == 0 {
        col().w_full().grow(1.0).center().child(text("Nothing matches").font(ty::body()).color(u.c.text_tertiary))
    } else {
        list
    };
    col().w(width).h(height).child(head).child(el().w_full().h(1.0).fill(u.c.border_popover)).child(body)
}

fn key(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(Dialog::Palette(p)) = &mut s.dialog else { return false };
    let n = p.results.len();
    let to = match ev.key {
        Key::Down if n > 0 => (p.picked + 1) % n,
        Key::Up if n > 0 => (p.picked + n - 1) % n,
        Key::PageDown if n > 0 => (p.picked + 8).min(n - 1),
        Key::PageUp => p.picked.saturating_sub(8),
        _ => return false,
    };
    p.picked = to;
    tx.scroll_into_view_in("palette-list", format!("choice-{to}"));
    true
}

fn choice(s: &Files, c: &Choice, i: usize, on: bool, u: &Ui) -> El {
    let ink = if on { u.c.text_primary } else { u.c.text_secondary };
    let mut r = row().w_full().h(ROW).px(12.0).gap(12.0).center_y().radius(radius::CONTROL).role("option").checked(on).focusable(false);
    r = if on { r.fill(u.c.bg_menu_hover) } else { r.hover_fill(u.c.bg_popover_field) };
    let name = |t: String| text(t).font(ty::body()).color(ink).truncate().min_w(0.0).shrink();
    let aside = |t: String| text(t).font(ty::meta()).color(u.c.text_tertiary).truncate_middle().min_w(0.0).shrink();
    r = match c {
        Choice::Act(a) => {
            let sp = spec(*a);
            r.child(u.icon(sp.icon, 16.0, u.c.text_tertiary)).child(name(sp.label.to_owned())).child(el().grow(1.0)).child(w::keycaps(keys(*a), u))
        }
        Choice::Go { loc, label, detail } => {
            let tint = if matches!(loc, Location::Dir(_)) { u.c.status_blue } else { u.c.text_tertiary };
            r.child(u.icon(super::header::place_icon(loc), 16.0, tint)).child(name(label.clone())).child(el().grow(1.0)).child(aside(detail.clone()))
        }
        Choice::File(p) => {
            let label = fs::display_name(p);
            let found = match &s.dialog {
                Some(Dialog::Palette(d)) => d.found.iter().find(|e| e.path == *p),
                _ => None,
            };
            let (g, tint) = found.map_or((&ic::FILE, u.c.text_tertiary), |e| u.entry_glyph(e));
            r.child(u.icon(g, 16.0, tint)).child(name(label)).child(el().grow(1.0)).child(aside(p.parent().map(fs::tilde).unwrap_or_default()))
        }
    };
    r.on_press(move |s: &mut Files, tx: &mut Tx| {
        if let Some(Dialog::Palette(p)) = &mut s.dialog {
            p.picked = i;
        }
        s.submit_palette(tx);
    })
}
