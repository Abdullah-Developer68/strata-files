//! Every command, in one table: the menus, the command palette, the keyboard and the shortcuts
//! window all read it, so they can't disagree.

use rune::{Icon, Key, KeyEvent};

use crate::ui::icons as ic;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Act {
    Open,
    OpenTab,
    OpenWindow,
    OpenWith,
    QuickLook,
    Cut,
    Copy,
    Paste,
    PasteLink,
    Duplicate,
    CopyPath,
    CopyName,
    MoveTo,
    CopyTo,
    Rename,
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    Compress,
    Extract,
    ExtractTo,
    Star,
    Properties,
    Checksums,
    Undo,
    Redo,
    NewFolder,
    NewFolderWith,
    NewFile,
    SelectAll,
    SelectNone,
    Invert,
    SelectPattern,
    Back,
    Forward,
    Up,
    Home,
    Location,
    Reload,
    Bookmark,
    Terminal,
    Usage,
    Search,
    SearchHome,
    Palette,
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PrevTab,
    NewWindow,
    Split,
    OtherPane,
    List,
    Grid,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Hidden,
    Sidebar,
    Details,
    Theme,
    Connect,
    Preferences,
    Shortcuts,
    About,
    Close,
}

/// The headings of the shortcuts window and the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Files,
    Select,
    Go,
    View,
    Tabs,
    App,
}

impl Group {
    pub const ALL: [Group; 6] = [Group::Files, Group::Select, Group::Go, Group::View, Group::Tabs, Group::App];

    pub fn label(self) -> &'static str {
        match self {
            Group::Files => "Files",
            Group::Select => "Selection",
            Group::Go => "Go",
            Group::View => "View",
            Group::Tabs => "Tabs and panes",
            Group::App => "Application",
        }
    }
}

pub struct Spec {
    pub act: Act,
    pub label: &'static str,
    pub icon: &'static Icon,
    /// The first is shown in menus; the rest also work.
    pub keys: &'static [&'static str],
    pub group: Group,
}

const fn s(act: Act, label: &'static str, icon: &'static Icon, keys: &'static [&'static str], group: Group) -> Spec {
    Spec { act, label, icon, keys, group }
}

pub static ALL: &[Spec] = &[
    s(Act::Open, "Open", &ic::OPEN, &["Enter", "Alt+Down", "Ctrl+O"], Group::Files),
    s(Act::OpenTab, "Open in new tab", &ic::PLUS, &["Ctrl+Enter"], Group::Files),
    s(Act::OpenWindow, "Open in new window", &ic::PANEL, &["Shift+Enter"], Group::Files),
    s(Act::OpenWith, "Open with…", &ic::APP, &[], Group::Files),
    s(Act::QuickLook, "Quick look", &ic::EYE, &["Space"], Group::Files),
    s(Act::Cut, "Cut", &ic::CUT, &["Ctrl+X"], Group::Files),
    s(Act::Copy, "Copy", &ic::COPY, &["Ctrl+C"], Group::Files),
    s(Act::Paste, "Paste", &ic::PASTE, &["Ctrl+V"], Group::Files),
    s(Act::PasteLink, "Paste as link", &ic::LINK, &["Ctrl+M"], Group::Files),
    s(Act::Duplicate, "Duplicate", &ic::COPY, &["Ctrl+Shift+U"], Group::Files),
    s(Act::CopyPath, "Copy path", &ic::LINK, &["Ctrl+Shift+C"], Group::Files),
    s(Act::CopyName, "Copy name", &ic::TEXT, &[], Group::Files),
    s(Act::MoveTo, "Move to…", &ic::ARROW_RIGHT, &["Ctrl+Shift+M"], Group::Files),
    s(Act::CopyTo, "Copy to…", &ic::COPY, &["Ctrl+Shift+Y"], Group::Files),
    s(Act::Rename, "Rename…", &ic::PENCIL, &["F2"], Group::Files),
    s(Act::Trash, "Move to trash", &ic::TRASH, &["Delete"], Group::Files),
    s(Act::Delete, "Delete permanently…", &ic::TRASH, &["Shift+Delete"], Group::Files),
    s(Act::Restore, "Restore from trash", &ic::UNDO, &[], Group::Files),
    s(Act::EmptyTrash, "Empty trash…", &ic::TRASH, &[], Group::Files),
    s(Act::Compress, "Compress…", &ic::ARCHIVE, &["Ctrl+Shift+A"], Group::Files),
    s(Act::Extract, "Extract here", &ic::EXTRACT, &["Ctrl+Shift+E"], Group::Files),
    s(Act::ExtractTo, "Extract to…", &ic::EXTRACT, &[], Group::Files),
    s(Act::Star, "Star", &ic::STAR, &["Ctrl+Shift+S"], Group::Files),
    s(Act::Properties, "Properties", &ic::INFO, &["Ctrl+I", "Alt+Enter"], Group::Files),
    s(Act::Checksums, "Checksums", &ic::LOCK, &[], Group::Files),
    s(Act::Undo, "Undo", &ic::UNDO, &["Ctrl+Z"], Group::Files),
    s(Act::Redo, "Redo", &ic::REDO, &["Ctrl+Shift+Z", "Ctrl+Y"], Group::Files),
    s(Act::NewFolder, "New folder", &ic::FOLDER_PLUS, &["Ctrl+Shift+N"], Group::Files),
    s(Act::NewFolderWith, "New folder with selection", &ic::FOLDER_PLUS, &[], Group::Files),
    s(Act::NewFile, "New file…", &ic::FILE_PLUS, &["Ctrl+Alt+N"], Group::Files),
    s(Act::SelectAll, "Select all", &ic::CHECK, &["Ctrl+A"], Group::Select),
    s(Act::SelectNone, "Clear selection", &ic::X, &["Ctrl+Shift+Space"], Group::Select),
    s(Act::Invert, "Invert selection", &ic::REFRESH, &["Ctrl+Shift+I"], Group::Select),
    s(Act::SelectPattern, "Select items matching…", &ic::FILTER, &["Ctrl+S"], Group::Select),
    s(Act::Back, "Back", &ic::ARROW_LEFT, &["Alt+Left", "Backspace"], Group::Go),
    s(Act::Forward, "Forward", &ic::ARROW_RIGHT, &["Alt+Right"], Group::Go),
    s(Act::Up, "Parent folder", &ic::ARROW_UP, &["Alt+Up"], Group::Go),
    s(Act::Home, "Home", &ic::HOME, &["Alt+Home"], Group::Go),
    s(Act::Location, "Go to location…", &ic::FOLDER_OPEN, &["Ctrl+L"], Group::Go),
    s(Act::Reload, "Reload", &ic::REFRESH, &["F5", "Ctrl+R"], Group::Go),
    s(Act::Bookmark, "Bookmark this folder", &ic::PLUS, &["Ctrl+D"], Group::Go),
    s(Act::Terminal, "Open in terminal", &ic::TERMINAL, &["Ctrl+."], Group::Go),
    s(Act::Usage, "Show disk usage", &ic::DRIVE, &["Ctrl+U"], Group::Go),
    s(Act::Search, "Search this folder", &ic::SEARCH, &["Ctrl+F"], Group::Go),
    s(Act::SearchHome, "Search home", &ic::SEARCH, &["Ctrl+Shift+F"], Group::Go),
    s(Act::Connect, "Connect to server…", &ic::NETWORK, &[], Group::Go),
    s(Act::List, "List view", &ic::LIST, &["Ctrl+1"], Group::View),
    s(Act::Grid, "Grid view", &ic::GRID, &["Ctrl+2"], Group::View),
    s(Act::ZoomIn, "Zoom in", &ic::PLUS, &["Ctrl++", "Ctrl+="], Group::View),
    s(Act::ZoomOut, "Zoom out", &ic::MINUS, &["Ctrl+-"], Group::View),
    s(Act::ZoomReset, "Reset zoom", &ic::SEARCH, &["Ctrl+0"], Group::View),
    s(Act::Hidden, "Show hidden files", &ic::EYE, &["Ctrl+H"], Group::View),
    s(Act::Sidebar, "Show sidebar", &ic::SIDEBAR, &["F9", "Ctrl+B"], Group::View),
    s(Act::Details, "Show details", &ic::PANEL, &["F4", "Ctrl+Shift+D"], Group::View),
    s(Act::Theme, "Switch light and dark", &ic::MOON, &["Ctrl+Shift+L"], Group::View),
    s(Act::NewTab, "New tab", &ic::PLUS, &["Ctrl+T"], Group::Tabs),
    s(Act::CloseTab, "Close tab", &ic::X, &["Ctrl+W"], Group::Tabs),
    s(Act::ReopenTab, "Reopen closed tab", &ic::UNDO, &["Ctrl+Shift+T"], Group::Tabs),
    s(Act::NextTab, "Next tab", &ic::ARROW_RIGHT, &["Ctrl+Tab", "Ctrl+PageDown"], Group::Tabs),
    s(Act::PrevTab, "Previous tab", &ic::ARROW_LEFT, &["Ctrl+Shift+Tab", "Ctrl+PageUp"], Group::Tabs),
    s(Act::Split, "Split view", &ic::SPLIT, &["F3"], Group::Tabs),
    s(Act::OtherPane, "Go to other pane", &ic::SPLIT, &["F6"], Group::Tabs),
    s(Act::Palette, "Command menu", &ic::COMMAND, &["Ctrl+K", "Ctrl+Shift+P"], Group::App),
    s(Act::NewWindow, "New window", &ic::PANEL, &["Ctrl+N"], Group::App),
    s(Act::Preferences, "Preferences", &ic::GEAR, &["Ctrl+,"], Group::App),
    s(Act::Shortcuts, "Keyboard shortcuts", &ic::KEYBOARD, &["Ctrl+?", "Ctrl+/", "F1"], Group::App),
    s(Act::About, "About Strata Files", &ic::INFO, &[], Group::App),
    s(Act::Close, "Close window", &ic::X, &["Ctrl+Q"], Group::App),
];

pub fn spec(act: Act) -> &'static Spec {
    ALL.iter().find(|s| s.act == act).expect("every command is in the table")
}

/// The shortcut to show for a command, or nothing.
pub fn keys(act: Act) -> &'static str {
    spec(act).keys.first().copied().unwrap_or("")
}

/// The command a key press runs.
pub fn from_key(ev: &KeyEvent) -> Option<Act> {
    let pressed = chord(ev)?;
    ALL.iter().find(|s| s.keys.iter().any(|k| *k == pressed)).map(|s| s.act)
}

/// A key press written as the table writes it: `Ctrl+Shift+N`.
pub fn chord(ev: &KeyEvent) -> Option<String> {
    let ctrl = ev.mods.ctrl || ev.mods.cmd;
    let mut shift = ev.mods.shift;
    let key = match &ev.key {
        Key::Enter => "Enter".to_owned(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::Tab => "Tab".into(),
        Key::Function(n) => format!("F{n}"),
        Key::Command(c) => letter(*c, &mut shift),
        Key::Text(t) => {
            let mut chars = t.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            letter(c, &mut shift)
        }
        _ => return None,
    };
    let mut out = String::new();
    for (on, name) in [(ctrl, "Ctrl+"), (ev.mods.alt, "Alt+"), (shift, "Shift+")] {
        if on {
            out += name;
        }
    }
    Some(out + &key)
}

fn letter(c: char, shift: &mut bool) -> String {
    match c {
        ' ' => "Space".into(),
        c if c.is_alphabetic() => {
            *shift |= c.is_uppercase();
            c.to_uppercase().collect()
        }
        // A symbol already includes the Shift that typed it.
        c => {
            *shift = false;
            c.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn ev(key: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods }
    }

    #[test]
    fn shortcuts_are_unique() {
        let mut seen = std::collections::HashMap::new();
        for s in ALL {
            for k in s.keys {
                assert!(seen.insert(*k, s.label).is_none(), "{k} is on two commands");
            }
        }
    }

    #[test]
    fn keys_reach_their_commands() {
        let ctrl = Mods { cmd: true, ctrl: true, ..Mods::default() };
        assert_eq!(from_key(&ev(Key::Command('n'), Mods { shift: true, ..ctrl })), Some(Act::NewFolder));
        assert_eq!(from_key(&ev(Key::Command('+'), Mods { shift: true, ..ctrl })), Some(Act::ZoomIn));
        assert_eq!(from_key(&ev(Key::Delete, Mods { shift: true, ..Mods::default() })), Some(Act::Delete));
        assert_eq!(from_key(&ev(Key::Text(" ".into()), Mods::default())), Some(Act::QuickLook));
        assert_eq!(from_key(&ev(Key::Text("x".into()), Mods::default())), None);
        assert_eq!(from_key(&ev(Key::Function(2), Mods::default())), Some(Act::Rename));
    }
}
