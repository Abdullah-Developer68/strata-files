//! The details panel: more about what's chosen, without opening a window for it.

use rune::{Drag, El, Phase, ScrollSpec, SurfaceFit, Tx, col, el, row, text};

use super::look::Ui;
use super::tokens::{radius, size, ty};
use super::{grid, header, icons as ic, widgets as w};
use crate::app::Files;
use crate::app::act::Act;
use crate::app::show::Detail;
use crate::fs;
use crate::fs::entry::{Entry, full_date, human_size, plural, thousands};
use crate::fs::meta::TAGS;

pub fn panel(s: &Files, width: f32, u: &Ui) -> El {
    let p = s.pane();
    let body = match (s.subject(), p.selected.len()) {
        (Some(e), _) => one(s, e, width, u),
        (None, 0) => folder(s, width, u),
        (None, n) => several(s, n, u),
    };
    let grip = el()
        .key("details-edge")
        .pin(Some(-3.0), Some(0.0), None, Some(0.0))
        .w(6.0)
        .cursor(rune::Cursor::ResizeColumn)
        .on_drag(|s: &mut Files, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            match d.phase {
                Phase::Down => d.data = s.prefs.details_w,
                Phase::Move => s.prefs.details_w = (d.data - d.dx).clamp(240.0, 460.0),
                Phase::Up => s.save_prefs(),
            }
        });
    row()
        .key("details-panel")
        .w(width)
        .h_full()
        .child(el().w(1.0).h_full().fill(u.c.border_panel))
        .child(col().key("details-scroll").grow(1.0).min_w(0.0).h_full().scroll(ScrollSpec { stick_bottom: false }).child(body))
        .child(grip)
}

/// A large picture of a file, or its icon.
fn picture(s: &Files, e: &Entry, w: f32, h: f32, u: &Ui) -> El {
    let frame = row().w_full().h(h).center().radius(radius::CARD).fill(u.c.bg_raised);
    if let Some(i) = s.thumbs.get(e, 256.0, u.scale) {
        return frame.child(el().size(w - 24.0, h - 24.0).radius(6.0).pixels_fit(i.pixels(), SurfaceFit::Fit));
    }
    frame.child(grid::figure(e, 116.0, u))
}

fn head(name: &str, kind: String, u: &Ui) -> El {
    col()
        .w_full()
        .gap(2.0)
        .child(text(name.to_owned()).font(ty::heading()).color(u.c.text_primary).wrap_anywhere().selectable(true))
        .child(text(kind).font(ty::meta()).color(u.c.text_tertiary).wrap())
}

fn group(title: &str, body: El, u: &Ui) -> El {
    col().w_full().gap(6.0).child(text(title.to_owned()).font(ty::small()).color(u.c.text_tertiary)).child(body)
}

fn one(s: &Files, e: &Entry, width: f32, u: &Ui) -> El {
    let d = s.detail.as_ref().filter(|d| d.path == e.path);
    let props = d.and_then(|d| d.props.as_ref());
    let mut facts = col().w_full();
    facts = facts.child(w::fact("Size", w::value(size_of(e, d), u), u));
    for (k, v) in props.map(|p| p.extra.as_slice()).unwrap_or_default() {
        facts = facts.child(w::fact(k, w::value(v.clone(), u), u));
    }
    if let Some(t) = props.and_then(|p| p.target.clone()) {
        facts = facts.child(w::fact("Links to", w::value(t, u), u));
    }
    facts = facts.child(w::fact("Modified", w::value(full_date(e.modified), u), u));
    if e.created > 0 {
        facts = facts.child(w::fact("Created", w::value(full_date(e.created), u), u));
    }
    let shown = e.origin.as_deref().unwrap_or(&e.path);
    facts = facts.child(w::fact(if e.origin.is_some() { "Was in" } else { "Where" }, w::value(shown.parent().map(fs::tilde).unwrap_or_default(), u), u));
    if let Some(p) = props {
        facts = facts.child(w::fact("Access", w::value(format!("{}, {}", fs::props::mode_text(p.mode), p.owner), u), u));
    }

    let bits = s.marks.tags_of(&e.path);
    let mut tags = row().w_full().gap(6.0);
    for (i, name) in TAGS.iter().enumerate() {
        let on = bits >> i & 1 == 1;
        let path = e.path.clone();
        let dot = row().key(format!("dot-{name}")).size(22.0, 22.0).center().radius(11.0).role("checkbox").checked(on).label(*name).help(*name).focusable(true).keyboard_focus_only();
        let dot = if on { dot.border(1.5, u.tag(i)) } else { dot.hover_fill(u.c.bg_control_active) };
        tags = tags.child(dot.child(el().size(12.0, 12.0).radius(6.0).fill(u.tag(i))).on_press(move |s: &mut Files| s.toggle_tag(std::slice::from_ref(&path), i)));
    }
    let star = s.marks.stars.contains_key(&e.path);
    let mut c = col()
        .key("details-body")
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .child(picture(s, e, width - 33.0, 180.0, u))
        .child(head(&e.name, fs::mime::describe(e.mime), u));
    if !s.in_trash() {
        c = c.child(
            row()
                .w_full()
                .gap(6.0)
                .flex_wrap()
                .child(w::button("d-open", "Open", Some(&ic::OPEN), u).on_press(header::run(Act::Open)))
                .child(w::button("d-star", if star { "Starred" } else { "Star" }, Some(&ic::STAR), u).on_press(header::run(Act::Star)))
                .child(w::button("d-props", "Properties", Some(&ic::INFO), u).on_press(header::run(Act::Properties))),
        );
    }
    c = c.child(group("Details", facts, u));
    if !s.in_trash() {
        c = c.child(group("Tags", tags, u));
    }
    if let Some(t) = props.and_then(|p| p.text.as_deref()) {
        let start: String = t.lines().take(24).collect::<Vec<_>>().join("\n");
        c = c.child(group(
            "Preview",
            col().w_full().padding(10.0).radius(radius::CONTROL).fill(u.c.bg_raised).child(text(start).font(mono(11.0, 16.0)).color(u.c.text_tertiary).wrap()),
            u,
        ));
    }
    c
}

pub fn mono(px: f32, lh: f32) -> rune::tok::TextStyle {
    rune::tok::TextStyle::new(px, 400.0).lh(lh).mono()
}

pub fn size_of(e: &Entry, d: Option<&Detail>) -> String {
    if !e.is_dir {
        return if e.size < 1000 { human_size(e.size) } else { format!("{} ({} bytes)", human_size(e.size), thousands(e.size as usize)) };
    }
    match d.and_then(|d| d.size) {
        Some((bytes, n)) => format!("{}, {}", human_size(bytes), plural(n as usize, "item")),
        None => "Adding up…".into(),
    }
}

/// Nothing chosen: the folder itself.
fn folder(s: &Files, _: f32, u: &Ui) -> El {
    let p = s.pane();
    let kinds = p.kinds();
    let mut facts = col().w_full();
    for (l, n, bytes) in kinds.iter().take(10) {
        let v = if *l == "Folders" { thousands(*n) } else { format!("{}, {}", thousands(*n), human_size(*bytes)) };
        facts = facts.child(w::fact(l, w::value(v, u), u));
    }
    let where_ = p.loc.dir().map(fs::tilde).unwrap_or_default();
    let mut c = col()
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(row().size(36.0, 36.0).center().radius(radius::CARD).fill(u.c.bg_raised).child(u.icon(header::place_icon(&p.loc), size::ICON_LG, u.c.status_blue)))
                .child(head(&p.loc.title(), where_, u).grow(1.0).min_w(0.0)),
        )
        .child(group("In this view", facts, u));
    if p.loc.dir().is_some() {
        c = c.child(w::button("d-usage", "Show disk usage", Some(&ic::DRIVE), u).on_press(header::run(Act::Usage)).self_start());
    }
    c
}

fn several(s: &Files, n: usize, u: &Ui) -> El {
    let p = s.pane();
    let sum = p.totals();
    let mut facts = col().w_full();
    if sum.dirs > 0 {
        facts = facts.child(w::fact("Folders", w::value(thousands(sum.dirs), u), u));
    }
    if n > sum.dirs {
        facts = facts.child(w::fact("Files", w::value(format!("{}, {}", thousands(n - sum.dirs), human_size(sum.bytes)), u), u));
    }
    let mut c = col().w_full().padding(16.0).gap(16.0).child(head(&format!("{} selected", plural(n, "item")), String::new(), u)).child(facts);
    let mut list = col().w_full().gap(2.0);
    for e in p.first_chosen(12) {
        list = list.child(
            row().w_full().h(24.0).gap(8.0).center_y().child(w::thumb(e, w::shown(s, e, 16.0, u), 16.0, 14.0, u)).child(text(e.name.clone()).font(ty::meta()).color(u.c.text_secondary).truncate_middle().min_w(0.0).shrink()),
        );
    }
    if n > 12 {
        list = list.child(text(format!("and {} more", thousands(n - 12))).font(ty::meta()).color(u.c.text_tertiary));
    }
    c = c.child(list);
    c
}
