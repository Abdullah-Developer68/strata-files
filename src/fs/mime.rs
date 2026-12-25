//! File types: a name (or, failing that, its first bytes) to a MIME type, a coarse group for
//! icons and filters, and words to show for it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// The groups the icons, the filter tabs and "group by type" use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cat {
    Folder,
    Image,
    Video,
    Audio,
    Pdf,
    Text,
    Sheet,
    Slides,
    Code,
    Archive,
    App,
    Font,
    Disc,
    Other,
}

impl Cat {
    pub fn label(self) -> &'static str {
        match self {
            Cat::Folder => "Folders",
            Cat::Image => "Images",
            Cat::Video => "Videos",
            Cat::Audio => "Audio",
            Cat::Pdf => "PDFs",
            Cat::Text => "Documents",
            Cat::Sheet => "Spreadsheets",
            Cat::Slides => "Presentations",
            Cat::Code => "Code",
            Cat::Archive => "Archives",
            Cat::App => "Applications",
            Cat::Font => "Fonts",
            Cat::Disc => "Disk images",
            Cat::Other => "Other",
        }
    }
}

struct Globs {
    ext: HashMap<Box<str>, &'static str>,
    names: HashMap<Box<str>, &'static str>,
}

fn globs() -> &'static Globs {
    static G: OnceLock<Globs> = OnceLock::new();
    G.get_or_init(|| {
        let mut g = Globs { ext: HashMap::new(), names: HashMap::new() };
        let mut weights: HashMap<Box<str>, u32> = HashMap::new();
        let mut interned: HashMap<Box<str>, &'static str> = HashMap::new();
        for dir in super::data_dirs() {
            let Ok(text) = std::fs::read_to_string(dir.join("mime/globs2")) else { continue };
            for line in text.lines().filter(|l| !l.starts_with('#')) {
                let mut parts = line.split(':');
                let (Some(weight), Some(mime), Some(glob)) = (parts.next(), parts.next(), parts.next()) else { continue };
                let weight: u32 = weight.parse().unwrap_or(50);
                let mime = *interned.entry(mime.into()).or_insert_with(|| Box::leak(mime.to_owned().into_boxed_str()));
                if let Some(ext) = glob.strip_prefix("*.") {
                    if ext.contains(['*', '?', '[']) {
                        continue;
                    }
                    let ext: Box<str> = ext.to_lowercase().into();
                    if weights.get(&ext).is_none_or(|w| weight > *w) {
                        weights.insert(ext.clone(), weight);
                        g.ext.insert(ext, mime);
                    }
                } else if !glob.contains(['*', '?', '[']) {
                    g.names.entry(glob.to_lowercase().into()).or_insert(mime);
                }
            }
        }
        // Types the interface relies on, for systems without shared-mime-info, and a few that
        // its table answers with something surprising for a file manager.
        for (ext, mime) in [
            ("txt", "text/plain"), ("md", "text/markdown"), ("html", "text/html"), ("css", "text/css"),
            ("js", "text/javascript"), ("json", "application/json"), ("rs", "text/rust"), ("py", "text/x-python"),
            ("c", "text/x-csrc"), ("h", "text/x-chdr"), ("cpp", "text/x-c++src"), ("sh", "application/x-shellscript"),
            ("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("gif", "image/gif"),
            ("webp", "image/webp"), ("svg", "image/svg+xml"), ("mp4", "video/mp4"), ("mkv", "video/x-matroska"),
            ("webm", "video/webm"), ("mp3", "audio/mpeg"), ("flac", "audio/flac"), ("ogg", "audio/ogg"),
            ("wav", "audio/x-wav"), ("pdf", "application/pdf"), ("zip", "application/zip"),
            ("gz", "application/gzip"), ("xz", "application/x-xz"), ("7z", "application/x-7z-compressed"),
            ("tar", "application/x-tar"), ("deb", "application/vnd.debian.binary-package"),
            ("iso", "application/vnd.efi.iso"), ("ttf", "font/ttf"), ("otf", "font/otf"),
            ("desktop", "application/x-desktop"), ("figcraft", "application/x-figcraft"),
        ] {
            g.ext.entry(ext.into()).or_insert(mime);
        }
        g.ext.insert("ts".into(), "text/typescript");
        g.ext.insert("tsx".into(), "text/typescript");
        g.ext.insert("jsx".into(), "text/javascript");
        g
    })
}

/// The type a file's name says it has, or `None` when the name doesn't tell.
pub fn from_name(name: &str) -> Option<&'static str> {
    let g = globs();
    // Asked about every file in a folder, so most names are lowered without allocating.
    let mut room = [0; 64];
    let long;
    let lower = match room.get_mut(..name.len()).filter(|_| name.is_ascii()) {
        Some(b) => {
            b.copy_from_slice(name.as_bytes());
            b.make_ascii_lowercase();
            std::str::from_utf8(b).unwrap_or_default()
        }
        None => {
            long = name.to_lowercase();
            long.as_str()
        }
    };
    if let Some(m) = g.names.get(lower) {
        return Some(m);
    }
    // Longest extension first, so `a.tar.gz` isn't a plain gzip file.
    let mut rest = lower;
    while let Some(dot) = rest.find('.') {
        rest = &rest[dot + 1..];
        if let Some(m) = g.ext.get(rest) {
            return Some(m);
        }
    }
    None
}

/// The type the first bytes say a file has. Reads the disk.
pub fn sniff(path: &Path) -> &'static str {
    use std::io::Read;
    let mut buf = [0u8; 1024];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    sniff_bytes(&buf[..n])
}

pub fn sniff_bytes(b: &[u8]) -> &'static str {
    let magic: &[(&[u8], &str)] = &[
        (b"\x89PNG", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF8", "image/gif"),
        (b"%PDF", "application/pdf"),
        (b"PK\x03\x04", "application/zip"),
        (b"\x1f\x8b", "application/gzip"),
        (b"7z\xbc\xaf", "application/x-7z-compressed"),
        (b"\xfd7zXZ", "application/x-xz"),
        (b"\x28\xb5\x2f\xfd", "application/zstd"),
        (b"Rar!", "application/vnd.rar"),
        (b"\x7fELF", "application/x-executable"),
        (b"#!", "application/x-shellscript"),
        (b"OggS", "audio/ogg"),
        (b"fLaC", "audio/flac"),
        (b"ID3", "audio/mpeg"),
        (b"\x1aE\xdf\xa3", "video/x-matroska"),
        (b"SQLite format 3", "application/vnd.sqlite3"),
    ];
    for (m, mime) in magic {
        if b.starts_with(m) {
            return mime;
        }
    }
    if b.len() > 12 && &b[4..8] == b"ftyp" {
        return "video/mp4";
    }
    if b.len() > 12 && b.starts_with(b"RIFF") {
        return if &b[8..12] == b"WEBP" { "image/webp" } else { "audio/x-wav" };
    }
    if b.is_empty() {
        return "application/x-zerosize";
    }
    if looks_like_text(b) { "text/plain" } else { "application/octet-stream" }
}

/// Whether the bytes read as text: no nulls, and UTF-8 up to a character cut at the end.
pub fn looks_like_text(b: &[u8]) -> bool {
    if b.contains(&0) {
        return false;
    }
    match std::str::from_utf8(b) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(),
    }
}

/// The group a type belongs to.
pub fn category(mime: &str) -> Cat {
    let (top, sub) = mime.split_once('/').unwrap_or((mime, ""));
    match top {
        "inode" if sub == "directory" => return Cat::Folder,
        "image" => return Cat::Image,
        "video" => return Cat::Video,
        "audio" => return Cat::Audio,
        "font" => return Cat::Font,
        _ => {}
    }
    match mime {
        "application/pdf" | "application/postscript" | "application/epub+zip" => return Cat::Pdf,
        "application/x-executable" | "application/x-pie-executable" | "application/x-desktop" | "application/vnd.appimage"
        | "application/x-sharedlib" | "application/x-ms-dos-executable" | "application/x-msdownload"
        | "application/vnd.microsoft.portable-executable" | "application/x-msi" | "application/vnd.debian.binary-package"
        | "application/x-rpm" | "application/vnd.flatpak.ref" | "application/vnd.flatpak" | "application/vnd.snap" => return Cat::App,
        "application/x-cd-image" | "application/vnd.efi.iso" | "application/vnd.efi.img" | "application/x-raw-disk-image"
        | "application/x-qemu-disk" | "application/x-apple-diskimage" | "application/x-virtualbox-vdi" => return Cat::Disc,
        "application/json" | "application/xml" | "application/javascript" | "application/x-shellscript" | "application/toml"
        | "application/yaml" | "application/x-yaml" | "application/sql" | "application/x-php" | "application/x-ruby"
        | "application/x-perl" | "application/schema+json" | "application/ld+json" => return Cat::Code,
        "text/plain" | "text/markdown" | "text/rtf" | "application/rtf" | "text/x-log" | "text/x-readme" | "text/x-authors"
        | "text/x-copying" | "text/x-credits" | "text/x-install" | "text/x-changelog" => return Cat::Text,
        "text/csv" | "text/tab-separated-values" | "application/vnd.ms-excel" => return Cat::Sheet,
        "application/msword" | "application/vnd.ms-word" => return Cat::Text,
        "application/vnd.ms-powerpoint" => return Cat::Slides,
        _ => {}
    }
    if sub.contains("spreadsheet") {
        return Cat::Sheet;
    }
    if sub.contains("presentation") {
        return Cat::Slides;
    }
    if sub.contains("wordprocessing") || sub.contains("opendocument.text") {
        return Cat::Text;
    }
    if ["zip", "gzip", "x-tar", "compress", "zstd", "x-xz", "x-bzip", "rar", "x-7z", "x-lz", "archive", "x-cpio"]
        .iter()
        .any(|k| sub.contains(k))
    {
        return Cat::Archive;
    }
    if sub.contains("font") {
        return Cat::Font;
    }
    if top == "text" { Cat::Code } else { Cat::Other }
}

/// Whether an archive of this type can be extracted here.
pub fn is_archive(mime: &str) -> bool {
    category(mime) == Cat::Archive
}

/// Words for a type: the desktop's own description, or one made from the type's name.
pub fn describe(mime: &str) -> String {
    match mime {
        "inode/directory" => return "Folder".into(),
        "application/x-zerosize" => return "Empty file".into(),
        "application/octet-stream" => return "Binary file".into(),
        "inode/symlink" => return "Broken link".into(),
        _ => {}
    }
    static SEEN: OnceLock<std::sync::Mutex<HashMap<String, String>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    if let Some(d) = seen.lock().unwrap().get(mime) {
        return d.clone();
    }
    let found = super::data_dirs().iter().find_map(|d| {
        let xml = std::fs::read_to_string(d.join("mime").join(format!("{mime}.xml"))).ok()?;
        let open = xml.find("<comment>")? + "<comment>".len();
        let close = xml[open..].find("</comment>")? + open;
        Some(xml[open..close].replace("&amp;", "&"))
    });
    let text = found.unwrap_or_else(|| {
        let sub = mime.split('/').nth(1).unwrap_or(mime);
        sub.trim_start_matches("x-").trim_start_matches("vnd.").replace(['-', '.', '+'], " ")
    });
    let mut chars = text.chars();
    let text = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or(text);
    seen.lock().unwrap().insert(mime.to_owned(), text);
    seen.lock().unwrap()[mime].clone()
}

/// A short tag for a row's type column: the extension, or the group's name.
pub fn short_kind(name: &str, cat: Cat) -> String {
    let (_, ext) = super::split_ext(name);
    if cat == Cat::Folder {
        return "Folder".into();
    }
    if ext.len() > 1 && ext.len() <= 8 { ext[1..].to_uppercase() } else { cat.label().trim_end_matches('s').to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_map_to_types() {
        assert_eq!(from_name("a.PNG"), Some("image/png"));
        assert_eq!(category(from_name("b.tar.gz").unwrap()), Cat::Archive);
        assert_eq!(category(from_name("main.ts").unwrap()), Cat::Code);
        assert_eq!(category(from_name("a.docx").unwrap_or("application/msword")), Cat::Text);
        assert_eq!(from_name("no-extension-here"), None);
    }

    #[test]
    fn bytes_map_to_types() {
        assert_eq!(sniff_bytes(b"%PDF-1.7"), "application/pdf");
        assert_eq!(sniff_bytes(b"hello"), "text/plain");
        assert_eq!(sniff_bytes(b"a\0b"), "application/octet-stream");
        assert_eq!(sniff_bytes("caf\u{e9}".as_bytes().split_last().unwrap().1), "text/plain");
    }
}
