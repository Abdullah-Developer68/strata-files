//! The sidebar's sources: the user's folders, bookmarks shared with other GTK programs, disks,
//! and network mounts.

use std::fs;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UserDir {
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
}

/// The user's standard folders that exist, as `user-dirs.dirs` names them.
pub fn user_dirs() -> Vec<(UserDir, PathBuf)> {
    let text = fs::read_to_string(super::config_home().join("user-dirs.dirs")).unwrap_or_default();
    let home = super::home();
    let find = |key: &str, fallback: &str| {
        text.lines()
            .filter_map(|l| l.trim().strip_prefix(key)?.strip_prefix("_DIR="))
            .next_back()
            .map(|v| v.trim().trim_matches('"'))
            .map(|v| match v.strip_prefix("$HOME") {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(v),
            })
            .unwrap_or_else(|| home.join(fallback))
    };
    [
        (UserDir::Desktop, find("XDG_DESKTOP", "Desktop")),
        (UserDir::Documents, find("XDG_DOCUMENTS", "Documents")),
        (UserDir::Downloads, find("XDG_DOWNLOAD", "Downloads")),
        (UserDir::Music, find("XDG_MUSIC", "Music")),
        (UserDir::Pictures, find("XDG_PICTURES", "Pictures")),
        (UserDir::Videos, find("XDG_VIDEOS", "Videos")),
    ]
    .into_iter()
    // A folder turned off in the settings is set to the home folder itself.
    .filter(|(_, p)| *p != home && p.is_dir())
    .collect()
}

pub fn templates_dir() -> Option<PathBuf> {
    let text = fs::read_to_string(super::config_home().join("user-dirs.dirs")).unwrap_or_default();
    let home = super::home();
    let named = text.lines().find_map(|l| l.trim().strip_prefix("XDG_TEMPLATES_DIR=")).map(|v| v.trim_matches('"'));
    let dir = match named {
        Some(v) => v.strip_prefix("$HOME").map_or_else(|| PathBuf::from(v), |r| home.join(r.trim_start_matches('/'))),
        None => home.join("Templates"),
    };
    (dir != home && dir.is_dir()).then_some(dir)
}

pub fn templates() -> Vec<PathBuf> {
    let Some(dir) = templates_dir() else { return Vec::new() };
    let mut v: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|i| i.path()).filter(|p| p.is_file()).collect();
    v.retain(|p| !super::display_name(p).starts_with('.'));
    v.sort_by(|a, b| super::entry::natural(&super::display_name(a), &super::display_name(b)));
    v
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Bookmark {
    pub path: PathBuf,
    pub label: String,
}

fn bookmarks_file() -> PathBuf {
    super::config_home().join("gtk-3.0/bookmarks")
}

/// GTK's bookmarks. Lines for places this program can't open are kept, not shown.
pub fn bookmarks() -> Vec<Bookmark> {
    parse_bookmarks(&fs::read_to_string(bookmarks_file()).unwrap_or_default())
}

fn parse_bookmarks(text: &str) -> Vec<Bookmark> {
    text.lines()
        .filter_map(|l| {
            let (uri, label) = l.trim().split_once(' ').map_or((l.trim(), None), |(u, n)| (u, Some(n.to_owned())));
            let path = super::uri_to_path(uri)?;
            Some(Bookmark { label: label.unwrap_or_else(|| super::display_name(&path)), path })
        })
        .collect()
}

/// Rewrites the bookmarks file with `edit` applied to its lines, through a temporary file so a
/// failure can't lose the others.
fn edit_bookmarks(edit: impl FnOnce(&mut Vec<String>)) -> io::Result<()> {
    let file = bookmarks_file();
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    edit(&mut lines);
    if let Some(d) = file.parent() {
        fs::create_dir_all(d)?;
    }
    super::meta::write_atomic(&file, &lines.iter().map(|l| format!("{l}\n")).collect::<String>())
}

fn line_path(line: &str) -> Option<PathBuf> {
    super::uri_to_path(line.split(' ').next()?)
}

pub fn add_bookmark(path: &Path) -> io::Result<()> {
    let path = path.to_path_buf();
    edit_bookmarks(move |lines| {
        if !lines.iter().any(|l| line_path(l).as_ref() == Some(&path)) {
            lines.push(super::path_to_uri(&path));
        }
    })
}

pub fn remove_bookmark(path: &Path) -> io::Result<()> {
    edit_bookmarks(|lines| lines.retain(|l| line_path(l).as_deref() != Some(path)))
}

pub fn rename_bookmark(path: &Path, label: &str) -> io::Result<()> {
    edit_bookmarks(|lines| {
        for l in lines.iter_mut().filter(|l| line_path(l).as_deref() == Some(path)) {
            let uri = super::path_to_uri(path);
            *l = if label.is_empty() { uri } else { format!("{uri} {label}") };
        }
    })
}

/// Moves a bookmark to `index` among the ones shown.
pub fn move_bookmark(path: &Path, index: usize) -> io::Result<()> {
    edit_bookmarks(|lines| {
        let Some(at) = lines.iter().position(|l| line_path(l).as_deref() == Some(path)) else { return };
        let line = lines.remove(at);
        let slots: Vec<usize> = (0..lines.len()).filter(|&i| line_path(&lines[i]).is_some()).collect();
        let to = slots.get(index).copied().unwrap_or(lines.len());
        lines.insert(to, line);
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VolumeKind {
    Disk,
    Removable,
    Network,
}

/// A disk, a stick or a network share.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Volume {
    pub name: String,
    /// The device node, for a disk.
    pub device: Option<String>,
    pub mount: Option<PathBuf>,
    pub size: u64,
    pub free: u64,
    pub kind: VolumeKind,
}

impl Volume {
    pub fn key(&self) -> String {
        self.device.clone().or_else(|| self.mount.as_ref().map(|m| m.to_string_lossy().into_owned())).unwrap_or_default()
    }

    /// Whether the user can take it away: not the system's own disks.
    pub fn can_unmount(&self) -> bool {
        self.mount.as_ref().is_some_and(|m| {
            self.kind == VolumeKind::Network || m.starts_with("/media") || m.starts_with("/run/media") || m.starts_with("/mnt")
        })
    }
}

/// Mount points of real disks, for finding trash folders.
pub fn mount_points() -> Vec<PathBuf> {
    mounts().into_iter().filter(|(dev, _, _)| dev.starts_with("/dev/") && !dev.starts_with("/dev/loop")).map(|(_, p, _)| p).collect()
}

/// (source, mount point, type) for everything mounted.
fn mounts() -> Vec<(String, PathBuf, String)> {
    fs::read_to_string("/proc/self/mounts").map(|t| parse_mounts(&t)).unwrap_or_default()
}

fn parse_mounts(text: &str) -> Vec<(String, PathBuf, String)> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            let (dev, at, kind) = (f.next()?, f.next()?, f.next()?);
            Some((dev.to_owned(), PathBuf::from(std::ffi::OsString::from_vec(octal(at))), kind.to_owned()))
        })
        .collect()
}

/// `\040` and friends, which the mount table writes spaces as.
fn octal(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && let Some(d) = b.get(i + 1..i + 4)
            && d.iter().all(|c| (b'0'..=b'7').contains(c))
        {
            out.push((d[0] - b'0') << 6 | (d[1] - b'0') << 3 | (d[2] - b'0'));
            i += 4;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The first of the [`volumes`], which is known at once.
pub fn computer() -> Option<Volume> {
    let (free, size) = super::ops::space(Path::new("/"))?;
    Some(Volume { name: "Computer".into(), device: None, mount: Some("/".into()), size, free, kind: VolumeKind::Disk })
}

/// Every disk and share worth showing, mounted or not. Runs `lsblk`.
pub fn volumes() -> Vec<Volume> {
    let mut out: Vec<Volume> = computer().into_iter().collect();
    let listed = Command::new("lsblk").args(["-b", "-P", "-o", "PATH,LABEL,PARTLABEL,SIZE,FSTYPE,MOUNTPOINT,HOTPLUG,RM,TYPE,TRAN"]).output();
    if let Ok(o) = listed {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some(mut v) = parse_block(line) {
                if let Some(m) = &v.mount
                    && let Some((free, size)) = super::ops::space(m)
                {
                    (v.free, v.size) = (free, size);
                }
                out.push(v);
            }
        }
    }
    out.extend(shares());
    out
}

fn parse_block(line: &str) -> Option<Volume> {
    let get = |k: &str| {
        let at = line.find(&format!("{k}=\""))?;
        // `LABEL=` also ends `PARTLABEL=`.
        let at = if k == "LABEL" && at >= 4 && &line[at - 4..at] == "PART" { line[at + 1..].find(" LABEL=\"").map(|i| at + i + 2)? } else { at };
        let from = at + k.len() + 2;
        Some(&line[from..from + line[from..].find('"')?])
    };
    let (path, fs, kind) = (get("PATH")?, get("FSTYPE")?, get("TYPE")?);
    if fs.is_empty() || kind == "loop" || matches!(fs, "swap" | "LVM2_member" | "crypto_LUKS" | "squashfs" | "linux_raid_member") {
        return None;
    }
    let mount = get("MOUNTPOINT").map(|m| unescape_hex(m)).filter(|m| !m.is_empty());
    // The system's own folders aren't places to browse as disks; `/` is listed as Computer.
    if let Some(m) = &mount
        && (m == "/" || m == "[SWAP]" || m.starts_with("/boot") || m.starts_with("/snap") || m.starts_with("/var"))
    {
        return None;
    }
    let removable = get("RM") == Some("1") || get("HOTPLUG") == Some("1") || get("TRAN") == Some("usb");
    let size: u64 = get("SIZE").and_then(|s| s.parse().ok()).unwrap_or(0);
    // Unmounted boot and recovery slivers on fixed disks only confuse.
    if mount.is_none() && !removable && size < 1_000_000_000 {
        return None;
    }
    let label = get("LABEL").map(unescape_hex).filter(|l| !l.is_empty());
    let name = label.unwrap_or_else(|| format!("{} volume", super::entry::human_size(size)));
    Some(Volume {
        name,
        device: Some(path.to_owned()),
        mount: mount.map(PathBuf::from),
        size,
        free: 0,
        kind: if removable { VolumeKind::Removable } else { VolumeKind::Disk },
    })
}

/// `lsblk` writes odd characters as `\x20`.
fn unescape_hex(s: &str) -> String {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && b.get(i + 1) == Some(&b'x')
            && let Some(v) = s.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 4;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Network places GVfs has mounted, and kernel network mounts.
fn shares() -> Vec<Volume> {
    let mut out = Vec::new();
    let share = |name: String, mount: PathBuf| {
        let (free, size) = super::ops::space(&mount).unwrap_or((0, 0));
        Volume { name, device: None, mount: Some(mount), size, free, kind: VolumeKind::Network }
    };
    let uid = unsafe { libc::getuid() };
    for item in fs::read_dir(format!("/run/user/{uid}/gvfs")).into_iter().flatten().flatten() {
        out.push(share(share_name(&item.file_name().to_string_lossy()), item.path()));
    }
    for (dev, at, kind) in mounts() {
        if matches!(kind.as_str(), "nfs" | "nfs4" | "cifs" | "smb3" | "fuse.sshfs" | "fuse.rclone") {
            out.push(share(dev, at));
        }
    }
    out
}

/// `smb-share:server=nas,share=media` as `media on nas`.
fn share_name(raw: &str) -> String {
    let raw = String::from_utf8_lossy(&super::percent_decode(raw)).into_owned();
    let (kind, rest) = raw.split_once(':').unwrap_or(("", &raw));
    let get = |k: &str| rest.split(',').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).map(str::to_owned);
    match (get("share"), get("server").or_else(|| get("host"))) {
        (Some(s), Some(h)) => format!("{s} on {h}"),
        (None, Some(h)) => format!("{h} ({kind})"),
        _ => raw.clone(),
    }
}

fn tool(program: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(program).args(args).output().map_err(|e| format!("{program}: {}", super::explain(&e)))?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    let err = String::from_utf8_lossy(&o.stderr);
    let line = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("It didn't work");
    Err(line.rsplit(": ").next().unwrap_or(line).trim().to_owned())
}

/// Mounts a disk for the user and returns where.
pub fn mount(device: &str) -> Result<PathBuf, String> {
    let out = tool("udisksctl", &["mount", "-b", device])?;
    let at = out.split(" at ").nth(1).map(|p| p.trim().trim_end_matches('.').to_owned());
    at.map(PathBuf::from).ok_or_else(|| "The disk was mounted, but not where to".into())
}

/// Unmounts a volume; a stick is also powered off so it can be pulled out.
pub fn unmount(v: &Volume, eject: bool) -> Result<(), String> {
    match (&v.device, &v.mount) {
        (Some(d), _) => {
            tool("udisksctl", &["unmount", "-b", d])?;
            if eject {
                tool("udisksctl", &["power-off", "-b", d])?;
            }
            Ok(())
        }
        (None, Some(m)) => tool("gio", &["mount", "-u", &m.to_string_lossy()]).map(drop),
        _ => Ok(()),
    }
}

/// Connects to `smb://`, `sftp://`, `ftp://` or `dav://` and returns the folder it appears as.
/// A server that asks for a password is opened anonymously or with the keyring's answer.
pub fn connect(address: &str) -> Result<PathBuf, String> {
    let known = ["smb://", "sftp://", "ssh://", "ftp://", "ftps://", "dav://", "davs://", "nfs://", "afp://", "mtp://"];
    if !known.iter().any(|k| address.starts_with(k)) {
        return Err("Start the address with smb://, sftp://, ftp:// or dav://".into());
    }
    let before: Vec<Volume> = shares();
    let o = Command::new("gio")
        .args(["mount", address])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| super::explain(&e))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        if !err.contains("already mounted") {
            return Err(err.lines().last().and_then(|l| l.rsplit(": ").next()).unwrap_or("The server didn't answer").to_owned());
        }
    }
    let after = shares();
    let host = address.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").rsplit('@').next().unwrap_or("").to_lowercase();
    after
        .iter()
        .find(|v| !before.contains(v))
        .or_else(|| after.iter().find(|v| v.name.to_lowercase().contains(&host)))
        .and_then(|v| v.mount.clone())
        .ok_or_else(|| "Connected, but the server's folder didn't appear".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_devices_parse() {
        let v = parse_block(r#"PATH="/dev/sdb1" LABEL="MY\x20STICK" PARTLABEL="" SIZE="16000000000" FSTYPE="exfat" MOUNTPOINT="/media/a/MY\x20STICK" HOTPLUG="1" RM="1" TYPE="part" TRAN="""#).unwrap();
        assert_eq!((v.name.as_str(), v.kind), ("MY STICK", VolumeKind::Removable));
        assert_eq!(v.mount, Some(PathBuf::from("/media/a/MY STICK")));
        assert!(v.can_unmount());
        let line = |fs: &str, m: &str, size: &str| {
            format!(r#"PATH="/dev/sda1" LABEL="" PARTLABEL="Basic" SIZE="{size}" FSTYPE="{fs}" MOUNTPOINT="{m}" HOTPLUG="0" RM="0" TYPE="part" TRAN="""#)
        };
        assert!(parse_block(&line("ext4", "/", "500000000000")).is_none());
        assert!(parse_block(&line("vfat", "", "500000000")).is_none());
        assert!(parse_block(&line("swap", "", "8000000000")).is_none());
        assert_eq!(parse_block(&line("ntfs", "", "500000000000")).unwrap().name, "500 GB volume");
    }

    #[test]
    fn mount_table_and_share_names() {
        let m = parse_mounts("/dev/sdb1 /media/a/MY\\040STICK exfat rw 0 0\n");
        assert_eq!(m[0].1, PathBuf::from("/media/a/MY STICK"));
        assert_eq!(share_name("smb-share:server=nas,share=media"), "media on nas");
        assert_eq!(share_name("sftp:host=box,user=me"), "box (sftp)");
    }

    #[test]
    fn bookmarks_parse_with_labels() {
        let b = parse_bookmarks("file:///home/a/My%20Work Work\nsmb://nas/x\nfile:///srv\n");
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].path.as_path(), b[0].label.as_str()), (Path::new("/home/a/My Work"), "Work"));
        assert_eq!(b[1].label, "srv");
    }
}
