//! The design system applied: colours for the theme in use, and the few parts taken from
//! rune-kit dressed to match.

use rune::{Color, El, Icon, icon};
use rune_kit::{Kit, MenuCheckPlacement, MenuMetrics};

use super::icons as ic;
use super::tokens::{self, Colors, radius, ty};
use crate::fs::entry::Entry;
use crate::fs::mime::Cat;

/// What every part needs to draw itself. Small enough to copy into row builders.
#[derive(Clone, Copy)]
pub struct Ui {
    pub c: Colors,
    pub dark: bool,
    pub scale: f32,
    /// The window's width and height, which dialogs keep inside.
    pub window: f32,
    pub tall: f32,
    /// Today, as dates are written against it.
    pub day: (i64, i32),
}

impl Ui {
    pub fn new(dark: bool, scale: f32) -> Ui {
        Ui { c: if dark { tokens::dark() } else { tokens::light() }, dark, scale, window: f32::MAX, tall: f32::MAX, day: (0, 0) }
    }

    /// A dialog's width: `want`, or what the window has room for.
    pub fn wide(&self, want: f32) -> f32 {
        want.min(self.window - 32.0)
    }

    /// The height of a list in a dialog: `want`, or what's left beside `rest` of its own.
    pub fn list(&self, want: f32, rest: f32) -> f32 {
        want.min((self.tall - rest - 24.0).max(72.0))
    }

    pub fn icon(&self, i: &'static Icon, size: f32, c: Color) -> El {
        icon(i, size).color(c)
    }

    pub fn shadow(&self, a: f32) -> Color {
        Color::BLACK.alpha(if self.dark { a } else { a * 0.35 })
    }

    pub fn scrim(&self) -> Color {
        Color::BLACK.alpha(if self.dark { 0.45 } else { 0.22 })
    }

    /// The icon and colour of a kind of file.
    pub fn glyph(&self, cat: Cat) -> (&'static Icon, Color) {
        let c = &self.c;
        match cat {
            Cat::Folder => (&ic::FOLDER, c.status_blue),
            Cat::Image => (&ic::IMAGE, c.status_green),
            Cat::Video => (&ic::VIDEO, c.status_purple),
            Cat::Audio => (&ic::MUSIC, c.status_purple),
            Cat::Pdf => (&ic::PDF, c.status_red),
            Cat::Text => (&ic::TEXT, c.text_tertiary),
            Cat::Sheet => (&ic::SHEET, c.status_green),
            Cat::Slides => (&ic::SHEET, c.status_orange),
            Cat::Code => (&ic::CODE, c.status_teal),
            Cat::Archive => (&ic::ARCHIVE, c.status_orange),
            Cat::App => (&ic::APP, c.accent_hover),
            Cat::Font => (&ic::FONT, c.text_tertiary),
            Cat::Disc => (&ic::DISC, c.text_tertiary),
            Cat::Other => (&ic::FILE, c.text_tertiary),
        }
    }

    pub fn entry_glyph(&self, e: &Entry) -> (&'static Icon, Color) {
        if e.broken { (&ic::WARNING, self.c.status_yellow) } else { self.glyph(e.cat) }
    }

    /// The colours of the seven tags, in their order.
    pub fn tag(&self, i: usize) -> Color {
        let c = &self.c;
        [c.status_red, c.status_orange, c.status_yellow, c.status_green, c.status_blue, c.status_purple, c.status_teal][i.min(6)]
    }
}

/// rune-kit's theme with this design system's values, for its menus.
pub fn kit(u: &Ui) -> Kit {
    let c = &u.c;
    let mut k = Kit::neutral(u.dark);
    k.c.page = c.bg_sidebar;
    k.c.bg_base = c.bg_popover;
    k.c.layer_01 = c.bg_popover;
    k.c.layer_02 = c.bg_popover_field;
    k.c.layer_03 = c.bg_chip_on;
    k.c.text_base = c.text_secondary;
    k.c.text_muted = c.text_tertiary;
    k.c.text_faint = c.text_quaternary;
    k.c.icon_base = c.text_tertiary;
    k.c.icon_muted = c.text_tertiary;
    k.c.icon_faint = c.text_quaternary;
    k.c.bg_accent = c.accent_base;
    k.c.border_base = c.border_popover;
    k.c.border_muted = c.border_popover;
    k.c.border_focus = c.accent_base;
    k.c.hover = if u.dark { rune::Color::WHITE.alpha(0.07) } else { rune::Color::BLACK.alpha(0.05) };
    k.c.pressed = if u.dark { rune::Color::WHITE.alpha(0.1) } else { rune::Color::BLACK.alpha(0.08) };
    k.c.surface_float = c.bg_popover;
    k.c.danger.fg = c.status_red;
    k.ty.ui = ty::body();
    k.ty.ui_medium = ty::ui();
    k.ty.ui_compact = ty::body();
    k.ty.small = ty::meta();
    k.ty.small_medium = ty::small();
    k.radius.sm = radius::TAB;
    k.radius.md = radius::CONTROL;
    k.radius.lg = radius::PANEL;
    k.metrics.menu = Some(MenuMetrics {
        padding: 4.0,
        border_width: 1.0,
        border_color: Some(c.border_popover),
        fill: Some(c.bg_popover),
        check_placement: MenuCheckPlacement::Trailing,
        check_color: Some(c.text_secondary),
        selected_fill: Some(c.bg_menu_hover),
        ..MenuMetrics::kit(&k)
    });
    k
}
