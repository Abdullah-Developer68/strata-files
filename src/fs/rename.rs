//! New names for many files at once: a template with numbers and dates, or find and replace.

use std::path::{Path, PathBuf};

use super::entry::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Keep,
    Lower,
    Upper,
    Title,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    /// `[name]`, `[n]`, `[nn]`, `[nnn]`, `[date]` and `[ext]` stand for each file's own.
    Template { pattern: String, start: u32 },
    Replace { find: String, with: String },
    Case(Case),
}

/// The new name of each entry, keeping its extension.
pub fn preview(entries: &[&Entry], rule: &Rule) -> Vec<String> {
    entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let (stem, ext) = if e.is_dir { (e.name.as_str(), "") } else { super::split_ext(&e.name) };
            match rule {
                Rule::Template { pattern, start } => {
                    let n = *start as usize + i;
                    let l = rune::LocalTime::at(e.modified * 1000);
                    let has_ext = pattern.contains("[ext]");
                    let body = pattern
                        .replace("[name]", stem)
                        .replace("[nnn]", &format!("{n:03}"))
                        .replace("[nn]", &format!("{n:02}"))
                        .replace("[n]", &n.to_string())
                        .replace("[date]", &format!("{:04}-{:02}-{:02}", l.year, l.month, l.day))
                        .replace("[ext]", ext.trim_start_matches('.'));
                    if has_ext { body } else { body + ext }
                }
                Rule::Replace { find, .. } if find.is_empty() => e.name.clone(),
                Rule::Replace { find, with } => format!("{}{ext}", stem.replace(find.as_str(), with)),
                Rule::Case(c) => format!(
                    "{}{ext}",
                    match c {
                        Case::Keep => stem.to_owned(),
                        Case::Lower => stem.to_lowercase(),
                        Case::Upper => stem.to_uppercase(),
                        Case::Title => title(stem),
                    }
                ),
            }
        })
        .collect()
}

fn title(s: &str) -> String {
    let mut start = true;
    s.chars()
        .flat_map(|c| {
            let v: Vec<char> = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
            start = !(c.is_alphanumeric() || c == '\'');
            v
        })
        .collect()
}

/// Why these names can't be used, or `None`: an invalid name, two the same, or one that's taken
/// by a file that isn't part of the rename. Looks at the disk.
pub fn problem(entries: &[&Entry], names: &[String]) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let sources: std::collections::HashSet<&Path> = entries.iter().map(|e| e.path.as_path()).collect();
    for (e, n) in entries.iter().zip(names) {
        if let Some(p) = super::name_problem(n) {
            return Some(format!("“{n}”: {p}"));
        }
        let to = target(e, n);
        if !seen.insert(to.clone()) {
            return Some(format!("Two files would be named “{n}”"));
        }
        if *n != e.name && !sources.contains(to.as_path()) && to.symlink_metadata().is_ok() {
            return Some(format!("“{n}” already exists"));
        }
    }
    None
}

pub fn target(e: &Entry, name: &str) -> PathBuf {
    e.path.parent().unwrap_or(Path::new("/")).join(name)
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    #[test]
    fn templates_number_and_keep_extensions() {
        let t = Temp::new();
        let v: Vec<Entry> = ["b.JPG", "a.tar.gz"].iter().map(|n| Entry::read(t.file(n, "")).unwrap()).collect();
        let e: Vec<&Entry> = v.iter().collect();
        let names = |r: Rule| preview(&e, &r);
        assert_eq!(names(Rule::Template { pattern: "Trip [nn]".into(), start: 9 }), ["Trip 09.JPG", "Trip 10.tar.gz"]);
        assert_eq!(names(Rule::Template { pattern: "[name]-[n].[ext]".into(), start: 1 }), ["b-1.JPG", "a-2.tar.gz"]);
        assert_eq!(names(Rule::Replace { find: "a".into(), with: "z".into() }), ["b.JPG", "z.tar.gz"]);
        assert_eq!(title("the owner's guide-book"), "The Owner's Guide-Book");
    }

    #[test]
    fn clashes_are_found_before_renaming() {
        let t = Temp::new();
        let v: Vec<Entry> = ["a.txt", "b.txt"].iter().map(|n| Entry::read(t.file(n, "")).unwrap()).collect();
        t.file("taken.txt", "");
        let e: Vec<&Entry> = v.iter().collect();
        let s = |a: &str, b: &str| problem(&e, &[a.to_owned(), b.to_owned()]);
        assert!(s("same.txt", "same.txt").is_some());
        assert!(s("taken.txt", "b.txt").is_some());
        assert!(s("x/y", "b.txt").is_some());
        assert!(s("b.txt", "a.txt").is_none(), "trading names is fine");
    }
}
