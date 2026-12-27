//! Places music comes from, and whether each one is connected right now.
//!
//! A source on a drive is remembered by the drive's own ID, not only by its
//! path. It is found again if the drive is mounted somewhere else, and an
//! empty mount folder left behind by an unplugged drive is not mistaken for it.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Weak};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Volume {
    /// "uuid:546EEC5A6EEC3700", or "dev://server/share" for network drives.
    pub key: String,
    /// The folder's path inside that file system, starting with "/".
    pub inner: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: u32,
    pub name: String,
    /// Where the folder was the last time it was connected.
    pub root: PathBuf,
    pub volume: Option<Volume>,
    /// Only these files of the folder, for files added one by one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<String>>,
    /// Files that were removed from the library. They are still in the folder,
    /// and scans pass over them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

#[derive(Clone, Debug)]
struct Mount {
    /// Which part of the file system is mounted (not "/" for subvolumes).
    fs_root: String,
    point: String,
    key: String,
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let octal = (b[i] == b'\\').then(|| b.get(i + 1..i + 4)).flatten().filter(|o| o.iter().all(|c| (b'0'..=b'7').contains(c)));
        if let Some(o) = octal {
            out.push(o.iter().fold(0u32, |n, c| n * 8 + u32::from(c - b'0')) as u8);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_mounts(text: &str, uuids: &HashMap<PathBuf, String>) -> Vec<Mount> {
    let mut mounts = Vec::new();
    for line in text.lines() {
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let l: Vec<&str> = left.split(' ').collect();
        let r: Vec<&str> = right.split(' ').collect();
        if l.len() < 5 || r.len() < 2 || r[0] == "autofs" {
            continue;
        }
        let device = unescape(r[1]);
        let real = if device.starts_with("/dev/") { std::fs::canonicalize(&device).ok() } else { None };
        let uuid = real.and_then(|d| uuids.get(&d)).or_else(|| uuids.get(Path::new(&device)));
        mounts.push(Mount {
            fs_root: unescape(l[3]),
            point: unescape(l[4]),
            key: uuid.map_or_else(|| format!("dev:{device}"), |u| format!("uuid:{u}")),
        });
    }
    mounts
}

fn mounts() -> Vec<Mount> {
    let mut uuids = HashMap::new();
    for e in std::fs::read_dir("/dev/disk/by-uuid").into_iter().flatten().flatten() {
        if let Ok(dev) = std::fs::canonicalize(e.path()) {
            uuids.insert(dev, e.file_name().to_string_lossy().into_owned());
        }
    }
    parse_mounts(&std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default(), &uuids)
}

/// `path` below `base`, as "" or "/rest". None if it is somewhere else.
fn below<'a>(path: &'a str, base: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(base.trim_end_matches('/'))?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

fn volume_in(path: &Path, mounts: &[Mount]) -> Option<Volume> {
    let path = path.to_str()?;
    // The longest match; of two mounts on the same folder, the later one.
    let m = mounts.iter().filter(|m| below(path, &m.point).is_some()).max_by_key(|m| m.point.len())?;
    let inner = format!("{}{}", m.fs_root.trim_end_matches('/'), below(path, &m.point)?);
    Some(Volume { key: m.key.clone(), inner: if inner.is_empty() { "/".into() } else { inner } })
}

fn places(volume: &Volume, mounts: &[Mount]) -> Vec<PathBuf> {
    let on_volume = mounts.iter().filter(|m| m.key == volume.key);
    on_volume.filter_map(|m| Some(PathBuf::from(format!("{}{}", m.point.trim_end_matches('/'), below(&volume.inner, &m.fs_root)?)))).collect()
}

pub fn volume_of(path: &Path) -> Option<Volume> {
    volume_in(path, &mounts())
}

fn way(from: &Path, from_volume: Option<&Volume>, to: &Path, to_volume: Option<&Volume>) -> Option<String> {
    let rest = match (from_volume, to_volume) {
        (Some(a), Some(b)) => (a.key == b.key).then(|| below(&b.inner, &a.inner)).flatten()?.to_string(),
        _ => to.strip_prefix(from).ok()?.to_str()?.to_string(),
    };
    Some(rest.trim_matches('/').to_string())
}

impl Source {
    /// The source's folder now, or None when it is not connected.
    /// This touches the disk, and can hang on a dead network drive.
    pub fn locate(&self) -> Option<PathBuf> {
        let Some(v) = &self.volume else {
            return self.root.is_dir().then(|| self.root.clone());
        };
        let found = places(v, &mounts());
        // Prefer the usual path when the drive is mounted more than once.
        let usual = found.iter().filter(|p| **p == self.root);
        usual.chain(&found).find(|p| std::fs::read_dir(p).is_ok()).cloned()
    }

    /// The way from this source's folder down to another one: "" when they are
    /// the same, "a/b" for one inside it, or None.
    pub fn way_to(&self, folder: &Path, volume: Option<&Volume>) -> Option<String> {
        way(&self.root, self.volume.as_ref(), folder, volume)
    }

    /// The way from another folder down to this source's.
    pub fn way_from(&self, folder: &Path, volume: Option<&Volume>) -> Option<String> {
        way(folder, volume, &self.root, self.volume.as_ref())
    }

    /// Whether one of the two folders is inside the other.
    pub fn overlaps(&self, root: &Path, volume: Option<&Volume>) -> bool {
        match (&self.volume, volume) {
            (Some(a), Some(b)) => a.key == b.key && (below(&a.inner, &b.inner).is_some() || below(&b.inner, &a.inner).is_some()),
            _ => self.root.starts_with(root) || root.starts_with(&self.root),
        }
    }
}

/// Checks one source every two seconds for as long as the returned handle
/// lives. Each source has its own thread, so one that hangs blocks no other.
pub fn watch(source: Source, tx: Sender<(u32, Option<PathBuf>)>, wake: impl Fn() + Send + 'static) -> Arc<()> {
    let alive = Arc::new(());
    let weak: Weak<()> = Arc::downgrade(&alive);
    std::thread::spawn(move || {
        let mut last = None;
        while weak.strong_count() > 0 {
            let now = source.locate();
            if tx.send((source.id, now.clone())).is_err() {
                return;
            }
            if last.as_ref() != Some(&now) {
                wake();
                last = Some(now);
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    alive
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "\
25 1 259:3 / / rw - ext4 /dev/nvme0n1p3 rw
90 25 8:1 / /media/me/My\\040Disk rw shared:1 - fuseblk /dev/sda1 rw
91 25 0:50 /@music /srv/music rw - btrfs /dev/sdb1 rw
92 25 0:60 / /mnt/nas rw - cifs //nas/share rw";

    fn uuids() -> HashMap<PathBuf, String> {
        [("/dev/nvme0n1p3", "ROOT"), ("/dev/sda1", "USB"), ("/dev/sdb1", "BT")].map(|(d, u)| (PathBuf::from(d), u.into())).into()
    }

    #[test]
    fn follows_a_drive_to_a_new_mount_point() {
        let m = parse_mounts(INFO, &uuids());
        let v = volume_in(Path::new("/media/me/My Disk/Mi musica"), &m).unwrap();
        assert_eq!(v, Volume { key: "uuid:USB".into(), inner: "/Mi musica".into() });
        let moved = parse_mounts(&INFO.replace("My\\040Disk", "My\\040Disk1"), &uuids());
        assert_eq!(places(&v, &moved), [PathBuf::from("/media/me/My Disk1/Mi musica")]);
        // Unplugged: the folder would now be on the system disk, and is not used.
        let gone: String = INFO.lines().filter(|l| !l.contains("sda1")).collect::<Vec<_>>().join("\n");
        assert!(places(&v, &parse_mounts(&gone, &uuids())).is_empty());
    }

    #[test]
    fn subvolumes_shares_and_drive_roots() {
        let m = parse_mounts(INFO, &uuids());
        let b = volume_in(Path::new("/srv/music/rock"), &m).unwrap();
        assert_eq!(b.inner, "/@music/rock");
        assert_eq!(places(&b, &m), [PathBuf::from("/srv/music/rock")]);
        let n = volume_in(Path::new("/mnt/nas"), &m).unwrap();
        assert_eq!((n.key.as_str(), n.inner.as_str()), ("dev://nas/share", "/"));
        assert_eq!(places(&n, &m), [PathBuf::from("/mnt/nas/")]);
        // "/mnt/nas2" is not inside "/mnt/nas".
        assert_eq!(volume_in(Path::new("/mnt/nas2"), &m).unwrap().key, "uuid:ROOT");
    }

    #[test]
    fn overlap() {
        let v = |i: &str| Volume { key: "uuid:USB".into(), inner: i.into() };
        let s = Source { id: 1, name: "x".into(), root: "/a/music".into(), volume: Some(v("/music")), only: None, hidden: Vec::new() };
        assert_eq!(s.way_to(Path::new("/z"), Some(&v("/music/rock/a"))).as_deref(), Some("rock/a"));
        assert_eq!(s.way_from(Path::new("/z"), Some(&v("/"))).as_deref(), Some("music"));
        assert_eq!(s.way_to(Path::new("/z"), Some(&v("/music2"))), None);
        assert!(s.overlaps(Path::new("/z"), Some(&v("/music/rock"))));
        assert!(s.overlaps(Path::new("/z"), Some(&v("/"))));
        assert!(!s.overlaps(Path::new("/z"), Some(&v("/music2"))));
    }
}
