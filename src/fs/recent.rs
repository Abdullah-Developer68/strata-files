//! Files other programs opened lately, from the desktop's shared `recently-used.xbel`.

use super::entry::Entry;

/// The most recent entries that still exist, newest first.
pub fn list(limit: usize) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(super::data_home().join("recently-used.xbel")) else { return Vec::new() };
    let mut found = parse(&text);
    found.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    found
        .into_iter()
        .filter_map(|(uri, at)| {
            let path = super::uri_to_path(&uri)?;
            let mut e = Entry::read(path).ok()?;
            e.hidden = false;
            e.stamp = at;
            Some(e)
        })
        .take(limit)
        .collect()
}

fn parse(xml: &str) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    for tag in xml.split("<bookmark ").skip(1) {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let attr = |name: &str| {
            let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
            Some(&tag[at..at + tag[at..].find('"')?])
        };
        let Some(href) = attr("href") else { continue };
        let at = ["visited", "modified", "added"].iter().filter_map(|k| attr(k).and_then(iso)).max().unwrap_or(0);
        out.push((unescape(href), at));
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// `2024-03-12T14:32:05.123456Z` as seconds since 1970.
fn iso(s: &str) -> Option<i64> {
    let mut n = s.split(['-', 'T', ':', '.', 'Z']).map(|p| p.parse::<i64>().ok());
    let mut next = || n.next().flatten();
    let (y, m, d, h, min, sec) = (next()?, next()?, next()?, next()?, next()?, next()?);
    // Days from the civil calendar, counting years from March.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + d - 1 - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_bookmarks() {
        let xml = r#"<xbel><bookmark href="file:///tmp/a%20&amp;b.txt" added="2024-01-01T00:00:00Z" modified="2024-03-12T14:32:05.5Z" visited="2024-02-01T00:00:00Z">
            <info/></bookmark></xbel>"#;
        assert_eq!(parse(xml), [("file:///tmp/a%20&b.txt".to_owned(), 1_710_253_925)]);
        assert_eq!(iso("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso("2000-02-29T12:00:00Z"), Some(951_825_600));
    }
}
