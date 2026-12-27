//! Reads play counts, ratings and playlists from a library XML file made by
//! another player, and reads and writes M3U playlists.
use crate::library::{Library, Playlist, Track};
use crate::text::fold;
use plist::{Dictionary, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub songs: usize,
    pub matched: usize,
    pub playlists: usize,
}

fn decode(url: &str) -> String {
    let b = url.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Finds songs by how much of the end of their path agrees, because the
/// same music was usually under another drive letter or folder.
struct Finder<'a> {
    lib: &'a Library,
    by_file: HashMap<String, Vec<u32>>,
    by_tags: HashMap<(String, String, String), u32>,
}

impl<'a> Finder<'a> {
    fn new(lib: &'a Library) -> Self {
        let mut by_file: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_tags = HashMap::new();
        let mut all: Vec<&Track> = lib.tracks.values().filter(|t| !t.removed).collect();
        all.sort_by_key(|t| (t.missing, t.id));
        for t in all {
            by_file.entry(fold(t.file_name())).or_default().push(t.id);
            if !t.title.is_empty() && !t.artist.is_empty() {
                by_tags.entry((fold(&t.title), fold(&t.artist), fold(&t.album))).or_insert(t.id);
            }
        }
        Finder { lib, by_file, by_tags }
    }

    fn find(&self, path: &str, size: u64, tags: (&str, &str, &str)) -> Option<u32> {
        let parts: Vec<String> = path.split(['/', '\\']).filter(|p| !p.is_empty()).map(fold).collect();
        let tags = (fold(tags.0), fold(tags.1), fold(tags.2));
        let mut best = None;
        for id in parts.last().and_then(|f| self.by_file.get(f)).into_iter().flatten() {
            let t = &self.lib.tracks[id];
            let same_folders = t.path.rsplit('/').map(fold).zip(parts.iter().rev()).take_while(|(a, b)| a == *b).count();
            let same_size = size > 0 && t.size == size;
            let same_tags = !tags.0.is_empty() && fold(&t.title) == tags.0 && fold(&t.artist) == tags.1;
            // A file name alone, such as "01.mp3", is not enough.
            if same_folders < 2 && !same_size && !same_tags {
                continue;
            }
            let score = (same_folders * 2 + usize::from(same_size) + usize::from(same_tags), std::cmp::Reverse(*id));
            if best.is_none_or(|b| score > b) {
                best = Some(score);
            }
        }
        best.map(|b| b.1.0).or_else(|| self.by_tags.get(&tags).copied())
    }
}

pub fn library_xml(lib: &mut Library, file: &Path) -> Result<Report, String> {
    let value = Value::from_file(file).map_err(|e| format!("Cannot read {}: {e}", file.display()))?;
    let root = value.as_dictionary();
    let tracks = root.and_then(|d| d.get("Tracks")).and_then(Value::as_dictionary).ok_or("This is not a music library file.")?;
    let text = |d: &Dictionary, k: &str| d.get(k).and_then(Value::as_string).unwrap_or("").to_string();
    let num = |d: &Dictionary, k: &str| d.get(k).and_then(|v| v.as_unsigned_integer()).unwrap_or(0);
    let time = |d: &Dictionary, k: &str| {
        let t = d.get(k).and_then(Value::as_date).map(std::time::SystemTime::from);
        t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
    };
    let mut report = Report::default();
    let mut found: HashMap<u64, u32> = HashMap::new();
    let mut changes = Vec::new();
    let finder = Finder::new(lib);
    for d in tracks.values().filter_map(Value::as_dictionary) {
        report.songs += 1;
        let location = decode(&text(d, "Location"));
        let Some(id) = finder.find(&location, num(d, "Size"), (&text(d, "Name"), &text(d, "Artist"), &text(d, "Album"))) else { continue };
        report.matched += 1;
        found.insert(num(d, "Track ID"), id);
        // A rating worked out from the album's is not the user's own.
        let own = !d.get("Rating Computed").and_then(Value::as_boolean).unwrap_or(false);
        let rating = if own { (num(d, "Rating") / 20).min(5) as u8 } else { 0 };
        changes.push((id, num(d, "Play Count") as u32, rating, time(d, "Date Added"), time(d, "Play Date UTC")));
    }
    // Importing the same file twice must not change anything the second time.
    for (id, plays, rating, added, played) in changes {
        let t = lib.tracks.get_mut(&id).unwrap();
        t.plays = t.plays.max(plays);
        t.last_played = t.last_played.max(played);
        if t.rating == 0 {
            t.rating = rating;
        }
        if added > 0 {
            t.added = t.added.min(added);
        }
    }
    let lists = root.and_then(|d| d.get("Playlists")).and_then(Value::as_array);
    for d in lists.into_iter().flatten().filter_map(Value::as_dictionary) {
        // The whole library, built-in lists, folders and rule-based lists.
        if ["Master", "Distinguished Kind", "Folder", "Smart Info"].iter().any(|k| d.contains_key(k)) {
            continue;
        }
        let items = d.get("Playlist Items").and_then(Value::as_array).into_iter().flatten();
        let ids: Vec<u32> = items.filter_map(|i| found.get(&num(i.as_dictionary()?, "Track ID")).copied()).collect();
        if !ids.is_empty() {
            add_to_named(lib, &text(d, "Name"), &ids);
            report.playlists += 1;
        }
    }
    Ok(report)
}

/// Adds songs to the playlist with this name, leaving out those already in it.
fn add_to_named(lib: &mut Library, name: &str, ids: &[u32]) -> u32 {
    if let Some(p) = lib.playlists.iter_mut().find(|p| p.name == name) {
        for id in ids {
            if !p.tracks.contains(id) {
                p.tracks.push(*id);
            }
        }
        return p.id;
    }
    let id = lib.new_id();
    lib.playlists.push(Playlist { id, name: name.into(), tracks: ids.to_vec() });
    id
}

/// Adds a playlist from an M3U file. Returns its ID, and entries read and found.
pub fn m3u(lib: &mut Library, file: &Path) -> Result<(u32, usize, usize), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("Cannot read {}: {e}", file.display()))?;
    // Old playlists are often not UTF-8; Latin-1 maps byte for byte.
    let text = String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().iter().map(|b| char::from(*b)).collect());
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let folder = file.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let finder = Finder::new(lib);
    let ids: Vec<u32> = lines.iter().filter_map(|l| {
        let l = if l.starts_with("file://") { decode(l) } else { l.to_string() };
        // Entries are often relative to the playlist's own folder.
        finder.find(&format!("{folder}/{l}"), 0, ("", "", ""))
    }).collect();
    if ids.is_empty() {
        return Err("None of the songs in this playlist are in your library.".into());
    }
    let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let (read, matched) = (lines.len(), ids.len());
    Ok((add_to_named(lib, &name, &ids), read, matched))
}

/// Writes a playlist. Songs of a source that is not connected use its last path.
pub fn write_m3u(lib: &Library, playlist: &Playlist, roots: impl Fn(u32) -> PathBuf, file: &Path) -> Result<(), String> {
    let mut out = String::from("#EXTM3U\n");
    for t in playlist.tracks.iter().filter_map(|id| lib.tracks.get(id)) {
        out += &format!("#EXTINF:{},{} - {}\n{}\n", t.millis / 1000, t.artist, t.name(), roots(t.source).join(&t.path).display());
    }
    std::fs::write(file, out).map_err(|e| format!("Cannot write {}: {e}", file.display()))
}
