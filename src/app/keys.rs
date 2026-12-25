//! The keyboard, in two steps: commands that work wherever the keyboard is, then keys for the
//! files, which only arrive when no field wants them.

use rune::{Key, KeyEvent, Tx};

use super::Files;
use super::act::{self, Act};
use super::show::Dialog;

impl Files {
    /// Whether a text field over the files has the keyboard.
    pub fn typing(&self) -> bool {
        self.location.is_some() || self.renaming.is_some() || self.pane().search.as_ref().is_some_and(|s| s.edit.focused)
    }
}

/// Hears every key first. Returns whether it was used.
pub fn capture(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.menu.is_some() || !s.asks.is_empty() {
        return false;
    }
    if let Some(d) = &s.dialog {
        // Quick look and the palette close with the keys that opened them.
        let act = act::from_key(ev);
        let close = match d {
            Dialog::QuickLook => return quick_look_key(s, ev, tx),
            Dialog::Palette(_) => act == Some(Act::Palette),
            Dialog::Shortcuts(_) => act == Some(Act::Shortcuts),
            _ => false,
        };
        if close {
            s.close_dialog(tx);
        }
        return close;
    }
    let Some(act) = act::from_key(ev) else { return false };
    let anywhere = matches!(
        act,
        Act::Palette
            | Act::NewTab
            | Act::CloseTab
            | Act::ReopenTab
            | Act::NextTab
            | Act::PrevTab
            | Act::NewWindow
            | Act::Location
            | Act::Search
            | Act::SearchHome
            | Act::Preferences
            | Act::Shortcuts
            | Act::Sidebar
            | Act::Details
            | Act::Split
            | Act::OtherPane
            | Act::Hidden
            | Act::Reload
            | Act::NewFolder
            | Act::List
            | Act::Grid
            | Act::ZoomIn
            | Act::ZoomOut
            | Act::ZoomReset
            | Act::Theme
            | Act::Close
    );
    if anywhere && (s.renaming.is_none() || matches!(act, Act::Close)) {
        s.act(act, tx);
        return true;
    }
    // Ctrl+Tab and friends would move focus otherwise.
    false
}

fn quick_look_key(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Left | Key::Up => s.walk(-1, 0, false, false, tx),
        Key::Right | Key::Down => s.walk(1, 0, false, false, tx),
        Key::Enter => {
            s.close_dialog(tx);
            s.act(Act::Open, tx);
        }
        _ if act::from_key(ev) == Some(Act::QuickLook) => s.close_dialog(tx),
        _ => return false,
    }
    true
}

/// Keys nothing else wanted: moving through the files, commands, and typing to search.
pub fn rest(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.menu.is_some() || s.dialog.is_some() || !s.asks.is_empty() || s.location.is_some() || s.renaming.is_some() {
        return false;
    }
    if move_key(s, ev, tx) {
        return true;
    }
    if let Some(act) = act::from_key(ev) {
        if act == Act::Open && s.pane().cursor.is_none() && s.pane().selected.is_empty() {
            return false;
        }
        s.act(act, tx);
        return true;
    }
    match &ev.key {
        // From a list the menu key works on the selection, or on the folder.
        Key::ContextMenu => s.menu_from_keyboard(tx),
        Key::Function(10) if ev.mods.shift => s.menu_from_keyboard(tx),
        Key::Text(t) if !ev.mods.ctrl && !ev.mods.alt && !ev.mods.cmd && !t.trim().is_empty() => {
            // `/` and `~` start an address, as they would in a terminal; anything else a search.
            if t == "/" || t == "~" {
                s.edit_location(Some(t));
            } else {
                s.open_search(t);
                if let Some(search) = &mut s.pane_mut().search {
                    let end = search.edit.text.len();
                    search.edit.set_caret(end);
                }
            }
        }
        _ => return false,
    }
    true
}

/// Arrows, paging, Home, End and Escape. Also what the search field passes on.
pub fn move_key(s: &mut Files, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.alt {
        return false;
    }
    let (ctrl, shift) = (ev.mods.ctrl || ev.mods.cmd, ev.mods.shift);
    let grid = s.pane().look.grid;
    let page = 12;
    match &ev.key {
        Key::Up => s.walk(0, -1, ctrl, shift, tx),
        Key::Down => s.walk(0, 1, ctrl, shift, tx),
        Key::Left if grid => s.walk(-1, 0, ctrl, shift, tx),
        Key::Right if grid => s.walk(1, 0, ctrl, shift, tx),
        Key::PageUp if !ctrl => s.walk(0, if grid { -4 } else { -page }, false, shift, tx),
        Key::PageDown if !ctrl => s.walk(0, if grid { 4 } else { page }, false, shift, tx),
        Key::Home => s.jump(0, shift, tx),
        Key::End => s.jump(usize::MAX, shift, tx),
        Key::Escape => return s.escape(tx),
        _ => return false,
    }
    true
}

impl Files {
    /// Moves the cursor by steps. Ctrl moves without selecting, Shift extends.
    pub fn walk(&mut self, dx: i32, dy: i32, ctrl: bool, shift: bool, tx: &mut Tx) {
        let p = self.pane_mut();
        // A page past the edge of the grid stops at the edge.
        let mut to = p.step(dx, dy);
        if p.look.grid && dy.abs() > 1 {
            let mut n = dy;
            while n != 0 && to == p.cursor {
                n -= n.signum();
                to = p.step(dx, n);
            }
        }
        if let Some(to) = to {
            self.land(to, ctrl, shift, tx);
        }
    }

    fn jump(&mut self, to: usize, shift: bool, tx: &mut Tx) {
        let p = self.pane();
        let i = to.min(p.shown.len().saturating_sub(1));
        if let Some(e) = p.at(i) {
            let path = e.path.clone();
            self.land(path, false, shift, tx);
        }
    }

    fn land(&mut self, to: std::path::PathBuf, ctrl: bool, shift: bool, tx: &mut Tx) {
        let p = self.pane_mut();
        if ctrl && !shift {
            p.cursor = Some(to.clone());
        } else {
            p.select(&to, false, shift);
        }
        tx.scroll_into_view_in(format!("view-{}", p.id), to.to_string_lossy().into_owned());
    }

    /// Backs out of one thing at a time.
    fn escape(&mut self, tx: &mut Tx) -> bool {
        if self.pane().search.is_some() {
            self.close_search();
            tx.blur();
        } else if !self.pane().selected.is_empty() {
            self.pane_mut().clear_selection();
        } else if self.clip.as_ref().is_some_and(|(_, cut)| *cut) {
            self.set_clip(None);
        } else {
            return false;
        }
        true
    }
}
