//! What the program was asked to open.

use std::ffi::OsString;
use std::path::Path;

use crate::app::pane::Location;
use crate::fs;

/// The places named on the command line: paths, `file://` addresses, or nothing for home. A
/// file opens its folder.
pub fn places(args: &[OsString], cwd: Option<&Path>) -> Vec<Location> {
    let home = fs::home();
    let base = cwd.unwrap_or(&home);
    let mut out = Vec::new();
    for a in args {
        let text = a.to_string_lossy();
        if text.starts_with('-') || text.is_empty() {
            continue;
        }
        let loc = match text.trim_end_matches('/') {
            "trash:" => Location::Trash,
            "recent:" => Location::Recent,
            "starred:" => Location::Starred,
            _ => {
                let path = if text.starts_with("file:") { fs::uri_to_path(&text) } else { Some(base.join(a)) };
                let Some(path) = path else { continue };
                let path: std::path::PathBuf = path.canonicalize().unwrap_or(path);
                if path.is_dir() {
                    Location::Dir(path)
                } else if let Some(d) = path.parent().filter(|d| d.is_dir()) {
                    Location::Dir(d.to_path_buf())
                } else {
                    continue;
                }
            }
        };
        if !out.contains(&loc) {
            out.push(loc);
        }
    }
    if out.is_empty() {
        out.push(Location::Dir(home));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::testing::Temp;

    #[test]
    fn arguments_become_places() {
        let t = Temp::new();
        let d = t.dir("a b").canonicalize().unwrap();
        let f = t.file("a b/x.txt", "");
        let at = |v: &[&str]| places(&v.iter().map(OsString::from).collect::<Vec<_>>(), Some(&t.0));
        assert_eq!(at(&["a b"]), [Location::Dir(d.clone())]);
        assert_eq!(at(&[&fs::path_to_uri(&f), "a b"]), [Location::Dir(d)], "a file opens its folder, once");
        assert_eq!(at(&["trash:///"]), [Location::Trash]);
        assert_eq!(at(&["--flag", "/no/such/place/at/all"]), [Location::Dir(fs::home())]);
    }
}
