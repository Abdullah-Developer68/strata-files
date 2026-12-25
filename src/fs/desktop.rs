//! The key-file format desktop entries, thumbnailers and app lists share.

use std::collections::HashMap;
use std::path::Path;

/// The `key=value` lines of one `[group]`, in order.
pub fn group<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
    let mut inside = false;
    text.lines().filter_map(move |line| {
        let line = line.trim();
        if let Some(head) = line.strip_prefix('[') {
            inside = head.strip_suffix(']') == Some(name);
            return None;
        }
        if !inside || line.starts_with('#') {
            return None;
        }
        line.split_once('=').map(|(k, v)| (k.trim(), v.trim()))
    })
}

pub fn value<'a>(text: &'a str, in_group: &'a str, key: &str) -> Option<&'a str> {
    group(text, in_group).find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// A whole group, for asking it more than one thing. The first of two equal keys counts.
pub fn keys<'a>(text: &'a str, name: &'a str) -> HashMap<&'a str, &'a str> {
    let mut keys = HashMap::new();
    for (k, v) in group(text, name) {
        keys.entry(k).or_insert(v);
    }
    keys
}

/// The value of `key` in the user's language, or the plain one.
pub fn localized<'a>(keys: &HashMap<&str, &'a str>, key: &str) -> Option<&'a str> {
    let lang = std::env::var("LC_MESSAGES").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    let lang = lang.split(['.', '@']).next().unwrap_or("");
    let short = lang.split('_').next().unwrap_or("");
    let of = |k: &str| keys.get(k).copied();
    of(&format!("{key}[{lang}]")).or_else(|| of(&format!("{key}[{short}]"))).or_else(|| of(key))
}

/// Splits an `Exec` line as the desktop entry spec quotes it.
pub fn split_exec(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' => cur.extend(chars.next()),
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether a program can be run: a path that exists, or a name on `$PATH`.
pub fn runnable(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).exists();
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_and_quotes() {
        let t = "[A]\nk=1\n# no\n[B]\nk = 2\nName[de]=Zwei\n";
        assert_eq!(value(t, "A", "k"), Some("1"));
        assert_eq!(value(t, "B", "k"), Some("2"));
        assert_eq!(split_exec(r#"env "a b" c\ d %U"#), ["env", "a b", "c d", "%U"]);
    }
}
