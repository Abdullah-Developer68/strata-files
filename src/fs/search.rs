//! Searching a folder and everything below it, by name and, when asked, inside text files.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::entry::Entry;
use super::mime::Cat;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub text: String,
    /// Only this group of types.
    pub cat: Option<Cat>,
    /// Only changed within this many days.
    pub days: Option<u32>,
    pub hidden: bool,
    /// Also look inside text files.
    pub contents: bool,
}

/// The most results a search keeps: past this a narrower search helps more than a longer list.
pub const LIMIT: usize = 5000;
/// Bigger text files than this aren't read when searching contents.
const READ_LIMIT: u64 = 4 << 20;

/// Every word, in any order and any case, somewhere in the name.
pub struct Matcher {
    words: Vec<String>,
    ascii: bool,
}

impl Matcher {
    pub fn new(text: &str) -> Matcher {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        Matcher { ascii: words.iter().all(|w| w.is_ascii()), words }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn hits(&self, name: &str) -> bool {
        if self.ascii && name.is_ascii() {
            return self.words.iter().all(|w| {
                name.len() >= w.len() && name.as_bytes().windows(w.len()).any(|x| x.eq_ignore_ascii_case(w.as_bytes()))
            });
        }
        let lower = name.to_lowercase();
        self.words.iter().all(|w| lower.contains(w.as_str()))
    }
}

/// Walks `root`, handing over matches in batches as they're found: nearer folders first, so
/// the likeliest results come soonest. Returns whether it stopped at [`LIMIT`].
pub fn run(root: &Path, q: &Query, stop: super::Stop, emit: &mut dyn FnMut(Vec<Entry>)) -> bool {
    let m = Matcher::new(&q.text);
    let phrase = q.text.trim().to_lowercase();
    let reads = q.contents && !phrase.is_empty();
    let after = q.days.map(|d| super::entry::now() - d as i64 * 86_400);
    let mut level = vec![root.to_path_buf()];
    let mut batch = Vec::new();
    let mut found = 0;
    let mut last = std::time::Instant::now();
    while !level.is_empty() {
        let mut next: Vec<PathBuf> = Vec::new();
        // Some folders at a time are looked through side by side, then some files read. The
        // answers come back in order, so results settle in the same places every time.
        for dirs in level.chunks(40) {
            let mut maybe = Vec::new();
            for (inner, some) in super::spread(dirs, |d, _| look(d, q, &m, reads, after, stop)) {
                next.extend(inner);
                maybe.extend(some);
            }
            let mut maybe = maybe.into_iter().peekable();
            while maybe.peek().is_some() {
                let some: Vec<(Entry, bool)> = maybe.by_ref().take(1024).collect();
                let hits = if reads {
                    super::spread(&some, |(e, named), buf| *named || !stop() && contains(e, &phrase, buf))
                } else {
                    vec![true; some.len()]
                };
                if stop() {
                    return false;
                }
                for ((e, _), _) in some.into_iter().zip(hits).filter(|(_, hit)| *hit) {
                    batch.push(e);
                    found += 1;
                    if found >= LIMIT {
                        emit(batch);
                        return true;
                    }
                }
                if !batch.is_empty() && (batch.len() >= 200 || last.elapsed().as_millis() > 80) {
                    emit(std::mem::take(&mut batch));
                    last = std::time::Instant::now();
                }
            }
            if stop() {
                return false;
            }
        }
        level = next;
    }
    if !batch.is_empty() {
        emit(batch);
    }
    false
}

/// What one folder has for the search: the folders in it, and the entries that match by name
/// (`true`) or may yet by what's in them.
fn look(dir: &Path, q: &Query, m: &Matcher, reads: bool, after: Option<i64>, stop: super::Stop) -> (Vec<PathBuf>, Vec<(Entry, bool)>) {
    let (mut inner, mut some, mut sure) = (Vec::new(), Vec::new(), 0);
    for item in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if stop() || sure == LIMIT {
            break;
        }
        let raw = item.file_name();
        let name = raw.to_string_lossy();
        if !q.hidden && name.starts_with('.') {
            continue;
        }
        let Ok(kind) = item.file_type() else { continue };
        // Links to folders aren't followed: they can lead back up.
        if kind.is_dir() && !skipped(dir, &name) {
            inner.push(item.path());
        }
        let named = m.hits(&name);
        // Most files that can't hold text say so in their names, which is quicker than asking the disk.
        if !named && !(reads && kind.is_file() && super::mime::from_name(&name).is_none_or(|t| texty(super::mime::category(t), t))) {
            continue;
        }
        let Ok(meta) = item.metadata() else { continue };
        let path = item.path();
        let e = Entry::from_meta(path, name.into_owned(), &meta);
        if q.cat.is_some_and(|c| !same_group(c, e.cat)) || after.is_some_and(|a| e.modified < a) {
            continue;
        }
        sure += usize::from(named);
        some.push((e, named));
    }
    (inner, some)
}

/// The filter tabs join related types: documents take in sheets and slides, media takes audio.
pub fn same_group(filter: Cat, cat: Cat) -> bool {
    match filter {
        Cat::Text => matches!(cat, Cat::Text | Cat::Pdf | Cat::Sheet | Cat::Slides),
        Cat::Video => matches!(cat, Cat::Video | Cat::Audio),
        f => f == cat,
    }
}

/// Virtual file systems that never end, or never hold a person's files.
fn skipped(dir: &Path, name: &str) -> bool {
    dir == Path::new("/") && matches!(name, "proc" | "sys" | "dev" | "run")
}

/// Whether files of this type can have words in them that are worth reading.
fn texty(cat: Cat, mime: &str) -> bool {
    matches!(cat, Cat::Text | Cat::Code | Cat::Sheet | Cat::Other) && !mime.contains("opendocument") && !mime.contains("officedocument")
}

fn contains(e: &Entry, phrase: &str, buf: &mut Vec<u8>) -> bool {
    if e.is_dir || e.size == 0 || e.size > READ_LIMIT || !texty(e.cat, e.mime) {
        return false;
    }
    const PIECE: usize = 64 << 10;
    let Ok(mut file) = std::fs::File::open(&e.path) else { return false };
    buf.resize(buf.len().max(PIECE), 0);
    // Most files are read whole at once, and the start of the others tells whether they're text.
    let Ok(mut n) = file.read(&mut buf[..PIECE]) else { return false };
    if !super::mime::looks_like_text(&buf[..n.min(1024)]) {
        return false;
    }
    if (n as u64) < e.size {
        buf.truncate(n);
        if file.take(READ_LIMIT).read_to_end(buf).is_err() {
            return false;
        }
        n = buf.len();
    }
    let text = &buf[..n];
    if phrase.is_ascii() {
        return has(text, phrase.as_bytes());
    }
    String::from_utf8_lossy(text).to_lowercase().contains(phrase)
}

/// Whether `phrase`, in lower case, is anywhere in `bytes` in any case. Looks for its first and
/// last letters a block at a time, which the compiler turns into a few instructions.
fn has(bytes: &[u8], phrase: &[u8]) -> bool {
    const BLOCK: usize = 64;
    let (Some(first), Some(last)) = (phrase.first(), phrase.last()) else { return true };
    let (first_up, last_up) = (first.to_ascii_uppercase(), last.to_ascii_uppercase());
    let Some(ends) = bytes.get(phrase.len() - 1..) else { return false };
    let starts = &bytes[..ends.len()];
    starts.chunks(BLOCK).zip(ends.chunks(BLOCK)).enumerate().any(|(n, (s, e))| {
        let likely = s.iter().zip(e).fold(false, |any, (a, b)| any | (((a == first) | (*a == first_up)) & ((b == last) | (*b == last_up))));
        likely && (n * BLOCK..n * BLOCK + s.len()).any(|i| bytes[i..i + phrase.len()].eq_ignore_ascii_case(phrase))
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    fn names(t: &Temp, q: Query) -> Vec<String> {
        let mut v = Vec::new();
        run(&t.0, &q, &|| false, &mut |b| v.extend(b.into_iter().map(|e| e.name)));
        v.sort();
        v
    }

    #[test]
    fn finds_by_words_type_and_contents() {
        let t = Temp::new();
        t.file("Annual Report 2024.pdf", "");
        t.file("deep/er/report.txt", "nothing here");
        t.file("deep/notes.md", "the Annual Budget");
        t.file(".config/report.ini", "");
        std::os::unix::fs::symlink(&t.0, t.0.join("deep/loop")).unwrap();
        let q = |s: &str| Query { text: s.into(), ..Query::default() };
        assert_eq!(names(&t, q("report")), ["Annual Report 2024.pdf", "report.txt"]);
        assert_eq!(names(&t, q("2024 ann")), ["Annual Report 2024.pdf"]);
        assert_eq!(names(&t, Query { hidden: true, ..q("report") }).len(), 3);
        assert_eq!(names(&t, Query { contents: true, ..q("annual budget") }), ["notes.md"]);
        assert_eq!(names(&t, Query { cat: Some(Cat::Text), ..q("report") }).len(), 2);
        assert_eq!(names(&t, Query { cat: Some(Cat::Image), ..q("report") }).len(), 0);
    }

    #[test]
    fn a_phrase_is_found_wherever_it_starts() {
        for at in 0..200 {
            let mut body = "n".repeat(at) + "NeedLe" + &"e".repeat(200 - at);
            assert!(has(body.as_bytes(), b"needle"), "{at}");
            body.truncate(at + 5);
            assert!(!has(body.as_bytes(), b"needle"), "cut off at {at}");
        }
        assert!(has(b"X", b"x") && !has(b"", b"x") && !has(b"ne", b"needle"));
    }

    #[test]
    fn matching_ignores_case_beyond_ascii() {
        assert!(Matcher::new("ÜBER").hits("die über.txt"));
        assert!(!Matcher::new("abc").hits("ab"));
        assert!(Matcher::new("").hits("anything"));
    }

    #[test]
    fn results_settle_in_the_same_order_however_many_threads_look() {
        let t = Temp::new();
        t.file("a match.txt", "");
        for i in 0..200 {
            t.file(&format!("dir {i}/deep/match {i}.txt"), "");
            t.file(&format!("dir {i}/match {i}.md"), "");
            t.file(&format!("dir {i}/body.txt"), if i % 3 == 0 { "x Some WORDS" } else { "other" });
            t.file(&format!("dir {i}/pic.png"), "some words");
        }
        let all = |q: Query| {
            let mut out = Vec::new();
            assert!(!run(&t.0, &q, &|| false, &mut |b| out.extend(b.into_iter().map(|e| e.path))));
            out
        };
        // The folders as the disk lists them, a level at a time.
        let dirs: Vec<PathBuf> = std::fs::read_dir(&t.0).unwrap().map(|i| i.unwrap().path()).filter(|p| p.is_dir()).collect();
        let n = |d: &Path| d.file_name().unwrap().to_string_lossy()[4..].to_owned();
        let mut want = vec![t.0.join("a match.txt")];
        want.extend(dirs.iter().map(|d| d.join(format!("match {}.md", n(d)))));
        want.extend(dirs.iter().map(|d| d.join(format!("deep/match {}.txt", n(d)))));
        assert_eq!(all(Query { text: "match".into(), ..Query::default() }), want);

        // One match lies past the first piece that's read of a long file.
        let long = format!("{}some words", "line\n".repeat(40_000));
        t.file("a match.txt", &long);
        let mut want = vec![t.0.join("a match.txt")];
        want.extend(dirs.iter().filter(|d| n(d).parse::<u32>().unwrap() % 3 == 0).map(|d| d.join("body.txt")));
        assert_eq!(all(Query { text: "some words".into(), contents: true, ..Query::default() }), want);
    }
}
