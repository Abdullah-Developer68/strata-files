//! Named states for snapshots: `strata-files --scene palette --snap out.png`. Only in debug
//! builds.

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;

use rune::{PointerPress, Tx};

use crate::app::act::Act;
use crate::app::jobs::{Ask, Op};
use crate::app::pane::Location;
use crate::app::show::Dialog;
use crate::app::{Files, MenuKind};
use crate::fs;
use crate::fs::entry::GroupBy;
use crate::fs::ops::Conflict;

/// Runs `f` once the folder on screen has been read.
fn then(s: &Files, f: fn(&mut Files, &mut Tx)) {
    fn wait(s: &Files, n: u32, f: fn(&mut Files, &mut Tx)) {
        s.mail.post(move |s, tx| if n == 0 { f(s, tx) } else { wait(s, n - 1, f) });
    }
    wait(s, 12, f);
}

fn at(rel: &str) -> PathBuf {
    fs::home().join(rel)
}

fn go(s: &mut Files, rel: &str) {
    s.pane_mut().loc = Location::Dir(at(rel));
}

fn pick(s: &mut Files, n: usize) {
    if let Some(p) = s.pane().at(n).map(|e| e.path.clone()) {
        s.pane_mut().select_only(&p);
    }
}

pub const ALL: &[(&str, fn(&mut Files))] = &[
    ("list", |s| go(s, "Projects/atlas")),
    ("selected", |s| {
        go(s, "Projects/atlas");
        then(s, |s, _| {
            for n in [1, 2, 4] {
                let p = s.pane().at(n).map(|e| e.path.clone()).unwrap_or_default();
                s.pane_mut().select(&p, true, false);
            }
        });
    }),
    ("grid", |s| {
        go(s, "Pictures");
        s.pane_mut().look.grid = true;
    }),
    ("grid-home", |s| {
        s.pane_mut().look.grid = true;
        s.prefs.grid_zoom = 3;
    }),
    ("groups", |s| {
        go(s, "Projects/atlas");
        s.pane_mut().look.group = GroupBy::Kind;
    }),
    ("grid-groups", |s| {
        go(s, "Projects/atlas");
        s.pane_mut().look.grid = true;
        s.pane_mut().look.group = GroupBy::Modified;
    }),
    ("details", |s| {
        go(s, "Projects/atlas");
        s.prefs.details = true;
        then(s, |s, _| pick(s, 3));
    }),
    ("details-folder", |s| {
        go(s, "Projects/atlas");
        s.prefs.details = true;
    }),
    ("search", |s| then(s, |s, _| s.open_search("no"))),
    ("palette", |s| then(s, |s, tx| s.act(Act::Palette, tx))),
    ("move-to", |s| {
        go(s, "Projects/atlas");
        then(s, |s, tx| {
            pick(s, 2);
            s.act(Act::MoveTo, tx);
        });
    }),
    ("menu", |s| {
        go(s, "Projects/atlas");
        then(s, |s, _| {
            pick(s, 5);
            s.open_menu(MenuKind::Items, Some(PointerPress { x: 460.0, y: 230.0 }));
        });
    }),
    ("menu-tags", |s| {
        go(s, "Projects/atlas");
        then(s, |s, _| {
            pick(s, 5);
            s.open_menu(MenuKind::Items, Some(PointerPress { x: 460.0, y: 130.0 }));
            s.menu.as_mut().unwrap().sub = Some("tags");
        });
    }),
    ("menu-background", |s| s.open_menu(MenuKind::Background, Some(PointerPress { x: 700.0, y: 330.0 }))),
    ("menu-app", |s| s.open_menu(MenuKind::App, None)),
    ("menu-new", |s| s.open_menu(MenuKind::New, None)),
    ("display", |s| s.open_menu(MenuKind::Display, None)),
    ("tabs", |s| {
        s.also = vec![Location::Dir(at("Pictures")), Location::Dir(at("Projects/atlas")), Location::Trash];
    }),
    ("split", |s| {
        go(s, "Projects/atlas");
        then(s, |s, _| {
            s.toggle_split();
            s.go(Location::Dir(at("Pictures")));
        });
    }),
    ("location", |s| {
        go(s, "Projects");
        then(s, |s, tx| s.act(Act::Location, tx));
    }),
    ("rename", |s| {
        go(s, "Projects/atlas");
        then(s, |s, tx| {
            pick(s, 4);
            s.act(Act::Rename, tx);
        });
    }),
    ("new-folder", |s| then(s, |s, tx| s.act(Act::NewFolder, tx))),
    ("batch", |s| {
        go(s, "Pictures");
        then(s, |s, tx| {
            s.pane_mut().select_all();
            s.act(Act::Rename, tx);
        });
    }),
    ("compress", |s| {
        go(s, "Projects/atlas");
        then(s, |s, tx| {
            s.pane_mut().select_all();
            s.act(Act::Compress, tx);
        });
    }),
    ("properties", |s| {
        go(s, "Projects/atlas");
        then(s, |s, tx| {
            pick(s, 5);
            s.act(Act::Properties, tx);
        });
    }),
    ("open-with", |s| {
        go(s, "Projects/atlas");
        then(s, |s, tx| {
            pick(s, 5);
            s.act(Act::OpenWith, tx);
        });
    }),
    ("quick-look", |s| {
        go(s, "Pictures");
        then(s, |s, tx| {
            pick(s, 4);
            s.act(Act::QuickLook, tx);
        });
    }),
    ("quick-text", |s| {
        go(s, "Projects/atlas");
        then(s, |s, tx| {
            pick(s, 11);
            s.act(Act::QuickLook, tx);
        });
    }),
    ("preferences", |s| s.dialog = Some(Dialog::Preferences)),
    ("shortcuts", |s| then(s, |s, tx| s.act(Act::Shortcuts, tx))),
    ("about", |s| s.dialog = Some(Dialog::About)),
    ("connect", |s| then(s, |s, tx| s.act(Act::Connect, tx))),
    ("usage", |s| then(s, |s, tx| s.act(Act::Usage, tx))),
    ("trash", |s| s.pane_mut().loc = Location::Trash),
    ("empty", |s| go(s, "Templates")),
    ("denied", |s| s.pane_mut().loc = Location::Dir("/root".into())),
    ("network", |s| s.pane_mut().loc = Location::Network),
    ("delete", |s| {
        go(s, "Projects/atlas");
        then(s, |s, tx| {
            pick(s, 4);
            s.act(Act::Delete, tx);
        });
    }),
    ("conflict", |s| {
        let (reply, _) = std::sync::mpsc::channel();
        s.asks.push(Ask { conflict: Conflict { from: at("Downloads/invoice-0423.pdf"), to: at("Documents/invoice-0423.pdf"), merge: false }, reply, all: false });
    }),
    ("busy", |s| {
        let progress = std::sync::Arc::new(crate::fs::ops::Progress::default());
        progress.total.store(4_200_000_000, Relaxed);
        progress.done.store(1_730_000_000, Relaxed);
        let id = s.id();
        s.ops.push(Op { id, title: "Copying 214 items to “Backup”".into(), progress, started: std::time::Instant::now() });
        s.toast_undo("Moved “Quarterly report.pdf” to “Documents”");
        s.toast_bad("“old-disk.img”: You don't have permission to do that");
    }),
];
