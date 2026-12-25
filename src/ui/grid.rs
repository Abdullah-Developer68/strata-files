//! The grid layout, and the rubber band both layouts share.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;

use rune::{Drag, El, GridSection, GridSectionItem, GrowthSpec, Icon, Phase, Tx, col, el, row, text};

use super::list::{self, GROUP, SIDE};
use super::look::Ui;
use super::tokens::{radius, ty};
use crate::app::pane::{Location, Pane, Row};
use crate::app::{Band, Files, GRID_TILES, LIST_ROWS};
use crate::fs::entry::{Entry, human_size, plural};
use crate::fs::mime::Cat;

const GAP: f32 = 8.0;
/// The room a tile's name and its second line take.
const CAPTION: f32 = 56.0;

/// How many tiles fit across, and each one's size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cells {
    cols: usize,
    w: f32,
    h: f32,
}

fn cells(width: f32, zoom: usize) -> Cells {
    let want = GRID_TILES[zoom.min(GRID_TILES.len() - 1)];
    let room = (width - SIDE * 2.0 - 16.0).max(want);
    let cols = (((room + GAP) / (want + GAP)) as usize).max(1);
    let w = ((room - GAP * (cols - 1) as f32) / cols as f32).floor();
    Cells { cols, w, h: picture(w, zoom) + CAPTION }
}

fn picture(w: f32, zoom: usize) -> f32 {
    // Tiles stretch to fill the row, but their pictures stay near the size asked for.
    (w - 16.0).min(GRID_TILES[zoom.min(GRID_TILES.len() - 1)] * 0.86).floor()
}

pub fn tiles(s: &Files, p: &Pane, front: bool, width: f32, u: &Ui) -> El {
    let id = p.id;
    let zoom = s.prefs.grid_zoom;
    let c = cells(width, zoom);
    p.cols.set(c.cols);
    let u = *u;
    let grouped = p.rows.len() != p.shown.len();
    let base = col().key("tiles").w_full().px(SIDE + 8.0).pt(8.0).gap(GAP).growth(GrowthSpec::default());
    fn key(s: &Files, id: u32, sec: usize, i: usize) -> Cow<'_, str> {
        let e = s.find(id).and_then(|p| p.all.get(*p.sections.get(sec)?.items.get(i)? as usize));
        e.map_or(Cow::Borrowed("gone"), |e| Cow::Owned(e.key()))
    }
    let build = move |s: &Files, sec: usize, i: usize| -> El {
        let Some(p) = s.find(id) else { return el() };
        let e = p.sections.get(sec).and_then(|x| p.all.get(*x.items.get(i)? as usize));
        e.map_or_else(el, |e| tile(s, p, e, front, c, &u))
    };
    let grid = if grouped {
        base.virtual_grid_sections(
            p.sections.iter().map(|x| GridSection::new(x.items.len()).header_height(GROUP + 4.0)).collect::<Vec<_>>(),
            (c.w, c.h),
            move |s: &Files, item| match item {
                GridSectionItem::Header(i) => Cow::Owned(format!("group:{}", s.find(id).and_then(|p| p.sections.get(i)).map_or("", |x| x.label.as_str()))),
                GridSectionItem::Tile { section, index } => key(s, id, section, index),
            },
            move |s: &Files, item| match item {
                GridSectionItem::Header(i) => {
                    let Some(x) = s.find(id).and_then(|p| p.sections.get(i)) else { return el() };
                    list::group(id, &x.label, x.count, x.folded, &u)
                }
                GridSectionItem::Tile { section, index } => build(s, section, index),
            },
        )
    } else {
        base.virtual_grid(p.shown.len(), (c.w, c.h), move |s: &Files, i| key(s, id, 0, i), move |s: &Files, i| build(s, 0, i))
    };
    let grid = grid.virtual_grid_cols(c.cols).virtual_rows_version((p.version, c.cols)).instant_changes();
    let content = col().key("content").w_full().min_h_frac(1.0).pb(if p.selected.len() > 1 { 72.0 } else { 24.0 }).child(grid);
    list::surface(list::scroller(s, p, content).h_full(), p)
}

fn tile(s: &Files, p: &Pane, e: &Entry, front: bool, c: Cells, u: &Ui) -> El {
    let st = list::stand(s, p, e, front);
    let side = picture(c.w, s.prefs.grid_zoom);
    let shown = super::widgets::shown(s, e, side, u);
    if front && s.renaming.as_ref().is_some_and(|r| r.path == e.path) {
        return made(s, p, e, st, shown, front, side, c, u);
    }
    let more = (side.to_bits(), c.w.to_bits(), c.h.to_bits(), shown.as_ref().map(rune::Image::id));
    list::kept(s, p, e, st, more, u, || made(s, p, e, st, shown, front, side, c, u))
}

#[allow(clippy::too_many_arguments)]
fn made(s: &Files, p: &Pane, e: &Entry, st: list::Stand, shown: Option<rune::Image>, front: bool, side: f32, c: Cells, u: &Ui) -> El {
    let mut t = col().w(c.w).h(c.h).pt(8.0).px(6.0).gap(6.0).items_center().radius(radius::CARD);
    t = if st.over {
        t.fill(u.c.accent_base.alpha(0.2)).border(1.0, u.c.accent_base)
    } else if st.chosen {
        t.fill(u.c.bg_row_selected)
    } else {
        t.hover_fill(u.c.bg_row_hover)
    };
    if st.cursor && !st.chosen {
        t = t.border(1.0, u.c.border_control);
    }
    if st.cut {
        t = t.opacity(0.5);
    }
    let face = match shown {
        Some(i) => row().size(side, side).center().child(el().size(side, side).radius(6.0).pixels_fit(i.pixels(), rune::SurfaceFit::Fit)),
        None => row().size(side, side).center().child(figure(e, side, u)),
    };
    t = t.child(face);
    let editing = s.renaming.as_ref().is_some_and(|r| r.path == e.path) && front;
    if editing && let Some(f) = list::rename_field(s, u) {
        return t.child(f);
    }
    let note = match (e.is_dir, e.items) {
        (true, Some(n)) => plural(n as usize, "item"),
        (true, None) => String::new(),
        _ => human_size(e.size),
    };
    let mut second = row().h(14.0).gap(4.0).center();
    if let Some(m) = list::marks(s, e, u) {
        second = second.child(m);
    }
    second = second.child(text(note).font(ty::micro()).color(u.c.text_quaternary));
    t = t.child(
        col()
            .w_full()
            .gap(2.0)
            .items_center()
            .child(text(e.name.clone()).font(ty::small()).color(if e.hidden { u.c.text_tertiary } else { u.c.text_secondary }).truncate_middle().max_w(c.w - 12.0))
            .child(second),
    );
    list::acts(t.checked(st.chosen), s, p.id, e, matches!(p.loc, Location::Trash))
}

/// A folder or a sheet of paper, drawn for sizes where a line icon would look thin.
pub fn figure(e: &Entry, side: f32, u: &Ui) -> El {
    let (glyph, tint) = u.entry_glyph(e);
    let s = (side * 0.86).min(168.0);
    if e.is_dir {
        let back = tint.mix(u.c.bg_base, if u.dark { 0.52 } else { 0.12 });
        let front = tint.mix(u.c.bg_base, if u.dark { 0.34 } else { 0.0 });
        return el()
            .size(s, s)
            .child(u.icon(&FOLDER_BACK, s, back).absolute(0.0, 0.0))
            .child(u.icon(&FOLDER_FRONT, s, front).absolute(0.0, 0.0));
    }
    let paper = if u.dark { u.c.bg_control_active } else { rune::Color::WHITE };
    let fold = if u.dark { u.c.bg_chip_on } else { u.c.bg_nav_active };
    let mut mark = col().absolute(s * 0.16, s * 0.36).size(s * 0.68, s * 0.52).center().gap(s * 0.05).child(u.icon(glyph, s * 0.3, tint));
    let ext = crate::fs::split_ext(&e.name).1.trim_start_matches('.');
    if side > 80.0 && !ext.is_empty() && ext.len() < 6 && e.cat != Cat::Folder {
        mark = mark.child(text(ext.to_uppercase()).font(rune::tok::TextStyle::new((s * 0.105).clamp(8.0, 14.0), 600.0).lh((s * 0.14).max(10.0))).color(u.c.text_tertiary));
    }
    el().size(s, s)
        .child(u.icon(&PAPER, s, paper).absolute(0.0, 0.0))
        .child(u.icon(&PAPER_EDGE, s, u.c.border_popover).absolute(0.0, 0.0))
        .child(u.icon(&PAPER_FOLD, s, fold).absolute(0.0, 0.0))
        .child(mark)
}

static FOLDER_BACK: Icon = Icon {
    name: "folder-back",
    view: 64.0,
    body: r#"<path d="M4 16C4 12.7 6.7 10 10 10H22.5C24.3 10 26 10.8 27.1 12.2L30 16H54C57.3 16 60 18.7 60 22V48C60 51.3 57.3 54 54 54H10C6.7 54 4 51.3 4 48Z" fill="currentColor"/>"#,
};
static FOLDER_FRONT: Icon = Icon {
    name: "folder-front",
    view: 64.0,
    body: r#"<path d="M4 27C4 23.7 6.7 21 10 21H54C57.3 21 60 23.7 60 27V48C60 51.3 57.3 54 54 54H10C6.7 54 4 51.3 4 48Z" fill="currentColor"/>"#,
};
static PAPER: Icon = Icon {
    name: "paper",
    view: 64.0,
    body: r#"<path d="M11 10C11 6.7 13.7 4 17 4H38L53 19V54C53 57.3 50.3 60 47 60H17C13.7 60 11 57.3 11 54Z" fill="currentColor"/>"#,
};
static PAPER_EDGE: Icon = Icon {
    name: "paper-edge",
    view: 64.0,
    body: r#"<path d="M11.5 10C11.5 7 14 4.5 17 4.5H37.8L52.5 19.2V54C52.5 57 50 59.5 47 59.5H17C14 59.5 11.5 57 11.5 54Z" fill="none" stroke="currentColor" stroke-width="1"/>"#,
};
static PAPER_FOLD: Icon = Icon {
    name: "paper-fold",
    view: 64.0,
    body: r#"<path d="M38 4L53 19H42C39.8 19 38 17.2 38 15Z" fill="currentColor"/>"#,
};

/// Lets a drag that starts on empty space draw a rectangle that selects what it touches.
pub fn banded(s: &Files, content: El, id: u32) -> El {
    let content = content.on_drag(move |s: &mut Files, d: &mut Drag, tx: &mut Tx| {
        tx.instant();
        match d.phase {
            Phase::Down => {
                s.focus_pane(id);
                s.renaming = None;
                let keep = if tx.mods().cmd || tx.mods().shift { HashSet::clone(&s.pane().selected) } else { Default::default() };
                s.band = Some(Band { pane: id, from: [d.x, d.y], to: [d.x, d.y], keep: keep.clone() });
                let p = s.pane_mut();
                p.selected = keep.into();
                tx.blur();
            }
            Phase::Move => {
                let width = d.w;
                let Some(b) = &mut s.band else { return };
                b.to = [d.x.clamp(0.0, d.w), d.y.clamp(0.0, d.h.max(1.0))];
                let b = b.clone();
                let hits = touched(s, &b, width);
                let p = s.pane_mut();
                p.selected = b.keep.into();
                p.cursor = hits.last().cloned().or(p.cursor.take());
                p.anchor = hits.first().cloned().or(p.anchor.take());
                p.selected.extend(hits);
            }
            Phase::Up => s.band = None,
        }
    });
    match &s.band {
        Some(b) if b.pane == id && b.from != b.to => {
            let u = Ui::new(s.dark.get(), 1.0);
            let (x, y) = (b.from[0].min(b.to[0]), b.from[1].min(b.to[1]));
            let (w, h) = ((b.from[0] - b.to[0]).abs(), (b.from[1] - b.to[1]).abs());
            content.child(el().key("band").absolute(x, y).size(w, h).radius(3.0).fill(u.c.accent_base.alpha(0.15)).border(1.0, u.c.accent_base.alpha(0.7)).transition(rune::Transition::none()).inert())
        }
        _ => content,
    }
}

/// The items under a rubber band, from where the layout puts them.
fn touched(s: &Files, b: &Band, width: f32) -> Vec<PathBuf> {
    let Some(p) = s.find(b.pane) else { return Vec::new() };
    let (x0, x1) = (b.from[0].min(b.to[0]), b.from[0].max(b.to[0]));
    let (y0, y1) = (b.from[1].min(b.to[1]), b.from[1].max(b.to[1]));
    let path = |i: u32| p.all[i as usize].path.clone();
    let mut out = Vec::new();
    if !p.look.grid {
        if x1 < SIDE || x0 > width - SIDE {
            return out;
        }
        let h = LIST_ROWS[s.prefs.list_zoom.min(LIST_ROWS.len() - 1)];
        let mut y = list::TOP;
        for r in &p.rows {
            let tall = if matches!(r, Row::Head(_)) { GROUP + 4.0 } else { h };
            if y > y1 {
                break;
            }
            if let Row::Item(i) = r
                && y + tall >= y0
            {
                out.push(path(*i));
            }
            y += tall;
        }
        return out;
    }
    let c = cells(width, s.prefs.grid_zoom);
    let grouped = p.rows.len() != p.shown.len();
    let left = SIDE + 8.0;
    let mut y = 8.0;
    for sec in &p.sections {
        if grouped {
            y += GROUP + 4.0 + GAP;
        }
        for line in sec.items.chunks(c.cols) {
            if y <= y1 && y + c.h >= y0 {
                for (n, i) in line.iter().enumerate() {
                    let x = left + n as f32 * (c.w + GAP);
                    if x <= x1 && x + c.w >= x0 {
                        out.push(path(*i));
                    }
                }
            }
            y += c.h + GAP;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_row() {
        let c = cells(900.0, 2);
        let used = c.w * c.cols as f32 + GAP * (c.cols - 1) as f32;
        assert!(used <= 900.0 - 32.0 && used > 900.0 - 32.0 - c.cols as f32, "{c:?}");
        assert_eq!(cells(40.0, 4).cols, 1);
    }
}
