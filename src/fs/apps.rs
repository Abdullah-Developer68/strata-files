//! Installed applications: which can open a type, which one does by default, and starting them.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use super::desktop;

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// `org.gnome.TextEditor.desktop`.
    pub id: String,
    pub name: String,
    pub icon: String,
    pub file: PathBuf,
}

struct Index {
    apps: HashMap<String, App>,
    by_mime: HashMap<String, Vec<String>>,
    /// When each folder of applications last changed, to notice installs and removals.
    stamp: Vec<Option<SystemTime>>,
}

/// The installed applications, read again once something is installed or removed.
fn index() -> Arc<Index> {
    static I: Mutex<Option<Arc<Index>>> = Mutex::new(None);
    let roots: Vec<PathBuf> = super::data_dirs().iter().map(|d| d.join("applications")).collect();
    let stamp: Vec<_> = roots.iter().map(|r| r.metadata().and_then(|m| m.modified()).ok()).collect();
    let mut held = I.lock().unwrap_or_else(|e| e.into_inner());
    match &*held {
        Some(ix) if ix.stamp == stamp => ix.clone(),
        _ => held.insert(Arc::new(read(&roots, stamp))).clone(),
    }
}

fn read(roots: &[PathBuf], stamp: Vec<Option<SystemTime>>) -> Index {
    let mut ix = Index { apps: HashMap::new(), by_mime: HashMap::new(), stamp };
    let mut hidden = HashSet::new();
    let mut unlisted = HashSet::new();
    for root in roots {
        let mut claims: HashMap<String, Vec<String>> = HashMap::new();
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&d) else { continue };
            for item in read.flatten() {
                let p = item.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if p.extension().is_none_or(|e| e != "desktop") {
                    continue;
                }
                let id = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('/', "-");
                // An earlier folder's entry, even a hidden one, stands for this id.
                if ix.apps.contains_key(&id) || hidden.contains(&id) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&p) else { continue };
                let keys = desktop::keys(&text, "Desktop Entry");
                let get = |k: &str| keys.get(k).copied();
                let is = |k: &str| get(k) == Some("true");
                let usable = !is("Hidden")
                    && get("Type") == Some("Application")
                    && get("TryExec").is_none_or(desktop::runnable)
                    && get("Exec").is_none_or(|e| e.split_whitespace().next().is_some_and(|p| desktop::runnable(p.trim_matches('"'))));
                if !usable {
                    hidden.insert(id);
                    continue;
                }
                for m in ids(get("MimeType")) {
                    claims.entry(m.to_owned()).or_default().push(id.clone());
                }
                let app = App {
                    name: desktop::localized(&keys, "Name").unwrap_or(&id).to_owned(),
                    icon: get("Icon").unwrap_or("").to_owned(),
                    file: p,
                    id: id.clone(),
                };
                if is("NoDisplay") {
                    unlisted.insert(id.clone());
                }
                ix.apps.insert(id, app);
            }
        }
        // The desktop's cache of the same claims is what every other program goes by.
        let cache = std::fs::read_to_string(root.join("mimeinfo.cache")).ok();
        let cache = cache.as_ref().map(|c| desktop::keys(c, "MIME Cache"));
        let mut claims: Vec<_> = claims.into_iter().collect();
        claims.sort();
        for (m, mut v) in claims {
            v.sort();
            if let Some(c) = &cache {
                v = ids(c.get(m.as_str()).copied()).filter(|id| v.iter().any(|x| x == id)).map(str::to_owned).collect();
            }
            ix.by_mime.entry(kin().aliases.get(&m).cloned().unwrap_or(m)).or_default().extend(v);
        }
    }
    for id in unlisted {
        // Kept for defaults (a hidden handler can still be a default), left out of lists.
        if let Some(a) = ix.apps.get_mut(&id) {
            a.name.push('\0');
        }
    }
    ix
}

/// The parts of a list in a desktop file.
fn ids<'a>(v: Option<&'a str>) -> impl Iterator<Item = &'a str> + use<'a> {
    v.unwrap_or("").split(';').map(str::trim).filter(|i| !i.is_empty())
}

fn shown(a: &App) -> bool {
    !a.name.ends_with('\0')
}

fn clean(a: &App) -> App {
    App { name: a.name.trim_end_matches('\0').to_owned(), ..a.clone() }
}

/// Every application a person would pick from, by name.
pub fn all() -> Vec<App> {
    let mut v: Vec<App> = index().apps.values().filter(|a| shown(a)).map(clean).collect();
    v.sort_by(|a, b| super::entry::natural(&a.name, &b.name));
    v
}

/// The files that say which application opens what, the ones that count most first: the
/// person's, then the system's, each with the current desktop's own ahead of the common one.
fn lists() -> Vec<String> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let config = std::env::var("XDG_CONFIG_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    let mut dirs = vec![super::config_home()];
    dirs.extend(config.split(':').map(PathBuf::from));
    let shared = super::data_dirs();
    dirs.extend(shared.iter().map(|d| d.join("applications")));
    let mut v = Vec::new();
    for d in dirs {
        v.extend(desktops.split(':').filter(|n| !n.is_empty()).map(|n| d.join(format!("{n}-mimeapps.list"))));
        v.push(d.join("mimeapps.list"));
    }
    v.extend(shared.iter().map(|d| d.join("applications/defaults.list")));
    v.iter().filter_map(|p| std::fs::read_to_string(p).ok()).collect()
}

/// What the system's table of types knows beyond their names.
struct Kin {
    /// Another name for a type, and the one everything uses.
    aliases: HashMap<String, String>,
    /// The types each type is also one of.
    parents: HashMap<String, Vec<String>>,
}

impl Kin {
    /// Every name a type goes by, from the one everything should use.
    fn names<'a>(&'a self, mime: &'a str) -> impl Iterator<Item = &'a str> {
        std::iter::once(mime).chain(self.aliases.iter().filter(move |(_, to)| *to == mime).map(|(a, _)| a.as_str()))
    }
}

fn kin() -> &'static Kin {
    static K: OnceLock<Kin> = OnceLock::new();
    K.get_or_init(|| {
        let mut k = Kin { aliases: HashMap::new(), parents: HashMap::new() };
        for d in super::data_dirs() {
            let read = |n: &str| std::fs::read_to_string(d.join("mime").join(n)).unwrap_or_default();
            for (a, b) in read("aliases").lines().filter_map(|l| l.split_once(' ')) {
                k.aliases.entry(a.to_owned()).or_insert_with(|| b.to_owned());
            }
            for (a, b) in read("subclasses").lines().filter_map(|l| l.split_once(' ')) {
                k.parents.entry(a.to_owned()).or_default().push(b.to_owned());
            }
        }
        k
    })
}

/// The type itself, then what it can also be opened as, closest first.
fn widen(mime: &str) -> Vec<&str> {
    let k = kin();
    let mut v = vec![k.aliases.get(mime).map_or(mime, String::as_str)];
    let mut i = 0;
    while i < v.len() {
        for p in k.parents.get(v[i]).into_iter().flatten() {
            let p = k.aliases.get(p).unwrap_or(p).as_str();
            if !v.contains(&p) && p != "application/octet-stream" {
                v.push(p);
            }
        }
        i += 1;
    }
    let text = v[0].starts_with("text/") || super::mime::category(mime) == super::mime::Cat::Code;
    if text && !v.contains(&"text/plain") {
        v.push("text/plain");
    }
    v
}

/// The application that opens this type. It can be one that's left out of menus.
pub fn default_for(mime: &str) -> Option<App> {
    let (ix, lists) = (index(), lists());
    widen(mime).into_iter().find_map(|m| picked(&ix, &lists, m).or_else(|| claimed(&ix, &lists, m).into_iter().next())).map(clean)
}

/// The default someone chose for exactly this type, or the desktop did.
fn picked<'a>(ix: &'a Index, lists: &[String], mime: &str) -> Option<&'a App> {
    let names: Vec<&str> = kin().names(mime).collect();
    lists.iter().flat_map(|l| listed(l, "Default Applications", &names)).find_map(|id| ix.apps.get(id))
}

/// Every application that says it opens exactly this type, or was made to.
fn claimed<'a>(ix: &'a Index, lists: &[String], mime: &str) -> Vec<&'a App> {
    let names: Vec<&str> = kin().names(mime).collect();
    let (mut ids, mut gone): (Vec<&str>, HashSet<&str>) = Default::default();
    for l in lists {
        ids.extend(listed(l, "Added Associations", &names).into_iter().filter(|id| !gone.contains(id)));
        gone.extend(listed(l, "Removed Associations", &names));
    }
    ids.extend(ix.by_mime.get(mime).into_iter().flatten().map(String::as_str).filter(|id| !gone.contains(id)));
    ids.into_iter().filter_map(|id| ix.apps.get(id)).collect()
}

fn listed<'a>(list: &'a str, group: &'static str, names: &[&str]) -> Vec<&'a str> {
    names.iter().flat_map(|n| ids(desktop::value(list, group, n))).collect()
}

/// The applications that say they open this type, the default first.
pub fn for_mime(mime: &str) -> Vec<App> {
    let (ix, lists) = (index(), lists());
    let mut out: Vec<App> = default_for(mime).into_iter().collect();
    for a in widen(mime).into_iter().flat_map(|m| claimed(&ix, &lists, m)).filter(|a| shown(a)) {
        if !out.iter().any(|o| o.id == a.id) {
            out.push(clean(a));
        }
    }
    out
}

/// Makes `app` the default for a type, through the desktop's own tool so every program agrees.
pub fn set_default(app: &App, mime: &str) -> io::Result<()> {
    let ok = Command::new("xdg-mime").args(["default", &app.id, mime]).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if ok.success() { Ok(()) } else { Err(io::Error::other("The default application couldn't be changed")) }
}

/// Starts a program that outlives this one, in `dir` when given.
fn detach(mut c: Command, dir: Option<&Path>) -> io::Result<()> {
    if let Some(d) = dir {
        c.current_dir(d);
    }
    use std::os::unix::process::CommandExt;
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn()?;
    // Reaped on its own thread, so nothing is left as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn launch(app: &App, files: &[PathBuf]) -> io::Result<()> {
    let mut c = Command::new("gio");
    c.arg("launch").arg(&app.file).args(files);
    detach(c, files.first().and_then(|f| f.parent()))
}

/// Opens each file with its default application, one start per application.
pub fn open(files: &[(PathBuf, &str)]) -> Result<(), String> {
    let mut batches: Vec<(App, Vec<PathBuf>)> = Vec::new();
    let mut without = Vec::new();
    for (path, mime) in files {
        match default_for(mime) {
            Some(app) => match batches.iter_mut().find(|(a, _)| a.id == app.id) {
                Some((_, v)) => v.push(path.clone()),
                None => batches.push((app, vec![path.clone()])),
            },
            None => without.push(super::display_name(path)),
        }
    }
    for (app, paths) in &batches {
        launch(app, paths).map_err(|e| format!("{} didn't start: {}", app.name, super::explain(&e)))?;
    }
    match without.first() {
        Some(n) => Err(format!("No application opens “{n}”")),
        None => Ok(()),
    }
}

/// Runs a program or script the user chose to run.
pub fn run(path: &Path) -> io::Result<()> {
    detach(Command::new(path), path.parent())
}

/// Opens the desktop's terminal in a folder.
pub fn terminal(dir: &Path) -> io::Result<()> {
    let picked = std::env::var("TERMINAL").ok().filter(|t| desktop::runnable(t));
    let known = ["x-terminal-emulator", "gnome-terminal", "kgx", "ghostty", "konsole", "xfce4-terminal", "alacritty", "kitty", "xterm"];
    let program = picked
        .or_else(|| known.into_iter().find(|t| desktop::runnable(t)).map(str::to_owned))
        .ok_or_else(|| io::Error::other("No terminal is installed"))?;
    let mut c = Command::new(&program);
    if program.ends_with("gnome-terminal") {
        c.arg(format!("--working-directory={}", dir.display()));
    }
    detach(c, Some(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The desktop's own answer, for every type this machine knows. Run by hand: it needs `gio`
    /// and depends on what's installed.
    #[test]
    #[ignore]
    fn defaults_agree_with_the_desktop() {
        let (ix, mut wrong) = (index(), Vec::new());
        let mut types: Vec<&String> = ix.by_mime.keys().filter(|m| m.contains('/') && !m.starts_with("x-scheme")).collect();
        types.sort();
        for m in &types {
            let out = Command::new("gio").args(["mime", m]).env("LC_ALL", "C").output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            let theirs = text.lines().next().filter(|l| l.starts_with("Default")).and_then(|l| l.rsplit(' ').next()).map(str::to_owned);
            let ours = default_for(m).map(|a| a.id);
            if ours != theirs {
                wrong.push(format!("{m}: {ours:?}, not {theirs:?}"));
            }
        }
        assert!(wrong.is_empty(), "{} of {}\n{}", wrong.len(), types.len(), wrong.join("\n"));
    }

    #[test]
    fn code_can_open_as_text() {
        assert_eq!(widen("text/rust"), ["text/rust", "text/plain"]);
        assert_eq!(widen("image/png"), ["image/png"]);
    }
}
