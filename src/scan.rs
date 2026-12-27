//! Finds the songs and videos in a source and reads their tags. Never writes to it.
use crate::library::Track;
use crate::sources::Source;
use lofty::config::{ParseOptions, ParsingMode};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;
use crate::video;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub const EXTENSIONS: &[&str] = &["mp3", "m4a", "m4b", "aac", "flac", "ogg", "oga", "wav", "aif", "aiff"];

pub enum Msg {
    /// Files looked at so far.
    Progress(u32, usize),
    Found(u32, Vec<Track>),
    Done {
        source: u32,
        seen: HashSet<String>,
        /// Folders that could not be read, inside the source.
        unreadable: Vec<String>,
        /// False if the scan was stopped or the source went away.
        complete: bool,
    },
}

pub fn mtime(meta: &std::fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

fn wanted(name: &str) -> bool {
    !name.starts_with('.') && !matches!(name, "$RECYCLE.BIN" | "System Volume Information" | "lost+found")
}

pub fn start(source: Source, root: PathBuf, known: HashMap<String, (i64, u64)>, stop: Arc<AtomicBool>, tx: Sender<Msg>, wake: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        run(&source, &root, &known, &stop, &tx, &wake);
        wake();
    });
}

pub fn run(source: &Source, root: &Path, known: &HashMap<String, (i64, u64)>, stop: &AtomicBool, tx: &Sender<Msg>, wake: &dyn Fn()) {
    let id = source.id;
    let inner = |p: &Path| p.strip_prefix(root).ok().and_then(|p| p.to_str()).map(str::to_string);
    let hidden: HashSet<&str> = source.hidden.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let mut unreadable = Vec::new();
    let mut batch = Vec::new();
    let mut probe = video::Probe::default();
    let mut last = std::time::Instant::now();
    let walk = walkdir::WalkDir::new(root).follow_links(true).max_depth(if source.only.is_some() { 1 } else { usize::MAX }).into_iter();
    for entry in walk.filter_entry(|e| e.depth() == 0 || wanted(&e.file_name().to_string_lossy())) {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                // An unreadable name counts as the whole source, to be safe.
                unreadable.push(e.path().and_then(inner).unwrap_or_default());
                continue;
            }
        };
        let path = entry.path();
        let is_song = path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)));
        let is_video = !is_song && video::is_video(&entry.file_name().to_string_lossy());
        if !(is_song || is_video) || !entry.file_type().is_file() {
            continue;
        }
        let Some(rel) = inner(path) else { continue };
        if source.only.as_ref().is_some_and(|o| !o.contains(&rel)) {
            continue;
        }
        if hidden.contains(rel.as_str()) {
            seen.insert(rel);
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            unreadable.push(rel);
            continue;
        };
        let mtime = mtime(&meta);
        if known.get(&rel) != Some(&(mtime, meta.len())) {
            if is_video && !video::is_really_video(path) {
                continue;
            }
            let mut t = if is_video { read_video(path, &rel, &mut probe) } else { read(path) };
            (t.path, t.mtime, t.size) = (rel.clone(), mtime, meta.len());
            batch.push(t);
        }
        seen.insert(rel);
        if last.elapsed().as_millis() > 700 {
            let _ = tx.send(Msg::Progress(id, seen.len()));
            if !batch.is_empty() {
                let _ = tx.send(Msg::Found(id, std::mem::take(&mut batch)));
            }
            wake();
            last = std::time::Instant::now();
        }
    }
    if !batch.is_empty() {
        let _ = tx.send(Msg::Found(id, batch));
    }
    // A drive pulled out half way looks like a folder with fewer files.
    let complete = !stop.load(Ordering::Relaxed) && source.locate().as_deref() == Some(root);
    let _ = tx.send(Msg::Done { source: id, seen, unreadable, complete });
}

/// Reads one file's tags. What has no name tag is shown with its file name.
pub fn read(path: &Path) -> Track {
    // Strict first; damaged files get a more forgiving second look.
    let tags = |options: ParseOptions| std::panic::catch_unwind(|| read_tags(path, options)).ok().flatten();
    let mut base = ParseOptions::new().read_cover_art(false);
    let mut relaxed = base.parsing_mode(ParsingMode::Relaxed);
    let no_audio = relaxed.read_properties(false);
    let mut t = tags(base).or_else(|| tags(relaxed)).or_else(|| tags(no_audio)).unwrap_or_default();
    if t.millis == 0 {
        let length = std::panic::catch_unwind(|| crate::player::length(path)).ok().flatten();
        t.millis = length.map_or(0, |d| d.as_millis() as u64);
    }
    t
}

/// Reads a single song or video that is at `rel` in its source.
pub fn one(path: &Path, rel: &str, source: u32) -> std::io::Result<Track> {
    let meta = path.metadata()?;
    let mut t = if video::is_video(rel) { read_video(path, rel, &mut video::Probe::default()) } else { read(path) };
    t.mtime = mtime(&meta);
    (t.path, t.size, t.source) = (rel.into(), meta.len(), source);
    Ok(t)
}

/// The tags of videos are those that this app wrote into them. In others, the
/// title in the file counts, and the rest comes from the file name.
fn read_video(path: &Path, rel: &str, probe: &mut video::Probe) -> Track {
    let options = ParseOptions::new().read_cover_art(false);
    let mut t = std::panic::catch_unwind(|| read_tags(path, options)).ok().flatten().unwrap_or_default();
    t.path = rel.into();
    t.guess_series();
    match crate::filetags::of_video(path) {
        Ok(v) => crate::filetags::take(&mut t, v),
        Err(title) if crate::filetags::is_title(&title) => t.title = title.trim().into(),
        Err(_) => {}
    }
    if t.millis == 0 {
        t.millis = probe.millis(path);
    }
    t
}

fn read_tags(path: &Path, options: ParseOptions) -> Option<Track> {
    let file = Probe::open(path).ok()?.options(options).guess_file_type().ok()?.read().ok()?;
    let p = file.properties();
    let mut t = Track {
        millis: p.duration().as_millis() as u64,
        bitrate: p.audio_bitrate().or(p.overall_bitrate()).unwrap_or(0),
        sample_rate: p.sample_rate().unwrap_or(0),
        ..Default::default()
    };
    // The main tag first; older ones only fill the gaps.
    let mut tags: Vec<&Tag> = file.primary_tag().into_iter().collect();
    tags.extend(file.tags().iter().filter(|x| Some(x.tag_type()) != file.primary_tag().map(Tag::tag_type)));
    for tag in tags {
        let text = |dst: &mut String, v: Option<&str>| {
            if let (true, Some(v)) = (dst.is_empty(), v) {
                *dst = v.trim_matches(|c: char| c.is_whitespace() || c == '\0').replace(['\n', '\r', '\0'], " ");
            }
        };
        text(&mut t.title, tag.title().as_deref());
        text(&mut t.artist, tag.artist().as_deref());
        text(&mut t.album, tag.album().as_deref());
        text(&mut t.genre, tag.genre().as_deref());
        text(&mut t.album_artist, tag.get_string(ItemKey::AlbumArtist));
        text(&mut t.composer, tag.get_string(ItemKey::Composer));
        let number = |dst: &mut u32, v: Option<u32>| {
            if *dst == 0 {
                *dst = v.unwrap_or(0);
            }
        };
        number(&mut t.year, tag.date().map(|d| u32::from(d.year)));
        number(&mut t.track_no, tag.track());
        number(&mut t.track_total, tag.track_total());
        number(&mut t.disc, tag.disk());
    }
    Some(t)
}
