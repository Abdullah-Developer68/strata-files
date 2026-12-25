//! What this program remembers: stars, tags and preferences, as plain text files.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Writes a file whole or not at all.
pub fn write_atomic(path: &Path, body: &str) -> io::Result<()> {
    // Follows a link, so a dotfiles setup keeps its links.
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let dir = real.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let tmp = dir.join(format!(".{}.{}.tmp", super::display_name(&real), std::process::id()));
    let written = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
        if let Ok(m) = real.metadata() {
            f.set_permissions(m.permissions())?;
        }
        fs::rename(&tmp, &real)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

fn dir() -> PathBuf {
    super::config_home().join("strata-files")
}

/// The tag colours, in the order the interface shows them.
pub const TAGS: [&str; 7] = ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Teal"];

/// Starred items and tags, by path.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub stars: BTreeMap<PathBuf, i64>,
    /// Bits of [`TAGS`].
    pub tags: HashMap<PathBuf, u8>,
}

impl Marks {
    pub fn load() -> Marks {
        Marks::parse(&fs::read_to_string(dir().join("marks")).unwrap_or_default())
    }

    fn parse(text: &str) -> Marks {
        let mut m = Marks::default();
        for line in text.lines() {
            let mut f = line.splitn(3, ' ');
            let (Some(kind), Some(n), Some(uri)) = (f.next(), f.next(), f.next()) else { continue };
            let Some(path) = super::uri_to_path(uri) else { continue };
            match kind {
                "star" => {
                    m.stars.insert(path, n.parse().unwrap_or(0));
                }
                "tags" => {
                    m.tags.insert(path, n.parse().unwrap_or(0));
                }
                _ => {}
            }
        }
        m
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for (p, at) in &self.stars {
            out += &format!("star {at} {}\n", super::path_to_uri(p));
        }
        for (p, bits) in self.tags.iter().filter(|(_, b)| **b != 0).collect::<BTreeMap<_, _>>() {
            out += &format!("tags {bits} {}\n", super::path_to_uri(p));
        }
        out
    }

    pub fn save(&self) -> io::Result<()> {
        fs::create_dir_all(dir())?;
        write_atomic(&dir().join("marks"), &self.text())
    }

    pub fn tags_of(&self, p: &Path) -> u8 {
        self.tags.get(p).copied().unwrap_or(0)
    }

    /// Follows an item that moved, and everything marked inside it.
    pub fn moved(&mut self, from: &Path, to: &Path) -> bool {
        let new = |p: &Path| match p.strip_prefix(from) {
            Ok(rest) if rest.as_os_str().is_empty() => Some(to.to_path_buf()),
            Ok(rest) => Some(to.join(rest)),
            Err(_) => None,
        };
        let stars: Vec<_> = self.stars.keys().filter_map(|p| Some((p.clone(), new(p)?))).collect();
        let tags: Vec<_> = self.tags.keys().filter_map(|p| Some((p.clone(), new(p)?))).collect();
        let any = !stars.is_empty() || !tags.is_empty();
        for (a, b) in stars {
            if let Some(v) = self.stars.remove(&a) {
                self.stars.insert(b, v);
            }
        }
        for (a, b) in tags {
            if let Some(v) = self.tags.remove(&a) {
                self.tags.insert(b, v);
            }
        }
        any
    }

    pub fn tagged(&self, bit: usize) -> BTreeSet<PathBuf> {
        self.tags.iter().filter(|(_, b)| *b >> bit & 1 == 1).map(|(p, _)| p.clone()).collect()
    }
}

/// Preferences as `key = value` lines, so unknown keys from another version survive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store(BTreeMap<String, String>);

impl Store {
    pub fn load() -> Store {
        Store::parse(&fs::read_to_string(dir().join("preferences")).unwrap_or_default())
    }

    fn parse(text: &str) -> Store {
        Store(text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).collect())
    }

    pub fn save(&self) -> io::Result<()> {
        fs::create_dir_all(dir())?;
        write_atomic(&dir().join("preferences"), &self.0.iter().map(|(k, v)| format!("{k} = {v}\n")).collect::<String>())
    }

    pub fn text(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(String::as_str)
    }

    pub fn flag(&self, k: &str, default: bool) -> bool {
        self.text(k).map_or(default, |v| v == "true")
    }

    pub fn number(&self, k: &str, default: f32) -> f32 {
        self.text(k).and_then(|v| v.parse().ok()).filter(|v: &f32| v.is_finite()).unwrap_or(default)
    }

    pub fn set(&mut self, k: &str, v: impl ToString) {
        self.0.insert(k.to_owned(), v.to_string().replace('\n', " "));
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    #[test]
    fn marks_round_trip_and_follow_moves() {
        let mut m = Marks::default();
        m.stars.insert("/a/b c".into(), 5);
        m.tags.insert("/a/b c/deep".into(), 0b101);
        let back = Marks::parse(&m.text());
        assert_eq!(m, back);
        assert!(m.moved(Path::new("/a/b c"), Path::new("/z")));
        assert_eq!(m.stars.get(Path::new("/z")), Some(&5));
        assert_eq!(m.tags_of(Path::new("/z/deep")), 0b101);
        assert_eq!(m.tagged(2).len(), 1);
        assert!(!m.moved(Path::new("/nothing"), Path::new("/q")));
    }

    #[test]
    fn atomic_writes_replace_and_keep_links() {
        let t = Temp::new();
        let real = t.file("real", "old");
        let link = t.0.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "new").unwrap();
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(fs::read_dir(&t.0).unwrap().count(), 2);
    }

    #[test]
    fn preferences_keep_unknown_keys() {
        let mut s = Store::parse("theme = dark\nfuture = 1\n");
        s.set("zoom", 1.5);
        assert_eq!((s.text("future"), s.number("zoom", 1.0), s.flag("none", true)), (Some("1"), 1.5, true));
    }
}
