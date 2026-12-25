//! Drives the real interface against real folders, with a home of its own.

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};

use rune::{Env, Key, KeyEvent, Mods, PhysicalInput, Runtime};
use strata_files::app::{Files, Prefs};
use strata_files::app::pane::Location;
use strata_files::app::show::Dialog;
use strata_files::fs::entry::SortBy;

/// Everything the application writes goes to a temporary home shared by the tests in this file.
fn home() -> PathBuf {
    static ONCE: Once = Once::new();
    let home = std::env::temp_dir().join(format!("strata-interface-{}", std::process::id()));
    ONCE.call_once(|| {
        for d in ["Documents", "Pictures", ".config", ".local/share", ".cache"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        // SAFETY: every test calls this before anything reads the environment.
        unsafe {
            for (k, v) in [("HOME", ""), ("XDG_CONFIG_HOME", ".config"), ("XDG_DATA_HOME", ".local/share"), ("XDG_CACHE_HOME", ".cache")] {
                std::env::set_var(k, if v.is_empty() { home.clone() } else { home.join(v) });
            }
            // Rune's debug builds check the paint they carry over from the last frame, and the
            // check is wrong about lists that didn't change while something beside them did: it
            // leaves out what `own_key_with` adds for them. Nothing here looks at the paint.
            std::env::set_var("RUNE_PAINT_KEEP", "0");
        }
    });
    home
}

/// A window on a folder of its own.
struct Stage {
    rt: Runtime<Files>,
    dir: PathBuf,
}

fn stage(files: &[&str]) -> Stage {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = home().join(format!("stage-{}", N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    for f in files {
        match f.strip_suffix('/') {
            Some(d) => std::fs::create_dir_all(dir.join(d)).unwrap(),
            None => {
                std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
                std::fs::write(dir.join(f), format!("this is {f}\n")).unwrap();
            }
        }
    }
    let mut rt = strata_files::ui::window(vec![Location::Dir(dir.clone())], &[]).headless_runtime((1120.0, 720.0), Env::new(true, 1.0));
    // Tests share a settings file, and some change it.
    rt.state.prefs = Prefs::from_store(&Default::default());
    // There's no system here to take a drag over.
    rt.state.system_drag = false;
    let mut s = Stage { rt, dir };
    s.settle();
    s
}

impl Stage {
    fn settle(&mut self) {
        for n in 0..1000 {
            self.rt.frame(0.02);
            self.answer_clipboard();
            if n > 6 && self.rt.state.out.get() == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("still busy after two seconds");
    }

    /// There's no desktop here to hold what was copied, so it's handed back as GNOME would.
    fn answer_clipboard(&mut self) {
        for r in self.rt.take_clipboard_read_requests() {
            let held = self.rt.state.clip.as_ref().map(|(files, cut)| {
                let mut t = if *cut { "cut" } else { "copy" }.to_owned();
                for f in files {
                    t += &format!("\n{}", strata_files::fs::path_to_uri(f));
                }
                t.into_bytes()
            });
            self.rt.complete_clipboard_format_read(r.id, held);
        }
    }

    fn row(&self, name: &str) -> (f32, f32) {
        self.rt.find(&strata_files::fs::entry::key(&self.dir.join(name))).unwrap_or_else(|| panic!("“{name}” is not on screen"))
    }

    fn sees(&self, name: &str) -> bool {
        self.rt.find(&strata_files::fs::entry::key(&self.dir.join(name))).is_some()
    }

    fn click(&mut self, (x, y): (f32, f32)) {
        self.rt.pointer_move(x, y);
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.settle();
    }

    fn click_with(&mut self, at: (f32, f32), mods: Mods) {
        self.rt.physical_input(PhysicalInput::Modifiers(mods));
        self.click(at);
        self.rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
    }

    fn double(&mut self, at: (f32, f32)) {
        for _ in 0..2 {
            self.rt.pointer_down(at.0, at.1);
            self.rt.pointer_up(at.0, at.1);
            self.rt.frame(0.02);
        }
        self.settle();
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.rt.pointer_move(from.0, from.1);
        self.rt.pointer_down(from.0, from.1);
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            self.rt.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.rt.frame(0.016);
        }
        self.rt.pointer_up(to.0, to.1);
        self.settle();
    }

    fn press(&mut self, key: Key, mods: Mods) {
        self.rt.key(KeyEvent { key, mods });
        self.settle();
    }

    fn key(&mut self, key: Key) {
        self.press(key, Mods::default());
    }

    fn ctrl(&mut self, c: char) {
        self.press(Key::Command(c), Mods { cmd: true, ..Mods::default() });
    }

    fn types(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Text(c.to_string()));
        }
    }

    fn named(&mut self, key: &str) {
        let at = self.rt.find(key).unwrap_or_else(|| panic!("“{key}” is not on screen"));
        self.click(at);
    }

    fn selected(&self) -> Vec<String> {
        let mut v: Vec<String> = self.rt.state.pane().selected.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    fn here(&self) -> &Path {
        self.rt.state.pane().loc.dir().unwrap()
    }
}

#[test]
fn a_click_selects_and_a_double_click_opens() {
    let mut s = stage(&["Alpha/inside.txt", "one.txt", "two.txt"]);
    let at = s.row("one.txt");
    s.click(at);
    assert_eq!(s.selected(), ["one.txt"]);
    let at = s.row("Alpha");
    s.double(at);
    assert_eq!(s.here(), s.dir.join("Alpha"));
    assert!(s.sees("Alpha/inside.txt"));
    // And back again, with the folder that was left selected.
    s.press(Key::Left, Mods { alt: true, ..Mods::default() });
    assert_eq!(s.here(), s.dir);
    assert_eq!(s.selected(), ["Alpha"]);
}

#[test]
fn ctrl_and_shift_clicks_build_a_selection() {
    let mut s = stage(&["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]);
    let at = s.row("a.txt");
    s.click(at);
    let at = s.row("c.txt");
    s.click_with(at, Mods { cmd: true, ..Mods::default() });
    assert_eq!(s.selected(), ["a.txt", "c.txt"]);
    let at = s.row("e.txt");
    s.click_with(at, Mods { shift: true, ..Mods::default() });
    assert_eq!(s.selected(), ["c.txt", "d.txt", "e.txt"]);
    // The bar for several items doesn't cover the rows beside it.
    assert!(s.rt.find("actions").is_some());
    let at = s.row("b.txt");
    s.click(at);
    assert_eq!(s.selected(), ["b.txt"]);
}

#[test]
fn arrows_move_and_enter_opens() {
    let mut s = stage(&["Alpha/", "Beta/", "one.txt"]);
    s.key(Key::Down);
    assert_eq!(s.selected(), ["Alpha"]);
    s.press(Key::Down, Mods { shift: true, ..Mods::default() });
    assert_eq!(s.selected(), ["Alpha", "Beta"]);
    s.key(Key::Down);
    assert_eq!(s.selected(), ["one.txt"]);
    s.key(Key::Home);
    s.key(Key::Enter);
    assert_eq!(s.here(), s.dir.join("Alpha"));
    s.key(Key::Backspace);
    assert_eq!(s.here(), s.dir);
}

#[test]
fn the_cursor_stays_on_screen() {
    let names: Vec<String> = (0..80).map(|i| format!("file-{i:02}.txt")).collect();
    let mut s = stage(&names.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(!s.sees("file-79.txt"));
    s.key(Key::End);
    assert_eq!(s.selected(), ["file-79.txt"]);
    let (_, y) = s.row("file-79.txt");
    assert!(y > 100.0 && y < 690.0, "{y}");
    s.key(Key::Home);
    let (_, y) = s.row("file-00.txt");
    assert!(y > 100.0 && y < 690.0, "{y}");
}

#[test]
fn renaming_in_place() {
    let mut s = stage(&["draft.txt", "other.txt"]);
    let at = s.row("draft.txt");
    s.click(at);
    s.key(Key::Function(2));
    assert!(s.rt.find("rename").is_some());
    // The name is selected without its extension, so typing replaces just the name.
    s.types("final");
    s.key(Key::Enter);
    assert!(s.dir.join("final.txt").exists() && !s.dir.join("draft.txt").exists());
    assert_eq!(s.selected(), ["final.txt"]);
    assert!(s.rt.find("rename").is_none());
    s.ctrl('z');
    assert!(s.dir.join("draft.txt").exists(), "undo puts the name back");
    // Escape leaves the name alone.
    let at = s.row("draft.txt");
    s.click(at);
    s.key(Key::Function(2));
    s.types("nope");
    s.key(Key::Escape);
    assert!(s.dir.join("draft.txt").exists() && s.rt.find("rename").is_none());
    // A taken name is refused.
    s.key(Key::Function(2));
    s.types("other");
    s.key(Key::Enter);
    assert!(s.dir.join("draft.txt").exists());
}

#[test]
fn typing_searches_and_escape_returns() {
    let mut s = stage(&["Reports/march notes.txt", "april.txt", "march.txt"]);
    s.types("march");
    assert!(s.rt.find("search-box").is_some());
    assert_eq!(s.rt.state.pane().search.as_ref().unwrap().edit.text, "march");
    let found: Vec<_> = s.rt.state.pane().shown.iter().map(|i| s.rt.state.pane().all[*i as usize].name.clone()).collect();
    assert_eq!(found, ["march.txt", "march notes.txt"], "nearest first");
    assert!(s.sees("march.txt") && s.sees("Reports/march notes.txt") && !s.sees("april.txt"));
    s.key(Key::Down);
    assert_eq!(s.selected().len(), 1);
    s.key(Key::Escape);
    assert!(s.rt.find("search-box").is_none(), "one Escape closes the search");
    assert!(s.sees("april.txt"));
}

#[test]
fn copy_paste_and_cut() {
    let mut s = stage(&["Box/", "a.txt", "b.txt"]);
    let at = s.row("a.txt");
    s.click(at);
    s.ctrl('c');
    s.ctrl('v');
    assert_eq!(std::fs::read_dir(&s.dir).unwrap().count(), 4, "a copy beside the original");
    let at = s.row("b.txt");
    s.click(at);
    s.ctrl('x');
    let at = s.row("Box");
    s.double(at);
    s.ctrl('v');
    assert!(s.dir.join("Box/b.txt").exists() && !s.dir.join("b.txt").exists());
    s.ctrl('z');
    assert!(!s.dir.join("Box/b.txt").exists() && s.dir.join("b.txt").exists());
}

#[test]
fn deleting_goes_to_the_trash_and_comes_back() {
    let mut s = stage(&["keep.txt", "old.txt"]);
    let at = s.row("old.txt");
    s.click(at);
    s.key(Key::Delete);
    assert!(!s.dir.join("old.txt").exists() && !s.sees("old.txt"));
    assert!(s.rt.find("undo").is_some(), "the message offers to undo");
    s.named("undo");
    assert_eq!(std::fs::read_to_string(s.dir.join("old.txt")).unwrap(), "this is old.txt\n");
    // For good, after a question.
    let at = s.row("old.txt");
    s.click(at);
    s.press(Key::Delete, Mods { shift: true, ..Mods::default() });
    assert!(matches!(s.rt.state.dialog, Some(Dialog::Confirm(_))) && s.dir.join("old.txt").exists());
    s.key(Key::Enter);
    assert!(!s.dir.join("old.txt").exists());
}

#[test]
fn the_neighbour_is_selected_after_deleting() {
    let mut s = stage(&["a report.txt", "b report.txt", "c report.txt", "d other.txt"]);
    let at = s.row("b report.txt");
    s.click(at);
    s.key(Key::Delete);
    assert_eq!(s.selected(), ["c report.txt"]);
    s.press(Key::Down, Mods { shift: true, ..Mods::default() });
    s.key(Key::Delete);
    assert_eq!(s.selected(), ["a report.txt"]);
}

#[test]
fn new_folder_from_the_keyboard() {
    let mut s = stage(&["a.txt"]);
    s.press(Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() });
    assert!(matches!(s.rt.state.dialog, Some(Dialog::Name(_))));
    s.types("Plans");
    s.key(Key::Enter);
    assert!(s.dir.join("Plans").is_dir());
    assert_eq!(s.selected(), ["Plans"]);
    assert!(s.rt.state.dialog.is_none());
}

#[test]
fn dragging_onto_a_folder_moves() {
    let mut s = stage(&["Box/", "a.txt", "b.txt"]);
    let (from, to) = (s.row("a.txt"), s.row("Box"));
    s.drag(from, to);
    assert!(s.dir.join("Box/a.txt").exists() && !s.dir.join("a.txt").exists());
}

#[test]
fn dragging_into_an_empty_folder_moves() {
    let mut s = stage(&["Alpha/", "a.txt"]);
    s.key(Key::Function(3));
    let at = s.row("Alpha");
    s.double(at);
    // The side with the file is whichever isn't showing the empty folder.
    let from = s.row("a.txt");
    let to = if from.0 > 680.0 { 400.0 } else { 900.0 };
    s.drag(from, (to, 500.0));
    assert!(s.dir.join("Alpha/a.txt").exists());
}

#[test]
fn tabs_move_by_dragging() {
    let mut s = stage(&["Alpha/", "a.txt"]);
    s.ctrl('t');
    s.ctrl('t');
    let ids: Vec<u32> = s.rt.state.tabs.iter().map(|t| t.id).collect();
    let at = |s: &Stage, id: u32| s.rt.find(&format!("tab-{id}")).unwrap();
    let (from, to) = (at(&s, ids[0]), at(&s, ids[2]));
    s.drag(from, to);
    assert_eq!(s.rt.state.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [ids[1], ids[2], ids[0]]);
    // The tab in front stays in front, and a plain click still shows a tab.
    assert_eq!(s.rt.state.tab().id, ids[2]);
    let first = at(&s, ids[1]);
    s.click(first);
    assert_eq!(s.rt.state.tab().id, ids[1]);
}

#[test]
fn bookmarks_move_by_dragging() {
    let mut s = stage(&["One/", "Two/", "Three/"]);
    for d in ["One", "Two", "Three"] {
        strata_files::fs::places::add_bookmark(&s.dir.join(d)).unwrap();
    }
    s.rt.state.places_changed(Ok(()));
    s.settle();
    let at = |s: &Stage, d: &str| s.rt.find(&format!("bookmark-{}", s.dir.join(d).display())).unwrap();
    let (from, to) = (at(&s, "Three"), at(&s, "One"));
    s.drag(from, to);
    let kept: Vec<String> = strata_files::fs::places::bookmarks().iter().filter(|b| b.path.starts_with(&s.dir)).map(|b| b.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(kept, ["Three", "One", "Two"]);
    // Letting go doesn't open it.
    assert_eq!(s.rt.state.pane().loc, Location::Dir(s.dir.clone()));
}

#[test]
fn a_rubber_band_selects_what_it_touches() {
    let mut s = stage(&["a.txt", "b.txt", "c.txt", "d.txt"]);
    let (_, last) = s.row("d.txt");
    let (_, second) = s.row("b.txt");
    s.drag((700.0, last + 60.0), (500.0, second));
    assert_eq!(s.selected(), ["b.txt", "c.txt", "d.txt"]);
    // A press on empty space lets go of everything.
    s.click((700.0, last + 60.0));
    assert!(s.selected().is_empty());
}

#[test]
fn the_grid_does_the_same() {
    let mut s = stage(&["Alpha/", "a.txt", "b.txt", "c.txt"]);
    s.press(Key::Command('2'), Mods { cmd: true, ..Mods::default() });
    assert!(s.rt.state.pane().look.grid);
    s.key(Key::Right);
    s.key(Key::Right);
    assert_eq!(s.selected(), ["a.txt"]);
    let (x, y) = s.row("c.txt");
    s.click((x, y));
    assert_eq!(s.selected(), ["c.txt"]);
    let first = s.row("a.txt");
    s.drag((first.0 - 40.0, y + 200.0), (x + 10.0, y));
    assert_eq!(s.selected(), ["a.txt", "b.txt", "c.txt"]);
    s.press(Key::Command('1'), Mods { cmd: true, ..Mods::default() });
}

#[test]
fn menus_open_and_act() {
    let mut s = stage(&["Alpha/", "a.txt"]);
    let (x, y) = s.row("a.txt");
    s.rt.secondary_down(x, y);
    s.rt.secondary_up(x, y);
    s.settle();
    assert!(s.rt.state.menu.is_some());
    assert_eq!(s.selected(), ["a.txt"]);
    s.rt.click_by_role("menuitem", "Duplicate");
    s.settle();
    assert_eq!(std::fs::read_dir(&s.dir).unwrap().count(), 3);
    assert!(s.rt.state.menu.is_none());
    // Escape closes a menu without touching the selection.
    s.rt.secondary_down(700.0, 600.0);
    s.rt.secondary_up(700.0, 600.0);
    s.settle();
    assert!(s.rt.state.menu.is_some());
    s.key(Key::Escape);
    assert!(s.rt.state.menu.is_none());
}

#[test]
fn the_palette_runs_commands_and_finds_folders() {
    let mut s = stage(&["Alpha/", "a.txt"]);
    s.ctrl('k');
    assert!(matches!(s.rt.state.dialog, Some(Dialog::Palette(_))));
    s.types("hidden");
    s.key(Key::Enter);
    assert!(s.rt.state.dialog.is_none());
    assert!(s.rt.state.prefs.hidden);
    s.ctrl('k');
    s.types("pictures");
    s.key(Key::Enter);
    assert_eq!(s.here(), home().join("Pictures"));
}

#[test]
fn an_address_can_be_typed() {
    let mut s = stage(&["Alpha/deep/x.txt"]);
    s.ctrl('l');
    assert!(s.rt.find("address").is_some());
    let to = s.dir.join("Alpha/deep");
    s.ctrl('a');
    s.types(to.to_str().unwrap());
    s.key(Key::Enter);
    assert_eq!(s.here(), to);
    assert!(s.rt.find("address").is_none());
    // Clicking a suggestion goes there, although it takes the keyboard from the field.
    s.ctrl('l');
    s.ctrl('a');
    let text = format!("{}/", s.dir.display());
    s.types(&text);
    s.named("hint-0");
    assert_eq!(s.here(), s.dir.join("Alpha"));
    assert!(s.rt.state.location.is_none());
}

#[test]
fn tabs_and_panes() {
    let mut s = stage(&["Alpha/x.txt", "a.txt"]);
    s.ctrl('t');
    assert_eq!(s.rt.state.tabs.len(), 2);
    s.ctrl('w');
    assert_eq!(s.rt.state.tabs.len(), 1);
    s.key(Key::Function(3));
    assert_eq!(s.rt.state.tab().panes.len(), 2);
    let first = s.rt.state.tab().panes[0].id;
    // Drop a file from one side onto the empty space of the other.
    let at = s.row("Alpha");
    s.double(at);
    assert!(s.rt.state.tab().panes.iter().any(|p| p.loc.dir() == Some(&s.dir.join("Alpha"))));
    assert!(s.rt.state.tab().panes.iter().any(|p| p.id == first));
}

#[test]
fn quick_look_follows_the_arrows() {
    let mut s = stage(&["a.txt", "b.txt"]);
    let at = s.row("a.txt");
    s.click(at);
    s.key(Key::Text(" ".into()));
    assert!(matches!(s.rt.state.dialog, Some(Dialog::QuickLook)));
    s.key(Key::Down);
    assert_eq!(s.selected(), ["b.txt"]);
    s.key(Key::Text(" ".into()));
    assert!(s.rt.state.dialog.is_none());
}

#[test]
fn every_button_can_be_reached_with_the_keyboard() {
    let mut s = stage(&["Alpha/", "a.txt"]);
    let mut unreachable = Vec::new();
    let mut look = |s: &Stage, when: &str| {
        for e in s.rt.elements() {
            // Bars that only bring their pane forward, which F6 does.
            if e.path.ends_with("/titles") || e.path.ends_with("/pane-head") {
                continue;
            }
            if matches!(e.role, "button" | "checkbox" | "switch") && !e.focusable && !e.disabled && !e.inert {
                unreachable.push(format!("{when}: {}", e.path));
            }
            if e.role == "button" && e.accessible_name.as_deref().unwrap_or("").is_empty() {
                unreachable.push(format!("{when}: no name for {}", e.path));
            }
        }
    };
    look(&s, "window");
    let at = s.row("a.txt");
    s.click(at);
    s.key(Key::Delete);
    look(&s, "message");
    s.named("undo");
    for (key, mods, when) in [
        (Key::Command(','), Mods { cmd: true, ..Mods::default() }, "preferences"),
        (Key::Command('i'), Mods { cmd: true, ..Mods::default() }, "properties"),
        (Key::Command('n'), Mods { cmd: true, shift: true, ..Mods::default() }, "new folder"),
        (Key::Function(3), Mods::default(), "panes"),
        (Key::Function(9), Mods::default(), "without a sidebar"),
    ] {
        s.press(key, mods);
        look(&s, when);
        s.key(Key::Escape);
    }
    assert!(unreachable.is_empty(), "{}", unreachable.join("\n"));
}

#[test]
fn changes_during_a_refresh_are_shown_too() {
    let mut s = stage(&["a.txt"]);
    let dirs = std::collections::HashSet::from([s.dir.clone()]);
    // Each is reported while the listing for the one before may still be on its way.
    for name in ["b.txt", "c.txt", "d.txt"] {
        std::fs::write(s.dir.join(name), "x").unwrap();
        s.rt.state.changed(&dirs);
    }
    s.settle();
    assert!(["a.txt", "b.txt", "c.txt", "d.txt"].iter().all(|n| s.sees(n)));
    std::fs::remove_file(s.dir.join("b.txt")).unwrap();
    s.rt.state.changed(&dirs);
    s.settle();
    assert!(!s.sees("b.txt") && s.sees("d.txt"));
}

#[test]
fn losing_count_of_the_changes_looks_everywhere() {
    let mut s = stage(&["a.txt"]);
    std::fs::write(s.dir.join("b.txt"), "x").unwrap();
    s.rt.state.changed(&std::collections::HashSet::from([PathBuf::new()]));
    s.settle();
    assert!(s.sees("b.txt"));
}

#[test]
fn folders_stay_sorted_by_what_they_hold() {
    let mut s = stage(&["a/1", "a/2", "a/3", "b/1", "c/1", "c/2"]);
    s.rt.state.sort_by(SortBy::Size);
    s.settle();
    let order = |s: &Stage| (0..3).filter_map(|i| s.rt.state.pane().at(i)).map(|e| e.name.as_str()).collect::<String>();
    assert_eq!(order(&s), "acb");
    // Something else changes, and the folders keep their places.
    std::fs::write(s.dir.join("new.txt"), "x").unwrap();
    s.rt.state.changed(&[s.dir.clone()].into());
    s.settle();
    assert!(s.sees("new.txt"));
    assert_eq!(order(&s), "acb");
}

#[test]
fn only_what_was_cut_last_is_faded() {
    let names: Vec<String> = (0..12).map(|i| format!("{i}.txt")).collect();
    let mut s = stage(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let faded = |s: &Stage| names.iter().filter(|n| s.rt.state.is_cut(&s.dir.join(n))).count();
    s.ctrl('a');
    s.ctrl('x');
    assert_eq!(faded(&s), 12);
    let at = s.row("3.txt");
    s.click(at);
    s.ctrl('x');
    assert_eq!(faded(&s), 1);
    s.ctrl('c');
    assert_eq!(faded(&s), 0);
}
