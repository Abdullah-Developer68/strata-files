//! Everything that opens over the window and waits for an answer.

use rune::{El, GrowthSpec, Key, KeyEvent, ScrollSpec, SurfaceFit, TextEdit, Tx, col, el, row, text};

use super::look::Ui;
use super::tokens::{radius, size, ty};
use super::{grid, header, icons as ic, inspector, palette, sidebar, widgets as w};
use crate::app::act::{self, Act, Group};
use crate::app::show::{Batch, BatchMode, Compress, Confirm, Connect, Dialog, Name, Naming, OpenWith, Password, Properties, Usage};
use crate::app::{Files, Theme};
use crate::fs;
use crate::fs::archive::Format;
use crate::fs::entry::{Entry, full_date, human_date, human_size, plural, thousands};
use crate::fs::ops::Answer;
use crate::fs::rename::Case;

/// A panel in front of a dimmed window, `top` points down, or in the middle.
fn sheet(key: &str, body: El, top: Option<f32>, corner: f32, u: &Ui) -> El {
    let panel = col()
        .key(key.to_owned())
        .radius(corner)
        .fill(u.c.bg_popover)
        .border(1.0, u.c.border_popover)
        .shadow(16.0, 48.0, u.shadow(0.5))
        .clip_rounded(corner)
        .role("dialog")
        .transition(rune::Transition::scale(0.98).combined(rune::Transition::opacity()))
        .modal_tx(true, |s: &mut Files, tx: &mut Tx| s.close_dialog(tx))
        .child(body);
    let scrim = col().key(format!("{key}-scrim")).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(u.scrim()).items_center();
    match top {
        Some(t) => scrim.pt(t).child(panel),
        None => scrim.justify_center().child(panel),
    }
}

fn title(t: &str, u: &Ui) -> El {
    text(t.to_owned()).font(ty::heading()).color(u.c.text_primary)
}

/// A dialog's usual parts: a heading with a close button, a body, and buttons.
fn form(name: &str, wide: f32, body: El, buttons: Option<El>, u: &Ui) -> El {
    let mut c = col().w(u.wide(wide)).child(
        row()
            .w_full()
            .h(52.0)
            .pl(20.0)
            .pr(12.0)
            .center_y()
            .justify_between()
            .child(title(name, u).truncate().min_w(0.0).shrink())
            .child(w::icon_button("close", &ic::X, "Close", "Esc", false, true, u).on_press(|s: &mut Files, tx: &mut Tx| s.close_dialog(tx))),
    );
    c = c.child(body.w_full().px(20.0).pb(if buttons.is_some() { 4.0 } else { 20.0 }));
    if let Some(b) = buttons {
        c = c.child(b.w_full().px(20.0).py(16.0).gap(8.0).justify_end());
    }
    c
}

fn cancel(u: &Ui) -> El {
    w::secondary("cancel", "Cancel", u).on_press(|s: &mut Files, tx: &mut Tx| s.close_dialog(tx))
}

fn label(t: &str, u: &Ui) -> El {
    text(t.to_owned()).font(ty::small()).color(u.c.text_tertiary)
}

fn wrong(e: Option<&str>, u: &Ui) -> El {
    text(e.unwrap_or("").to_owned()).font(ty::meta()).color(u.c.status_red).min_h(18.0).wrap()
}

/// The text field of the dialog that's open.
fn edit(s: &mut Files) -> &mut TextEdit {
    match &mut s.dialog {
        Some(Dialog::Name(d)) => &mut d.edit,
        Some(Dialog::Compress(d)) => &mut d.edit,
        Some(Dialog::Password(d)) => &mut d.edit,
        Some(Dialog::Connect(d)) => &mut d.edit,
        Some(Dialog::OpenWith(d)) => &mut d.edit,
        Some(Dialog::Shortcuts(e)) => e,
        _ => &mut s.spare,
    }
}

pub fn open(s: &Files, window: f32, height: f32, u: &Ui, layer: &mut Vec<El>) {
    let Some(d) = &s.dialog else { return };
    let tall = height - 80.0;
    let e = match d {
        Dialog::Palette(p) => {
            let wide = 680.0_f32.min(window - 48.0);
            sheet("palette", palette::open(p, wide, (height * 0.88 - 24.0).min(440.0), u), Some((height * 0.12).min(110.0)), radius::DIALOG, u)
        }
        Dialog::Name(d) => sheet("name", name(d, u), None, radius::DIALOG, u),
        Dialog::Batch(d) => sheet("batch", batch(d, u), None, radius::DIALOG, u),
        Dialog::Compress(d) => sheet("compress", compress(d, u), None, radius::DIALOG, u),
        Dialog::Password(d) => sheet("password", password(d, u), None, radius::DIALOG, u),
        Dialog::Properties(d) => sheet("properties", properties(s, d, tall, u), None, radius::DIALOG, u),
        Dialog::Confirm(d) => sheet("confirm", confirm(d, u), None, radius::DIALOG, u),
        Dialog::OpenWith(d) => sheet("open-with", open_with(d, u), None, radius::DIALOG, u),
        Dialog::Connect(d) => sheet("connect", connect(d, u), None, radius::DIALOG, u),
        Dialog::Preferences => sheet("preferences", preferences(s, tall, u), None, radius::DIALOG, u),
        Dialog::Shortcuts(e) => sheet("shortcuts", shortcuts(e, tall, u), None, radius::DIALOG, u),
        Dialog::Usage(d) => sheet("usage", usage(d, tall, u), None, radius::DIALOG, u),
        Dialog::About => sheet("about", about(u), None, radius::DIALOG, u),
        Dialog::Problems { title, items } => sheet("problems", problems(title, items, u), None, radius::DIALOG, u),
        Dialog::QuickLook => sheet("quick-look", quick_look(s, window, height, u), None, radius::DIALOG, u),
    };
    layer.push(e);
}

fn name(d: &Name, u: &Ui) -> El {
    let (head, button, hint) = match &d.what {
        Naming::Folder => ("New folder", "Create", "Folder name"),
        Naming::FolderWith(_) => ("New folder with selection", "Create", "Folder name"),
        Naming::File(_) => ("New file", "Create", "File name"),
        Naming::Bookmark(_) => ("Rename bookmark", "Rename", "Leave empty to use the folder's name"),
        Naming::Pattern => ("Select items matching", "Select", "*.jpg"),
    };
    let ready = d.error.is_none() && (!d.edit.text.is_empty() || matches!(d.what, Naming::Bookmark(_)));
    let mut body = col().gap(8.0).child(
        w::field("name-text", &d.edit, hint, d.error.is_some(), u, edit).on_input_change(|s: &mut Files, _: &mut Tx| s.check_name()).on_submit(|s: &mut Files, tx: &mut Tx| s.submit_name(tx)),
    );
    body = body.child(match (&d.what, &d.error) {
        (Naming::Pattern, None) => text("* stands for any letters, ? for one. Plain text matches anywhere in the name.").font(ty::meta()).color(u.c.text_tertiary).min_h(18.0).wrap(),
        (_, e) => wrong(e.as_deref(), u),
    });
    form(head, 400.0, body, Some(row().child(cancel(u)).child(w::primary("ok", button, false, ready, u).on_press(|s: &mut Files, tx: &mut Tx| s.submit_name(tx)))), u)
}

fn segments(items: Vec<(String, bool, El)>, u: &Ui) -> El {
    let mut r = row().w_full().padding(2.0).gap(2.0).radius(radius::CONTROL).fill(u.c.bg_popover_field);
    for (name, on, hook) in items {
        let b = hook
            .grow(1.0)
            .h(26.0)
            .center()
            .radius(radius::TAB)
            .role("button")
            .checked(on)
            .focusable(true).keyboard_focus_only()
            .focus_ring(2.0, 0.0, u.c.accent_base)
            .child(text(name).font(ty::small()).color(if on { u.c.text_primary } else { u.c.text_tertiary }));
        r = r.child(if on { b.fill(u.c.bg_chip_on) } else { b });
    }
    r
}

fn with_batch(s: &mut Files, f: impl FnOnce(&mut Batch)) {
    if let Some(Dialog::Batch(b)) = &mut s.dialog {
        f(b);
        b.update();
    }
}

fn batch(d: &Batch, u: &Ui) -> El {
    let modes = segments(
        [(BatchMode::Template, "Template"), (BatchMode::Replace, "Find and replace"), (BatchMode::Case, "Change case")]
            .into_iter()
            .map(|(m, l)| (l.to_owned(), d.mode == m, row().key(format!("mode-{l}")).on_press(move |s: &mut Files| with_batch(s, |b| b.mode = m))))
            .collect(),
        u,
    );
    type Get = fn(&mut Batch) -> &mut TextEdit;
    let input = |key: &str, e: &TextEdit, hint: &str, get: Get| {
        w::field(key, e, hint, false, u, move |s| match &mut s.dialog {
            Some(Dialog::Batch(b)) => get(b),
            _ => &mut s.spare,
        })
        .on_input_change(|s: &mut Files, _: &mut Tx| with_batch(s, |_| {}))
        .on_submit(|s: &mut Files, tx: &mut Tx| s.submit_batch(tx))
    };
    let controls = match d.mode {
        BatchMode::Template => {
            let mut chips = row().w_full().gap(4.0).flex_wrap();
            for (tag, l) in [("[name]", "Original name"), ("[n]", "1, 2, 3"), ("[nn]", "01, 02, 03"), ("[nnn]", "001, 002, 003"), ("[date]", "Date changed"), ("[ext]", "Extension")] {
                chips = chips.child(
                    w::chip(&format!("tag-{tag}"), l, false, u)
                        .gap(4.0)
                        .child(u.icon(&ic::PLUS, 9.0, u.c.text_tertiary))
                        .focusable(false)
                        .on_press(move |s: &mut Files| with_batch(s, |b| b.pattern.insert(tag))),
                );
            }
            let step = |key: &str, i, tip: &str, by: i64| {
                w::small_button(key, i, tip, u).on_press(move |s: &mut Files| with_batch(s, |b| b.start = (i64::from(b.start) + by).clamp(0, 99_999) as u32))
            };
            col().w_full().gap(8.0).child(input("pattern", &d.pattern, "[name]", |b| &mut b.pattern)).child(chips).child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(label("Numbers start at", u))
                    .child(step("less", &ic::MINUS, "Lower", -1))
                    .child(text(d.start.to_string()).font(ty::ui()).color(u.c.text_primary).min_w(20.0).align(rune::Align::Center))
                    .child(step("more", &ic::PLUS, "Higher", 1)),
            )
        }
        BatchMode::Replace => row().w_full().gap(8.0).child(input("find", &d.find, "Find", |b| &mut b.find)).child(input("with", &d.with, "Replace with", |b| &mut b.with)),
        BatchMode::Case => {
            let mut r = row().gap(4.0);
            for (c, l) in [(Case::Lower, "lower case"), (Case::Upper, "UPPER CASE"), (Case::Title, "Title Case")] {
                r = r.child(w::chip(&format!("case-{l}"), l, d.case == c, u).on_press(move |s: &mut Files| with_batch(s, |b| b.case = c)));
            }
            r
        }
    };
    let u2 = *u;
    let list = col().key("batch-list").w_full().h(u.list(260.0, 326.0)).radius(radius::CONTROL).fill(u.c.bg_popover_field).scroll(ScrollSpec { stick_bottom: false }).child(
        col()
            .key("batch-rows")
            .w_full()
            .px(12.0)
            .py(6.0)
            .growth(GrowthSpec::default())
            .virtual_rows(d.items.len(), 28.0, |_: &Files, i| format!("rename-{i}").into(), move |s: &Files, i| {
                let Some(Dialog::Batch(b)) = &s.dialog else { return el() };
                let (Some(e), Some(n)) = (b.items.get(i), b.names.get(i)) else { return el() };
                let changed = e.name != *n;
                row()
                    .w_full()
                    .h(28.0)
                    .gap(10.0)
                    .center_y()
                    .child(text(e.name.clone()).font(ty::meta()).color(u2.c.text_tertiary).truncate_middle().w_frac(0.45))
                    .child(u2.icon(&ic::ARROW_RIGHT, 11.0, u2.c.text_quaternary))
                    .child(text(n.clone()).font(ty::meta()).color(if changed { u2.c.text_primary } else { u2.c.text_quaternary }).truncate_middle().grow(1.0).min_w(0.0))
            })
            .instant_changes(),
    );
    let body = col().gap(12.0).child(modes).child(controls).child(list).child(wrong(d.problem.as_deref(), u));
    form(
        &format!("Rename {}", plural(d.items.len(), "item")),
        560.0,
        body,
        Some(row().child(cancel(u)).child(w::primary("ok", "Rename", false, d.problem.is_none(), u).on_press(|s: &mut Files, tx: &mut Tx| s.submit_batch(tx)))),
        u,
    )
}

fn compress(d: &Compress, u: &Ui) -> El {
    let change = |f: fn(&mut Compress, Format), v: Format| {
        move |s: &mut Files| {
            if let Some(Dialog::Compress(c)) = &mut s.dialog {
                f(c, v);
            }
        }
    };
    let formats = segments(
        Format::ALL.into_iter().map(|f| (f.ext().to_owned(), d.format == f, row().key(format!("format{}", f.ext())).on_press(change(|c, f| (c.format, c.error) = (f, None), f)))).collect(),
        u,
    );
    let mut body = col()
        .gap(12.0)
        .child(
            w::field("archive-name", &d.edit, "Archive name", d.error.is_some(), u, edit)
                .on_input_change(|s: &mut Files, _: &mut Tx| {
                    if let Some(Dialog::Compress(c)) = &mut s.dialog {
                        c.error = None;
                    }
                })
                .on_submit(|s: &mut Files, tx: &mut Tx| s.submit_compress(tx)),
        )
        .child(formats)
        .child(text(d.format.about()).font(ty::meta()).color(u.c.text_tertiary).wrap());
    if d.format.takes_password() {
        body = body.child(
            w::field("archive-password", &d.password, "Password (optional)", false, u, |s| match &mut s.dialog {
                Some(Dialog::Compress(c)) => &mut c.password,
                _ => &mut s.spare,
            })
            .secure()
            .on_submit(|s: &mut Files, tx: &mut Tx| s.submit_compress(tx)),
        );
    }
    body = body.child(wrong(d.error.as_deref(), u));
    form(
        &format!("Compress {}", if d.items.len() == 1 { format!("“{}”", fs::display_name(&d.items[0])) } else { plural(d.items.len(), "item") }),
        440.0,
        body,
        Some(row().child(cancel(u)).child(w::primary("ok", "Compress", false, true, u).on_press(|s: &mut Files, tx: &mut Tx| s.submit_compress(tx)))),
        u,
    )
}

fn password(d: &Password, u: &Ui) -> El {
    let body = col()
        .gap(8.0)
        .child(text(format!("“{}” is locked with a password.", fs::display_name(&d.archive))).font(ty::body()).color(u.c.text_tertiary).wrap())
        .child(w::field("archive-password", &d.edit, "Password", d.wrong, u, edit).secure().on_submit(|s: &mut Files, tx: &mut Tx| s.submit_password(tx)))
        .child(wrong(d.wrong.then_some("That password didn't work"), u));
    form("Password needed", 400.0, body, Some(row().child(cancel(u)).child(w::primary("ok", "Extract", false, !d.edit.text.is_empty(), u).on_press(|s: &mut Files, tx: &mut Tx| s.submit_password(tx)))), u)
}

fn confirm(d: &Confirm, u: &Ui) -> El {
    col()
        .w(u.wide(400.0))
        .padding(20.0)
        .gap(8.0)
        .child(title(&d.title, u).wrap())
        .child(text(d.body.clone()).font(ty::body()).color(u.c.text_tertiary).wrap())
        .child(
            row()
                .w_full()
                .pt(12.0)
                .gap(8.0)
                .justify_end()
                .child(cancel(u))
                .child(w::primary("ok", d.button, d.danger, true, u).autofocus().on_press(|s: &mut Files, tx: &mut Tx| s.confirmed(tx))),
        )
}

fn problems(head: &str, items: &[(std::path::PathBuf, String)], u: &Ui) -> El {
    let mut list = col().w_full().max_h(u.list(320.0, 160.0)).gap(2.0).padding(10.0).radius(radius::CONTROL).fill(u.c.bg_popover_field).key("problem-list").scroll(ScrollSpec { stick_bottom: false });
    for (p, why) in items.iter().take(200) {
        list = list.child(
            col()
                .w_full()
                .py(4.0)
                .child(text(fs::display_name(p)).font(ty::small()).color(u.c.text_secondary).truncate_middle())
                .child(text(why.clone()).font(ty::meta()).color(u.c.text_tertiary).wrap()),
        );
    }
    form(head, 460.0, list, Some(row().child(w::primary("ok", "Done", false, true, u).autofocus().on_press(|s: &mut Files, tx: &mut Tx| s.close_dialog(tx)))), u)
}

fn connect(d: &Connect, u: &Ui) -> El {
    let submit = |s: &mut Files, _: &mut Tx| {
        if let Some(Dialog::Connect(c)) = &s.dialog
            && !c.busy
            && !c.edit.text.trim().is_empty()
        {
            let a = c.edit.text.trim().to_owned();
            s.connect(a);
        }
    };
    let mut kinds = row().gap(4.0);
    for (l, scheme) in [("Windows share", "smb://"), ("SSH", "sftp://"), ("FTP", "ftp://"), ("WebDAV", "davs://")] {
        kinds = kinds.child(w::chip(&format!("scheme-{l}"), l, d.edit.text.starts_with(scheme), u).focusable(false).on_press(move |s: &mut Files| {
            if let Some(Dialog::Connect(c)) = &mut s.dialog {
                let rest = c.edit.text.split_once("://").map_or(c.edit.text.clone(), |(_, r)| r.to_owned());
                c.edit = crate::app::show::field(&format!("{scheme}{rest}"), None);
                let end = c.edit.text.len();
                c.edit.set_caret(end);
            }
        }));
    }
    let body = col()
        .gap(12.0)
        .child(w::field("server", &d.edit, "sftp://name@server/folder", d.error.is_some(), u, edit).on_submit(submit))
        .child(kinds)
        .child(text("Uses sign-ins saved in your keyring. Servers that ask for a password need it saved there first, or an SSH key.").font(ty::meta()).color(u.c.text_tertiary).wrap())
        .child(wrong(d.error.as_deref(), u));
    let ready = !d.busy && !d.edit.text.trim().is_empty();
    form("Connect to server", 460.0, body, Some(row().child(cancel(u)).child(w::primary("ok", if d.busy { "Connecting…" } else { "Connect" }, false, ready, u).on_press(submit))), u)
}

fn open_with(d: &OpenWith, u: &Ui) -> El {
    let n = d.results().len();
    let key = move |s: &mut Files, ev: &KeyEvent, tx: &mut Tx| {
        let Some(Dialog::OpenWith(d)) = &mut s.dialog else { return false };
        let n = d.results().len();
        d.picked = match ev.key {
            Key::Down if n > 0 => (d.picked + 1) % n,
            Key::Up if n > 0 => (d.picked + n - 1) % n,
            _ => return false,
        };
        tx.scroll_into_view_in("app-list", format!("app-{}", d.picked));
        true
    };
    let u2 = *u;
    let list = col().key("app-list").w_full().h(u.list(300.0, 230.0)).scroll(ScrollSpec { stick_bottom: false }).scroll_margin(6.0).child(
        col()
            .key("app-rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(n, 40.0, |_: &Files, i| format!("app-{i}").into(), move |s: &Files, i| {
                let Some(Dialog::OpenWith(d)) = &s.dialog else { return el() };
                let res = d.results();
                let Some((a, suggested)) = res.get(i) else { return el() };
                let on = d.picked == i;
                let pic = s.thumbs.icon(&a.icon, 24.0, u2.scale);
                let mut r = row()
                    .w_full()
                    .h(40.0)
                    .px(10.0)
                    .gap(12.0)
                    .center_y()
                    .radius(radius::CONTROL)
                    .focusable(false)
                    .child(match pic {
                        Some(p) => el().size(24.0, 24.0).pixels_fit(p.pixels(), SurfaceFit::Fit),
                        None => row().size(24.0, 24.0).center().child(u2.icon(&ic::APP, 18.0, u2.c.text_tertiary)),
                    })
                    .child(text(a.name.clone()).font(ty::body()).color(if on { u2.c.text_primary } else { u2.c.text_secondary }).truncate().grow(1.0).min_w(0.0))
                    .on_press(move |s: &mut Files| {
                        if let Some(Dialog::OpenWith(d)) = &mut s.dialog {
                            d.picked = i;
                        }
                    })
                    .on_double_press(|s: &mut Files, tx: &mut Tx| s.submit_open_with(tx));
                if *suggested {
                    r = r.child(text("Suggested").font(ty::micro()).color(u2.c.text_tertiary));
                }
                if on { r.fill(u2.c.bg_menu_hover) } else { r.hover_fill(u2.c.bg_popover_field) }
            })
            .instant_changes(),
    );
    let what = if d.paths.len() == 1 { format!("“{}”", fs::display_name(&d.paths[0])) } else { plural(d.paths.len(), "file") };
    let always = row()
        .key("always")
        .gap(8.0)
        .center_y()
        .role("checkbox")
        .checked(d.always)
        .focusable(true).keyboard_focus_only()
        .child(w::checkbox(d.always, u))
        .child(text(format!("Always use it for this type of file ({})", fs::mime::describe(d.mime))).font(ty::meta()).color(u.c.text_tertiary).truncate().min_w(0.0).shrink())
        .on_press(|s: &mut Files| {
            if let Some(Dialog::OpenWith(d)) = &mut s.dialog {
                d.always = !d.always;
            }
        });
    let body = col()
        .gap(10.0)
        .child(
            w::field("app-search", &d.edit, "Search applications", false, u, edit)
                .on_input_change(|s: &mut Files, _: &mut Tx| {
                    if let Some(Dialog::OpenWith(d)) = &mut s.dialog {
                        d.picked = 0;
                    }
                })
                .on_input_key(key)
                .on_submit(|s: &mut Files, tx: &mut Tx| s.submit_open_with(tx)),
        )
        .child(if n == 0 && !d.all.is_empty() { col().w_full().h(300.0).center().child(text("No application matches").font(ty::body()).color(u.c.text_tertiary)) } else { list })
        .child(always);
    form(&format!("Open {what} with"), 440.0, body, Some(row().child(cancel(u)).child(w::primary("ok", "Open", false, n > 0, u).on_press(|s: &mut Files, tx: &mut Tx| s.submit_open_with(tx)))), u)
}

fn properties(s: &Files, d: &Properties, tall: f32, u: &Ui) -> El {
    let one = (d.items.len() == 1).then(|| &d.items[0]);
    let card = |body: El| body.w_full().px(12.0).py(8.0).radius(radius::CARD).fill(u.c.bg_popover_field);
    let mut c = col().key("properties-scroll").w_full().max_h(tall - 60.0).gap(12.0).pb(20.0).scroll(ScrollSpec { stick_bottom: false });
    let sum = {
        let (bytes, n) = d.size;
        let more = if d.counting { "…" } else { "" };
        match one {
            Some(e) if !e.is_dir => format!("{} ({} bytes)", human_size(bytes), thousands(bytes as usize)),
            Some(_) => format!("{}{more} in {}", human_size(bytes), plural(n as usize, "item")),
            None => format!("{}{more} in {}", human_size(bytes), plural(n as usize, "item")),
        }
    };
    let Some(e) = one else {
        let mut facts = col().child(w::fact("Items", w::value(thousands(d.items.len()), u), u)).child(w::fact("Size", w::value(sum, u), u));
        if let Some(dir) = d.items[0].path.parent() {
            facts = facts.child(w::fact("Where", w::value(fs::tilde(dir), u), u));
        }
        return form(&format!("{} selected", plural(d.items.len(), "item")), 440.0, c.child(card(facts)), None, u);
    };
    let pic = match s.thumbs.get(e, 72.0, u.scale) {
        Some(i) => row().size(72.0, 72.0).center().child(el().size(72.0, 72.0).radius(6.0).pixels_fit(i.pixels(), SurfaceFit::Fit)),
        None => row().size(72.0, 72.0).center().child(grid::figure(e, 92.0, u)),
    };
    let rename = e.path.clone();
    c = c.child(
        row().w_full().gap(14.0).center_y().child(pic).child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(e.name.clone()).font(ty::heading()).color(u.c.text_primary).wrap_anywhere().selectable(true))
                .child(text(fs::mime::describe(e.mime)).font(ty::meta()).color(u.c.text_tertiary)),
        ).child(w::small_button("rename", &ic::PENCIL, "Rename", u).on_press(move |s: &mut Files, tx: &mut Tx| {
            s.close_dialog(tx);
            s.start_rename(&rename);
        })),
    );
    let mut facts = col().child(w::fact("Size", w::value(sum, u), u));
    let p = d.props.as_ref();
    if let Some(p) = p.filter(|p| p.on_disk > 0 && !e.is_dir) {
        facts = facts.child(w::fact("On disk", w::value(human_size(p.on_disk), u), u));
    }
    for (k, v) in p.map(|p| p.extra.as_slice()).unwrap_or_default() {
        facts = facts.child(w::fact(k, w::value(v.clone(), u), u));
    }
    facts = facts.child(w::fact("Where", w::value(e.path.parent().map(fs::tilde).unwrap_or_default(), u), u));
    if let Some(t) = p.and_then(|p| p.target.clone()) {
        facts = facts.child(w::fact("Links to", w::value(t, u), u));
    }
    facts = facts.child(w::fact("Type", w::value(e.mime, u), u));
    if let Some((free, total)) = d.space {
        facts = facts.child(w::fact("Free space", col().gap(6.0).child(w::value(format!("{} of {}", human_size(free), human_size(total)), u)).child(w::meter(1.0 - free as f32 / total.max(1) as f32, u.c.accent_base, u)).pb(6.0), u));
    }
    c = c.child(card(facts));
    let mut dates = col().child(w::fact("Modified", w::value(full_date(e.modified), u), u));
    if e.created > 0 {
        dates = dates.child(w::fact("Created", w::value(full_date(e.created), u), u));
    }
    dates = dates.child(w::fact("Opened", w::value(full_date(e.accessed), u), u));
    c = c.child(card(dates));

    if !e.is_dir {
        let (path, mime) = (e.path.clone(), e.mime);
        let app = d.app.as_ref().map_or("No application yet".to_owned(), |a| a.name.clone());
        c = c.child(card(
            row().center_y().justify_between().child(
                row().gap(12.0).center_y().min_w(0.0).shrink().child(text("Opens with").font(ty::meta()).color(u.c.text_tertiary).w(92.0)).child(text(app).font(ty::meta()).color(u.c.text_secondary).truncate().min_w(0.0)),
            ).child(w::chip("change-app", "Change…", false, u).on_press(move |s: &mut Files| {
                s.open_with(vec![path.clone()], mime);
                if let Some(Dialog::OpenWith(d)) = &mut s.dialog {
                    d.always = true;
                }
            })),
        ));
    }
    if let Some(p) = p {
        c = c.child(card(permissions(e, p, u)));
    }
    if !e.is_dir {
        let mut sums = col().w_full();
        match &d.sums {
            Some(v) => {
                for (name, sum) in v {
                    let copy = sum.clone();
                    sums = sums.child(w::fact(
                        name,
                        row().w_full().gap(6.0).child(w::value(sum.clone(), u).font(inspector::mono(11.0, 20.0)).wrap_anywhere().grow(1.0).min_w(0.0)).child(w::small_button("copy", &ic::COPY, "Copy", u).on_press(move |s: &mut Files, tx: &mut Tx| {
                            tx.copy(copy.clone());
                            s.toast("Checksum copied");
                        })),
                        u,
                    ));
                }
            }
            None => {
                sums = sums.child(
                    row().w_full().center_y().justify_between().child(text("Checksums").font(ty::meta()).color(u.c.text_tertiary)).child(
                        w::chip("sums", if d.summing { "Working…" } else { "Compute" }, false, u).on_press(|s: &mut Files| s.compute_sums()),
                    ),
                );
            }
        }
        c = c.child(card(sums));
    }
    form("Properties", 460.0, c, None, u)
}

fn permissions(e: &Entry, p: &fs::props::Props, u: &Ui) -> El {
    let mut table = col().w_full().gap(4.0).child(
        row().w_full().h(20.0).center_y().child(text("Access").font(ty::meta()).color(u.c.text_tertiary).grow(1.0)).children(
            ["Read", "Write", if e.is_dir { "Enter" } else { "Run" }].into_iter().map(|t| text(t).font(ty::micro()).color(u.c.text_tertiary).w(48.0).align(rune::Align::Center)),
        ),
    );
    for (who, name, shift) in [("Owner", p.owner.as_str(), 6), ("Group", p.group.as_str(), 3), ("Others", "", 0)] {
        let mut r = row().w_full().h(24.0).center_y().child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(text(who).font(ty::meta()).color(u.c.text_secondary))
                .child(text(name.to_owned()).font(ty::meta()).color(u.c.text_quaternary).truncate().min_w(0.0)),
        );
        for (what, bit) in [("read", 4u32), ("write", 2), ("run", 1)] {
            let mask = bit << shift;
            let on = p.mode & mask != 0;
            let b = row().key(format!("mode-{who}-{what}")).w(48.0).h(24.0).center().role("checkbox").checked(on).label(format!("{who} can {what}")).child(w::checkbox(on, u));
            r = r.child(if p.mine {
                b.focusable(true).keyboard_focus_only().on_press(move |s: &mut Files| s.set_mode(if on { 0 } else { mask }, mask, false))
            } else {
                b.opacity(0.5)
            });
        }
        table = table.child(r);
    }
    let foot = if !p.mine {
        text("Only its owner can change these").font(ty::meta()).color(u.c.text_quaternary)
    } else if e.is_dir {
        let mode = p.mode;
        row().w_full().justify_end().child(w::chip("apply-all", "Apply to everything inside", false, u).on_press(move |s: &mut Files| {
            // Folders inside keep being enterable; files don't become programs.
            s.set_mode(mode & 0o666, 0o666, true);
        }))
    } else {
        text(format!("{}  ·  {:03o}", fs::props::mode_text(p.mode), p.mode & 0o777)).font(ty::meta()).color(u.c.text_quaternary)
    };
    table.child(row().w_full().h(26.0).center_y().child(foot.grow(1.0)))
}

fn preferences(s: &Files, tall: f32, u: &Ui) -> El {
    type Get = fn(&mut crate::app::Prefs) -> &mut bool;
    type After = fn(&mut Files);
    let nothing: After = |_| {};
    let toggle = |name: &str, about: &str, on: bool, get: Get, after: After| {
        row()
            .key(format!("pref-{name}"))
            .w_full()
            .min_h(52.0)
            .px(14.0)
            .py(8.0)
            .gap(16.0)
            .center_y()
            .role("switch")
            .checked(on)
            .label(name.to_owned())
            .focusable(true).keyboard_focus_only()
            .focus_ring(2.0, -2.0, u.c.accent_base)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(name.to_owned()).font(ty::ui()).color(u.c.text_secondary))
                    .child(text(about.to_owned()).font(ty::meta()).color(u.c.text_tertiary).wrap()),
            )
            .child(w::switch(on, u))
            .on_press(move |s: &mut Files| {
                let v = get(&mut s.prefs);
                *v = !*v;
                s.save_prefs();
                after(s);
            })
    };
    let group = |head: &str, rows: Vec<El>| {
        let mut card = col().w_full().radius(radius::CARD).fill(u.c.bg_popover_field);
        for (i, r) in rows.into_iter().enumerate() {
            if i > 0 {
                card = card.child(row().w_full().px(14.0).child(el().w_full().h(1.0).fill(u.c.border_popover)));
            }
            card = card.child(r);
        }
        col().w_full().gap(8.0).child(text(head.to_owned()).font(ty::small()).color(u.c.text_tertiary).pl(2.0)).child(card)
    };
    let themes = segments(
        [(Theme::System, "System"), (Theme::Light, "Light"), (Theme::Dark, "Dark")]
            .into_iter()
            .map(|(t, l)| {
                (l.to_owned(), s.prefs.theme == t, row().key(format!("theme-{l}")).on_press(move |s: &mut Files| {
                    s.prefs.theme = t;
                    s.save_prefs();
                }))
            })
            .collect(),
        u,
    );
    let theme = row().w_full().h(56.0).px(14.0).gap(16.0).center_y().child(text("Theme").font(ty::ui()).color(u.c.text_secondary).grow(1.0)).child(themes.w(230.0));
    let shortcuts_row = row()
        .key("pref-shortcuts")
        .w_full()
        .min_h(52.0)
        .px(14.0)
        .py(8.0)
        .gap(12.0)
        .center_y()
        .radius(radius::CARD)
        .hover_fill(u.c.bg_menu_hover)
        .role("button")
        .label("Keyboard shortcuts")
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2.0, -2.0, u.c.accent_base)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text("Keyboard shortcuts").font(ty::ui()).color(u.c.text_secondary))
                .child(text("View and search every shortcut.").font(ty::meta()).color(u.c.text_tertiary).wrap()),
        )
        .child(w::keycaps(act::keys(Act::Shortcuts), u))
        .child(u.icon(&ic::CHEVRON_RIGHT, 12.0, u.c.text_tertiary))
        .on_press(|s: &mut Files, tx: &mut Tx| s.act(Act::Shortcuts, tx));
    let p = &s.prefs;
    let body = col()
        .key("prefs-scroll")
        .max_h(tall - 60.0)
        .gap(20.0)
        .pb(20.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(group("Appearance", vec![theme]))
        .child(group("Keyboard", vec![shortcuts_row]))
        .child(group(
            "Opening",
            vec![
                toggle("Open with a single click", "Otherwise a click selects and a double click opens.", p.single_click, |p| &mut p.single_click, nothing),
                toggle("Remember each folder's layout", "Folders keep their own view, order and groups.", p.remember_looks, |p| &mut p.remember_looks, nothing),
            ],
        ))
        .child(group(
            "Lists",
            vec![
                toggle("Folders before files", "Whatever the order is.", p.dirs_first, |p| &mut p.dirs_first, |s| s.arrange_all()),
                toggle("Show hidden files", "Names that start with a dot.", p.hidden, |p| &mut p.hidden, |s| s.arrange_all()),
                toggle("Pictures of files", "Thumbnails for images, videos and documents.", p.thumbnails, |p| &mut p.thumbnails, nothing),
                toggle("Count what's in folders", "Turn off for slow network disks.", p.count_items, |p| &mut p.count_items, |s| s.refresh()),
            ],
        ))
        .child(group("Deleting", vec![toggle("Ask before moving to the trash", "Deleting permanently always asks.", p.confirm_trash, |p| &mut p.confirm_trash, nothing)]));
    form("Settings", 520.0, body, None, u)
}

fn shortcuts(e: &TextEdit, tall: f32, u: &Ui) -> El {
    let m = fs::search::Matcher::new(&e.text);
    let mut list = col().key("shortcut-list").w_full().h((tall - 120.0).min(460.0)).gap(16.0).pb(16.0).scroll(ScrollSpec { stick_bottom: false });
    let mut any = false;
    for g in Group::ALL {
        let mut card = col().w_full().px(12.0).py(4.0).radius(radius::CARD).fill(u.c.bg_popover_field);
        let mut n = 0;
        for a in act::ALL.iter().filter(|a| a.group == g && !a.keys.is_empty() && m.hits(a.label)) {
            let mut caps = row().gap(8.0).center_y();
            for k in a.keys.iter().take(2) {
                caps = caps.child(w::keycaps(k, u));
            }
            card = card.child(row().w_full().h(32.0).center_y().justify_between().child(text(a.label).font(ty::body()).color(u.c.text_secondary)).child(caps));
            n += 1;
        }
        if n > 0 {
            any = true;
            list = list.child(col().w_full().gap(6.0).child(label(g.label(), u)).child(card));
        }
    }
    if !any {
        list = list.child(row().w_full().h(120.0).center().child(text("No shortcut matches").font(ty::body()).color(u.c.text_tertiary)));
    }
    form("Keyboard shortcuts", 520.0, col().gap(12.0).child(w::field("shortcut-search", e, "Search shortcuts", false, u, edit)).child(list), None, u)
}

fn usage(d: &Usage, tall: f32, u: &Ui) -> El {
    let body = match &d.items {
        None => col().h(200.0).center().child(text("Adding up what's inside…").font(ty::body()).color(u.c.text_tertiary)),
        Some(v) if v.is_empty() => col().h(200.0).center().child(text("This folder is empty").font(ty::body()).color(u.c.text_tertiary)),
        Some(v) => {
            let total: u64 = v.iter().map(|(_, n)| n).sum();
            let most = v.first().map_or(1, |(_, n)| *n).max(1);
            let mut list = col().key("usage-list").w_full().max_h(tall - 140.0).scroll(ScrollSpec { stick_bottom: false });
            for (e, n) in v.iter().take(100) {
                let (g, c) = u.entry_glyph(e);
                let (dir, path) = (e.is_dir, e.path.clone());
                list = list.child(
                    row()
                        .key(e.key())
                        .w_full()
                        .h(40.0)
                        .px(10.0)
                        .gap(10.0)
                        .center_y()
                        .radius(radius::CONTROL)
                        .hover_fill(u.c.bg_popover_field)
                        .role("button")
                        .focusable(true).keyboard_focus_only()
                        .child(u.icon(g, size::ICON_LG, c))
                        .child(col().grow(1.0).min_w(0.0).gap(5.0).child(text(e.name.clone()).font(ty::small()).color(u.c.text_secondary).truncate_middle()).child(w::meter(*n as f32 / most as f32, c, u)))
                        .child(text(human_size(*n)).font(ty::meta()).color(u.c.text_tertiary).w(70.0).align(rune::Align::End))
                        .child(text(format!("{:.0}%", *n as f64 * 100.0 / total.max(1) as f64)).font(ty::meta()).color(u.c.text_quaternary).w(36.0).align(rune::Align::End))
                        .on_press(move |s: &mut Files, tx: &mut Tx| {
                            if dir {
                                s.open_usage(path.clone());
                            } else {
                                s.close_dialog(tx);
                                s.reveal(&path);
                            }
                        }),
                );
            }
            col().gap(10.0).child(text(format!("{} in {}", human_size(total), fs::tilde(&d.dir))).font(ty::meta()).color(u.c.text_tertiary).truncate_middle()).child(list)
        }
    };
    let up = d.dir.parent().map(std::path::Path::to_path_buf);
    let go = d.dir.clone();
    let mut buttons = row();
    if let Some(up) = up {
        buttons = buttons.child(w::secondary("usage-up", "Folder above", u).on_press(move |s: &mut Files| s.open_usage(up.clone())));
    }
    buttons = buttons.child(w::primary("usage-go", "Open this folder", false, true, u).on_press(move |s: &mut Files, tx: &mut Tx| {
        s.close_dialog(tx);
        s.go(crate::app::pane::Location::Dir(go.clone()));
    }));
    form("Disk usage", 520.0, body, Some(buttons), u)
}

fn about(u: &Ui) -> El {
    col()
        .w(u.wide(340.0))
        .px(24.0)
        .py(28.0)
        .gap(6.0)
        .items_center()
        .child(sidebar::mark(64.0, u).mb(10.0))
        .child(text(super::NAME).font(ty::title()).color(u.c.text_primary))
        .child(text(format!("Version {}", env!("CARGO_PKG_VERSION"))).font(ty::meta()).color(u.c.text_tertiary))
        .child(text("A file manager for Zorin OS, built with Rune.").font(ty::body()).color(u.c.text_tertiary).align(rune::Align::Center).wrap().pt(8.0))
        .child(w::secondary("ok", "Close", u).mt(16.0).autofocus().on_press(|s: &mut Files, tx: &mut Tx| s.close_dialog(tx)))
}

/// One file, as large as the window allows.
fn quick_look(s: &Files, window: f32, height: f32, u: &Ui) -> El {
    let Some(e) = s.subject() else {
        return col().w(420.0).h(200.0).center().child(text("Nothing is selected").font(ty::body()).color(u.c.text_tertiary));
    };
    let (wide, tall) = ((window * 0.78).clamp(400.0, 1100.0), (height * 0.82).clamp(280.0, 860.0));
    let room = (wide - 40.0, tall - 52.0 - 48.0);
    let d = s.detail.as_ref().filter(|d| d.path == e.path);
    let props = d.and_then(|d| d.props.as_ref());
    let body = if let Some(i) = s.thumbs.full(e, room.0.max(room.1), u.scale) {
        el().size(room.0, room.1).radius(6.0).pixels_fit(i.pixels(), SurfaceFit::Fit)
    } else if let Some(t) = props.and_then(|p| p.text.as_deref()) {
        col()
            .key("look-text")
            .size(room.0, room.1)
            .padding(14.0)
            .radius(radius::CARD)
            .fill(u.c.bg_popover_field)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(text(t.to_owned()).font(inspector::mono(12.5, 19.0)).color(u.c.text_secondary).wrap().selectable(true))
    } else {
        let mut facts = col().gap(4.0).items_center().child(grid::figure(e, 180.0, u)).child(text(inspector::size_of(e, d)).font(ty::body()).color(u.c.text_secondary).pt(12.0));
        for (k, v) in props.map(|p| p.extra.as_slice()).unwrap_or_default() {
            facts = facts.child(text(format!("{k}: {v}")).font(ty::body()).color(u.c.text_tertiary));
        }
        col().size(room.0, room.1).center().child(facts)
    };
    let mut note = vec![fs::mime::describe(e.mime), inspector::size_of(e, d), human_date(e.modified, s.now)];
    note.extend(props.iter().flat_map(|p| &p.extra).take(2).map(|(_, v)| v.clone()));
    col()
        .w(wide)
        .h(tall)
        .child(
            row()
                .w_full()
                .h(52.0)
                .pl(20.0)
                .pr(12.0)
                .gap(8.0)
                .center_y()
                .child(title(&e.name, u).truncate_middle().min_w(0.0).shrink())
                .child(el().grow(1.0))
                .child(w::icon_button("look-prev", &ic::ARROW_LEFT, "Previous", "", false, true, u).on_press(|s: &mut Files, tx: &mut Tx| s.walk(-1, 0, false, false, tx)))
                .child(w::icon_button("look-next", &ic::ARROW_RIGHT, "Next", "", false, true, u).on_press(|s: &mut Files, tx: &mut Tx| s.walk(1, 0, false, false, tx)))
                .child(w::button("look-open", "Open", Some(&ic::OPEN), u).on_press(|s: &mut Files, tx: &mut Tx| {
                    s.close_dialog(tx);
                    header::run(Act::Open)(s, tx);
                }))
                .child(w::icon_button("close", &ic::X, "Close", "Esc", false, true, u).on_press(|s: &mut Files, tx: &mut Tx| s.close_dialog(tx))),
        )
        .child(row().w_full().px(20.0).child(body))
        .child(row().w_full().h(48.0).px(20.0).center_y().child(text(note.join("  ·  ")).font(ty::meta()).color(u.c.text_tertiary).truncate()))
}

/// The question an operation asks when a name is taken.
pub fn ask(s: &Files, u: &Ui, layer: &mut Vec<El>) {
    let Some(a) = s.asks.first() else { return };
    let c = &a.conflict;
    let side = |t: &str, p: &std::path::Path| {
        let e = Entry::read(p.to_path_buf()).ok();
        let mut r = row().w_full().padding(12.0).gap(12.0).center_y().radius(radius::CARD).fill(u.c.bg_popover_field);
        if let Some(e) = &e {
            r = r.child(w::thumb(e, w::shown(s, e, 40.0, u), 40.0, 24.0, u));
        }
        let note = e.map_or_else(String::new, |e| {
            let size = if e.is_dir { "Folder".to_owned() } else { human_size(e.size) };
            format!("{size}  ·  {}", full_date(e.modified))
        });
        r.child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(t.to_owned()).font(ty::small()).color(u.c.text_secondary))
                .child(text(note).font(ty::meta()).color(u.c.text_tertiary).truncate())
                .child(text(p.parent().map(fs::tilde).unwrap_or_default()).font(ty::meta()).color(u.c.text_quaternary).truncate_middle()),
        )
    };
    let name = fs::display_name(&c.to);
    let place = c.to.parent().map(fs::display_name).unwrap_or_default();
    let (head, body, yes) = if c.merge {
        (format!("Merge “{name}”?"), format!("“{place}” already has a folder with this name. Merging puts the contents of both together."), "Merge")
    } else {
        (format!("Replace “{name}”?"), format!("“{place}” already has something with this name. What you replace goes to the trash."), "Replace")
    };
    let all = a.all;
    let answer = |a: Answer| move |s: &mut Files| s.answer(a);
    let panel = col()
        .key("conflict")
        .w(u.wide(460.0))
        .padding(20.0)
        .gap(12.0)
        .radius(radius::DIALOG)
        .fill(u.c.bg_popover)
        .border(1.0, u.c.border_popover)
        .shadow(16.0, 48.0, u.shadow(0.5))
        .role("alertdialog")
        .modal(false, |s: &mut Files| s.answer(Answer::Cancel))
        .child(title(&head, u).wrap())
        .child(text(body).font(ty::body()).color(u.c.text_tertiary).wrap())
        .child(side("Already there", &c.to))
        .child(side("Coming in", &c.from))
        .child(
            row()
                .key("same-for-all")
                .gap(8.0)
                .center_y()
                .role("checkbox")
                .checked(all)
                .focusable(true).keyboard_focus_only()
                .child(w::checkbox(all, u))
                .child(text("Do the same for every conflict").font(ty::meta()).color(u.c.text_tertiary))
                .on_press(|s: &mut Files| {
                    if let Some(a) = s.asks.first_mut() {
                        a.all = !a.all;
                    }
                }),
        )
        .child(
            row()
                .w_full()
                .pt(4.0)
                .gap(8.0)
                .child(w::secondary("stop", "Cancel", u).on_press(answer(Answer::Cancel)))
                .child(el().grow(1.0))
                .child(w::secondary("skip", "Skip", u).on_press(answer(Answer::Skip)))
                .child(w::secondary("both", "Keep both", u).on_press(answer(Answer::KeepBoth)))
                .child(w::primary("replace", yes, false, true, u).autofocus().on_press(answer(Answer::Replace))),
        );
    layer.push(col().key("conflict-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(u.scrim()).center().child(panel));
}
