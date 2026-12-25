//! What the properties window and the details panel say about an item.

use std::ffi::CStr;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use super::entry::Entry;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Props {
    pub owner: String,
    pub group: String,
    pub mode: u32,
    /// Whether this user may change its permissions.
    pub mine: bool,
    pub target: Option<String>,
    pub on_disk: u64,
    pub links: u64,
    /// Label and value pairs that depend on the type: dimensions, duration, codec.
    pub extra: Vec<(&'static str, String)>,
    /// The start of a text file.
    pub text: Option<String>,
}

pub fn read(e: &Entry) -> Option<Props> {
    let own = e.path.symlink_metadata().ok()?;
    let meta = e.path.metadata().unwrap_or(own.clone());
    let uid = unsafe { libc::getuid() };
    let mut p = Props {
        owner: user_name(meta.uid()),
        group: group_name(meta.gid()),
        mode: meta.mode() & 0o7777,
        mine: meta.uid() == uid || uid == 0,
        target: e.is_link.then(|| std::fs::read_link(&e.path).ok().map(|t| t.to_string_lossy().into_owned())).flatten(),
        on_disk: meta.blocks() * 512,
        links: meta.nlink(),
        ..Props::default()
    };
    use super::mime::Cat;
    match e.cat {
        Cat::Image => {
            if let Some((w, h)) = dimensions(&e.path) {
                p.extra.push(("Dimensions", format!("{w} × {h}")));
            }
        }
        Cat::Video | Cat::Audio => p.extra = media(&e.path),
        Cat::Text | Cat::Code | Cat::Other | Cat::Sheet if !e.is_dir && e.size > 0 && meta.is_file() => p.text = head(&e.path),
        _ => {}
    }
    Some(p)
}

/// The first part of a file that reads as text.
pub fn head(path: &Path) -> Option<String> {
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(32 << 10).read_to_end(&mut buf).ok()?;
    if !super::mime::looks_like_text(&buf) {
        return None;
    }
    let text = String::from_utf8_lossy(&buf);
    let mut out = String::new();
    for line in text.lines().take(400) {
        // One line can be megabytes of minified code.
        out.extend(line.chars().take(400).map(|c| if c == '\t' { ' ' } else { c }));
        out.push('\n');
    }
    Some(out)
}

fn user_name(uid: u32) -> String {
    let mut buf = vec![0u8; 4096];
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    let r = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr().cast(), buf.len(), &mut found) };
    if r == 0 && !found.is_null() { unsafe { CStr::from_ptr(pw.pw_name) }.to_string_lossy().into_owned() } else { uid.to_string() }
}

fn group_name(gid: u32) -> String {
    let mut buf = vec![0u8; 16_384];
    let mut gr: libc::group = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    let r = unsafe { libc::getgrgid_r(gid, &mut gr, buf.as_mut_ptr().cast(), buf.len(), &mut found) };
    if r == 0 && !found.is_null() { unsafe { CStr::from_ptr(gr.gr_name) }.to_string_lossy().into_owned() } else { gid.to_string() }
}

/// A picture's size from its header, without decoding it.
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    // It's in the first few bytes, except in photos, where a small preview may come before it.
    let (mut b, mut file) = (Vec::new(), std::fs::File::open(path).ok()?);
    file.by_ref().take(4 << 10).read_to_end(&mut b).ok()?;
    dimensions_of(&b).or_else(|| {
        file.take(508 << 10).read_to_end(&mut b).ok()?;
        dimensions_of(&b)
    })
}

fn dimensions_of(b: &[u8]) -> Option<(u32, u32)> {
    let be16 = |i: usize| Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?) as u32);
    let le16 = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as u32);
    let be32 = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let le32 = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let le24 = |i: usize| Some(le16(i)? | (*b.get(i + 2)? as u32) << 16);
    if b.starts_with(b"\x89PNG") {
        return Some((be32(16)?, be32(20)?));
    }
    if b.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if b.starts_with(b"BM") {
        return Some((le32(18)?, (le32(22)? as i32).unsigned_abs()));
    }
    if b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP" {
        return match b.get(12..16)? {
            b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
            b"VP8L" => {
                let v = le32(21)?;
                Some(((v & 0x3fff) + 1, (v >> 14 & 0x3fff) + 1))
            }
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            _ => None,
        };
    }
    if b.starts_with(b"\xff\xd8") {
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xff {
                i += 1;
                continue;
            }
            match b[i + 1] {
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return Some((be16(i + 7)?, be16(i + 5)?)),
                0xff | 0x01 | 0xd0..=0xd8 => i += if b[i + 1] == 0xff { 1 } else { 2 },
                _ => i += 2 + be16(i + 2)? as usize,
            }
        }
    }
    None
}

/// Duration, picture size and codecs, when `ffprobe` is installed.
fn media(path: &Path) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration,bit_rate:format_tags=title,artist,album:stream=codec_type,codec_name,width,height", "-of", "default=nw=1"])
        .arg(path)
        .output();
    let Ok(o) = probe else { return out };
    let text = String::from_utf8_lossy(&o.stdout);
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).filter(|v| !v.is_empty() && *v != "N/A");
    if let Some(s) = get("duration").and_then(|d| d.parse::<f64>().ok()) {
        out.push(("Duration", clock(s)));
    }
    if let (Some(w), Some(h)) = (get("width"), get("height")) {
        out.push(("Dimensions", format!("{w} × {h}")));
    }
    let codecs: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("codec_name=")).collect();
    if !codecs.is_empty() {
        out.push(("Codec", codecs.join(", ").to_uppercase()));
    }
    if let Some(r) = get("bit_rate").and_then(|r| r.parse::<u64>().ok()) {
        out.push(("Bit rate", format!("{} kb/s", r / 1000)));
    }
    for (k, label) in [("TAG:title", "Title"), ("TAG:artist", "Artist"), ("TAG:album", "Album")] {
        if let Some(v) = get(k) {
            out.push((label, v.to_owned()));
        }
    }
    out
}

fn clock(s: f64) -> String {
    let s = s.round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Checksums, from the system's own tools: (name, digest). They run side by side, so a file is
/// read from the disk once for all of them.
pub fn checksums(path: &Path) -> Vec<(&'static str, String)> {
    let tools = [("SHA-256", "sha256sum"), ("SHA-1", "sha1sum"), ("MD5", "md5sum")];
    let sums = super::spread(&tools, |(name, tool), _| {
        let o = Command::new(tool).arg("--").arg(path).output().ok().filter(|o| o.status.success())?;
        let text = String::from_utf8_lossy(&o.stdout);
        Some((*name, text.trim_start_matches('\\').split_whitespace().next()?.to_owned()))
    });
    sums.into_iter().flatten().collect()
}

/// `rwxr-xr-x`.
pub fn mode_text(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let m = mode >> shift;
        s.push(if m & 4 != 0 { 'r' } else { '-' });
        s.push(if m & 2 != 0 { 'w' } else { '-' });
        s.push(if m & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// The sizes of what's directly in a folder, biggest first, for the disk usage window.
pub fn usage(dir: &Path, stop: super::Stop) -> Vec<(Entry, u64)> {
    let Ok(items) = super::entry::list(dir, stop) else { return Vec::new() };
    let mut out: Vec<(Entry, u64)> = items
        .into_iter()
        .map(|e| {
            let size = if e.is_dir && !e.is_link { super::ops::measure(std::slice::from_ref(&e.path), stop).0 } else { e.size };
            (e, size)
        })
        .collect();
    out.sort_by_key(|(_, s)| std::cmp::Reverse(*s));
    out
}

#[cfg(test)]
mod tests {
    use super::super::testing::Temp;
    use super::*;

    #[test]
    fn picture_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 2, 0, 0, 0, 1, 0]);
        assert_eq!(dimensions_of(&png), Some((512, 256)));
        assert_eq!(dimensions_of(b"GIF89a\x10\x00\x20\x00"), Some((16, 32)));
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 100, 0, 200, 3, 0, 0, 0];
        assert_eq!(dimensions_of(&jpeg), Some((200, 100)));
        assert_eq!(dimensions_of(b"\xff\xd8\xff"), None);
    }

    #[test]
    fn properties_and_checksums() {
        let t = Temp::new();
        let f = t.file("a.txt", "abc");
        let p = read(&Entry::read(f.clone()).unwrap()).unwrap();
        assert!(p.mine && !p.owner.is_empty());
        assert_eq!(p.text.as_deref(), Some("abc\n"));
        assert_eq!(checksums(&f)[2].1, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(mode_text(0o754), "rwxr-xr--");
        assert_eq!((clock(65.2), clock(3661.0)), ("1:05".into(), "1:01:01".into()));
    }

    #[test]
    fn usage_is_biggest_first() {
        let t = Temp::new();
        t.file("small", "1");
        t.file("dir/a", "12345");
        t.file("dir/b/c", "12345");
        let u = usage(&t.0, &|| false);
        assert_eq!((u[0].0.name.as_str(), u[0].1, u[1].1), ("dir", 10, 1));
    }
}
