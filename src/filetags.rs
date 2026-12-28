//! Writes the tags of the library into the files of songs and videos.
use crate::library::Track;
use crate::tags::{self, Field, Values, MARK};
use crate::{avi, mkv, scan, video};
use lofty::TextEncoding;
use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::TaggedFile;
use lofty::id3::v2::{CommentFrame, Frame, FrameId, Id3v2Tag, TextInformationFrame, UnsynchronizedTextFrame};
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst, Mp4File};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::{ItemValue, Tag, TagItem, TagType};
use std::borrow::Cow;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// An error with its reasons.
fn say(e: impl std::error::Error) -> String {
    let (mut out, mut next) = (e.to_string(), e.source());
    while let Some(e) = next {
        out += &format!(": {e}");
        next = e.source();
    }
    out
}

/// Where the sound of an MP3 file is, between the tags at its start and end.
fn sound(data: &[u8]) -> &[u8] {
    let mut data = data;
    while let Some(h) = data.first_chunk::<10>().filter(|h| h.starts_with(b"ID3")) {
        let size = h[6..].iter().fold(0, |n, b| n << 7 | usize::from(b & 127));
        data = data.get(10 + size + if h[5] & 16 != 0 { 10 } else { 0 }..).unwrap_or(&[]);
    }
    // Some programs leave empty space that the size does not count.
    data = &data[data.iter().position(|b| *b != 0).unwrap_or(data.len())..];
    loop {
        let n = data.len();
        if n >= 128 && data[n - 128..].starts_with(b"TAG") {
            data = &data[..n - 128];
        } else if n >= 32 && data[n - 32..].starts_with(b"APETAGEX") {
            let size = u32::from_le_bytes(data[n - 20..n - 16].try_into().unwrap()) as usize;
            let start = n.saturating_sub(size);
            let head = start >= 32 && data[start - 32..].starts_with(b"APETAGEX");
            data = &data[..start - if head { 32 } else { 0 }];
        } else if let Some(start) = lyrics3(data) {
            data = &data[..start];
        } else {
            return data;
        }
    }
}

/// Where an old "Lyrics3" block starts, which repeats the title and artist and
/// gets lost here. One with real lyrics counts as sound, so it is never lost.
fn lyrics3(data: &[u8]) -> Option<usize> {
    let rest = data.strip_suffix(b"LYRICS200")?;
    let (rest, size) = rest.split_last_chunk::<6>()?;
    let start = rest.len().checked_sub(std::str::from_utf8(size).ok()?.parse().ok()?)?;
    let block = rest[start..].strip_prefix(b"LYRICSBEGIN")?;
    (!block.windows(3).any(|w| w == b"LYR")).then_some(start)
}

fn end(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// The tags in a video that this app wrote, or else its title.
pub fn of_video(path: &Path) -> Result<Values, String> {
    match end(path).as_str() {
        "mkv" | "webm" => mkv::read(path),
        "avi" => avi::read(path),
        "mp4" | "m4v" | "mov" => std::panic::catch_unwind(|| read_mp4(path)).unwrap_or(Err(String::new())),
        _ => Err(String::new()),
    }
}

/// Whether a title that somebody put into a video is one. Others name a web
/// page, or the kind of copy it is.
pub fn is_title(s: &str) -> bool {
    let low = s.to_lowercase();
    !s.trim().is_empty() && !["www.", "http", ".com", ".org", ".net"].iter().any(|w| low.contains(w)) && !crate::series::is_junk(&low)
}

/// Makes the tags in a file those of the library. Returns the new date and
/// size of the file. `progress` goes up to 1000 while a copy is made.
pub fn write(path: &Path, want: &Values, progress: &AtomicU32) -> Result<(i64, u64), String> {
    // A link stays a link.
    let path = &path.canonicalize().map_err(|e| e.to_string())?;
    if !video::is_video(&path.to_string_lossy()) {
        with_copy(path, progress, |copy| write_song(copy, want), |p| {
            let t = scan::read(p);
            (tags::values(&t), t.millis)
        }, want)?;
    } else {
        match end(path).as_str() {
            "mkv" | "webm" => mkv::write(path, want)?,
            "avi" => avi::write(path, want)?,
            "mp4" | "m4v" | "mov" => with_copy(path, progress, |copy| write_mp4(copy, want), |p| (of_video(p).unwrap_or_default(), 0), &for_video(want))?,
            e => return Err(format!("{} files have no place for tags", e.to_uppercase())),
        }
        if of_video(path) != Ok(for_video(want)) {
            return Err("the tags are not in the file as they should be".into());
        }
    }
    let meta = path.metadata().map_err(|e| e.to_string())?;
    Ok((scan::mtime(&meta), meta.len()))
}

/// Videos have no album artist and composer.
fn for_video(want: &Values) -> Values {
    let mut v = want.clone();
    (v[Field::AlbumArtist as usize], v[Field::Composer as usize]) = Default::default();
    v
}

/// Copies a file in parts, to tell how far it is. Each part is really on the
/// drive before the next, or all of the waiting would come at the end.
fn copy_file(from: &Path, to: &Path, progress: &AtomicU32) -> std::io::Result<()> {
    const PART: u64 = 32 << 20;
    let (from, to) = (std::fs::File::open(from)?, std::fs::File::create(to)?);
    let meta = from.metadata()?;
    to.set_permissions(meta.permissions())?;
    let mut done = 0;
    loop {
        let n = std::io::copy(&mut (&from).take(PART), &mut &to)?;
        done += n;
        if n < PART {
            break;
        }
        to.sync_data()?;
        progress.store((done * 1000 / meta.len().max(1)).min(1000) as u32, Ordering::Relaxed);
    }
    if done == meta.len() { Ok(()) } else { Err(std::io::Error::other("the file changed while it was read")) }
}

/// Changes a copy, and lets it take the place of the file only when the copy
/// has the right tags and still the same length.
fn with_copy(path: &Path, progress: &AtomicU32, change: impl Fn(&Path) -> Result<(), String>, read: impl Fn(&Path) -> (Values, u64), want: &Values) -> Result<(), String> {
    let (have, millis) = read(path);
    if have == *want {
        return Ok(());
    }
    let copy = path.with_file_name(format!(".rd_zentunes-{}-{:?}.{}", std::process::id(), std::thread::current().id(), end(path)));
    let work = || {
        copy_file(path, &copy, progress).map_err(|e| e.to_string())?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| change(&copy))).unwrap_or_else(|_| Err("this file is damaged".into()))?;
        let (now, length) = read(&copy);
        if now != *want || length.abs_diff(millis) > 1500 {
            return Err("this file cannot hold these tags".into());
        }
        if end(path) == "mp3" {
            let read = |p| std::fs::read(p).map_err(|e| e.to_string());
            if sound(&read(path)?) != sound(&read(&copy)?) {
                return Err("writing tags would change the sound of this file".into());
            }
        }
        std::fs::File::open(&copy).and_then(|f| f.sync_all()).map_err(|e| e.to_string())?;
        std::fs::rename(&copy, path).map_err(|e| e.to_string())
    };
    let done = work();
    if done.is_err() {
        let _ = std::fs::remove_file(&copy); // only the copy
    }
    done
}

// ---- Songs, as rd_Media_Tagger does it

fn set(tag: &mut Tag, f: Field, value: &str) {
    let keys: &[ItemKey] = match f {
        Field::Title => &[ItemKey::TrackTitle],
        Field::Artist => &[ItemKey::TrackArtist],
        Field::Album => &[ItemKey::AlbumTitle],
        Field::AlbumArtist => &[ItemKey::AlbumArtist],
        Field::Genre => &[ItemKey::Genre],
        Field::Composer => &[ItemKey::Composer],
        Field::Year => &[ItemKey::RecordingDate, ItemKey::Year],
        Field::Disc => &[ItemKey::DiscNumber],
        Field::Track => &[ItemKey::TrackNumber],
    };
    keys.iter().for_each(|k| tag.remove_key(*k));
    if !value.is_empty() {
        let _ = keys.iter().any(|k| tag.insert(TagItem::new(*k, ItemValue::Text(value.into()))));
    }
}

fn write_song(path: &Path, want: &Values) -> Result<(), String> {
    let have = tags::values(&scan::read(path));
    let probe = Probe::open(path).map_err(say)?.guess_file_type().map_err(|e| e.to_string())?;
    let file: TaggedFile = probe.options(ParseOptions::new().read_properties(false)).read().map_err(say)?;
    let main = file.primary_tag_type();
    // Only what differs, in every tag of the file: the rest stays as it is.
    let mut all: Vec<Tag> = file.tags().to_vec();
    for tag in &mut all {
        Field::ALL.into_iter().filter(|f| have[*f as usize] != want[*f as usize]).for_each(|f| set(tag, f, &want[f as usize]));
    }
    if !all.iter().any(|t| t.tag_type() == main) {
        let mut tag = Tag::new(main);
        Field::ALL.into_iter().for_each(|f| set(&mut tag, f, &want[f as usize]));
        file.tags().iter().flat_map(Tag::pictures).for_each(|p| tag.push_picture(p.clone()));
        all.push(tag);
    }
    let old = version_23(path);
    all.into_iter().try_for_each(|t| save(path, t, old))
}

/// Whether the file has an ID3v2.3 tag, so it can stay that way.
fn version_23(path: &Path) -> bool {
    let mut head = [0; 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"ID3\x03"
}

fn save(path: &Path, mut tag: Tag, old: bool) -> Result<(), String> {
    if tag.is_empty() {
        return tag.tag_type().remove_from_path(path, WriteOptions::new()).map_err(|e| e.to_string());
    }
    let options = WriteOptions::new().use_id3v23(old).lossy_text_encoding(true).implicit_truncation(true);
    if tag.tag_type() != TagType::Id3v2 {
        return tag.save_to_path(path, options).map_err(say);
    }
    // lofty would drop links, and turn "01" into "1".
    let links: Vec<TagItem> = tag.items().filter_map(|i| match i.value() {
        ItemValue::Locator(url) => Some(TagItem::new(i.key(), ItemValue::Text(url.clone()))),
        _ => None,
    }).collect();
    tag.retain(|i| !matches!(i.value(), ItemValue::Locator(_)));
    links.into_iter().for_each(|i| tag.push_unchecked(i));
    let mut numbers = Vec::new();
    for (id, n, total) in [("TRCK", ItemKey::TrackNumber, ItemKey::TrackTotal), ("TPOS", ItemKey::DiscNumber, ItemKey::DiscTotal)] {
        if let Some(n) = tag.get_string(n) {
            let total = tag.get_string(total).filter(|t| t.parse::<u32>().is_ok_and(|t| t > 0)).map(|t| format!("/{t}")).unwrap_or_default();
            numbers.push((id, format!("{n}{total}")));
        }
    }
    let mut id3 = Id3v2Tag::new();
    for mut frame in Id3v2Tag::from(tag) {
        // Some programs wrote comments without a proper language, which lofty
        // refuses. They keep their text, and none replaces another.
        for spare in [None, Some(*b"und"), Some(*b"mis"), Some(*b"zxx")] {
            let (Frame::Comment(CommentFrame { language, .. }) | Frame::UnsynchronizedText(UnsynchronizedTextFrame { language, .. })) = &mut frame else { break };
            if let Some(l) = spare {
                *language = l;
            }
            if language.iter().all(u8::is_ascii_alphabetic) && !(&id3).into_iter().any(|f| *f == frame) {
                break;
            }
        }
        id3.insert(frame);
    }
    for (id, text) in numbers {
        id3.insert(Frame::Text(TextInformationFrame::new(FrameId::Valid(id.into()), TextEncoding::UTF8, text)));
    }
    id3.save_to_path(path, options).map_err(say)
}

// ---- MP4 videos, with the fields for TV shows

const TEXTS: [(Field, [u8; 4]); 5] = [(Field::Title, *b"\xa9nam"), (Field::Artist, *b"\xa9ART"), (Field::Album, *b"tvsh"), (Field::Genre, *b"\xa9gen"), (Field::Year, *b"\xa9day")];
const NUMBERS: [(Field, [u8; 4]); 2] = [(Field::Disc, *b"tvsn"), (Field::Track, *b"tves")];

fn mark() -> AtomIdent<'static> {
    AtomIdent::Freeform { mean: Cow::Borrowed("com.rd_zentunes"), name: Cow::Borrowed(MARK) }
}

fn open_mp4(path: &Path) -> Option<Mp4File> {
    Mp4File::read_from(&mut std::fs::File::open(path).ok()?, ParseOptions::new().read_properties(false)).ok()
}

fn read_mp4(path: &Path) -> Result<Values, String> {
    let file = open_mp4(path).ok_or("")?;
    let list = file.ilst().ok_or("")?;
    let get = |id| list.get(&AtomIdent::Fourcc(id)).and_then(|a| a.data().next());
    let mut v = Values::default();
    for (f, id) in TEXTS {
        if let Some(AtomData::UTF8(s)) = get(id) {
            v[f as usize].clone_from(s);
        }
    }
    for (f, id) in NUMBERS {
        v[f as usize] = match get(id) {
            Some(AtomData::SignedInteger(n)) => n.to_string(),
            Some(AtomData::UnsignedInteger(n)) => n.to_string(),
            _ => String::new(),
        };
    }
    if list.get(&mark()).is_some() { Ok(v) } else { Err(std::mem::take(&mut v[0])) }
}

fn write_mp4(path: &Path, want: &Values) -> Result<(), String> {
    let mut list = open_mp4(path).ok_or("this file is damaged")?.ilst().cloned().unwrap_or_else(Ilst::new);
    let ours = list.get(&mark()).is_some();
    let atom = |id, value: &str, number: bool| {
        let data = if number { AtomData::SignedInteger(value.parse().unwrap_or(0)) } else { AtomData::UTF8(value.into()) };
        Atom::new(id, data)
    };
    for ((f, id), number) in TEXTS.into_iter().map(|t| (t, false)).chain(NUMBERS.into_iter().map(|n| (n, true))) {
        let value = &want[f as usize];
        if !value.is_empty() {
            list.replace_atom(atom(AtomIdent::Fourcc(id), value, number));
        } else if ours {
            list.remove(&AtomIdent::Fourcc(id)).for_each(drop);
        }
    }
    list.replace_atom(atom(mark(), "1", false));
    list.save_to_path(path, WriteOptions::new()).map_err(|e| e.to_string())
}

/// Takes over the tags from a file.
pub fn take(t: &mut Track, v: Values) {
    let n = |f: Field| v[f as usize].parse().unwrap_or(0);
    (t.year, t.disc, t.track_no) = (n(Field::Year), n(Field::Disc), n(Field::Track));
    [t.title, t.artist, t.album, t.album_artist, t.genre, t.composer, ..] = v;
}
