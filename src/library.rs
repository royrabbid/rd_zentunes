//! Songs, playlists and settings, kept in one JSON file.
use crate::eq::Eq;
use crate::series;
use crate::sources::{Source, Volume};
use crate::tags::Templates;
use crate::text::{fold, now, sort_key};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: u32,
    pub source: u32,
    /// Path inside the source.
    pub path: String,
    /// Empty when there is no such tag: see `name`.
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub genre: String,
    pub composer: String,
    pub year: u32,
    pub track_no: u32,
    pub track_total: u32,
    pub disc: u32,
    pub millis: u64,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub size: u64,
    pub mtime: i64,
    pub added: i64,
    pub last_played: i64,
    pub plays: u32,
    pub rating: u8,
    /// Its box in the list is not ticked: skipped when playing.
    pub unchecked: bool,
    /// Its tags were changed here and are not in the file yet, or cannot be:
    /// reading the file again does not change them.
    pub tagged: bool,
    /// Only in the files of older versions: `Source::hidden` replaced it.
    #[serde(skip_serializing)]
    pub removed: bool,
    /// The source is there but the file is not.
    pub missing: bool,
}

impl Track {
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or("")
    }
    /// What the window calls it: its name tag, or else its file name.
    pub fn name(&self) -> &str {
        if self.title.is_empty() { crate::tags::stem(self.file_name()) } else { &self.title }
    }
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |p| p.0)
    }
    pub fn kind(&self) -> String {
        self.path.rsplit_once('.').map_or(String::new(), |p| p.1.to_uppercase())
    }
    pub fn is_video(&self) -> bool {
        crate::video::is_video(&self.path)
    }
    /// What the window shows under the title. For videos, `album` is the
    /// series, `disc` the season and `track_no` the episode.
    pub fn about(&self) -> String {
        let join = |v: &[String], by: &str| v.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(by);
        if !self.is_video() {
            return join(&[self.artist.clone(), self.album.clone()], " — ");
        }
        let n = |label: &str, n: u32| if n > 0 { format!("{label} {n}") } else { String::new() };
        let place = join(&[n("Season", self.disc), n("Episode", self.track_no)], ", ");
        if self.album.is_empty() { join(&[self.artist.clone(), n("", self.year).trim().into()], " — ") } else { join(&[self.album.clone(), place], " — ") }
    }
    /// Fills a video's tags from its file name.
    pub fn guess_series(&mut self) {
        let g = series::guess(&self.path);
        (self.title, self.album, self.disc, self.track_no) = (g.title, g.series, g.season, g.episode);
        if g.year > 0 {
            self.year = g.year;
        }
    }
    /// Takes over what the user did with this song or video.
    fn inherit(&mut self, old: &Track) {
        (self.id, self.added, self.last_played, self.plays) = (old.id, old.added, old.last_played, old.plays);
        (self.rating, self.unchecked, self.tagged) = (old.rating, old.unchecked, old.tagged);
        // A new file name without a series says less than the old one did.
        let vague = self.is_video() && self.album.is_empty() && !old.album.is_empty();
        if old.tagged || vague {
            let mut o = old.clone();
            if o.title.is_empty() {
                o.title = std::mem::take(&mut self.title);
            }
            (self.title, self.artist, self.album_artist) = (o.title, o.artist, o.album_artist);
            (self.album, self.genre, self.composer) = (o.album, o.genre, o.composer);
            (self.disc, self.track_no, self.year) = (o.disc, o.track_no, o.year);
        }
    }
    /// Songs with the same key belong to the same album, videos to the
    /// same season of a series.
    pub fn album_key(&self) -> String {
        if self.is_video() {
            return if self.album.is_empty() { format!("video/{}/{}", self.source, self.path) } else { format!("series/{}/{}", fold(&self.album), self.disc) };
        }
        let by = if self.album.is_empty() {
            fold(&self.artist)
        } else if self.album_artist.is_empty() {
            // No album artist: the folder keeps compilations together.
            format!("{}/{}", self.source, self.folder())
        } else {
            fold(&self.album_artist)
        };
        format!("{}|{by}", fold(&self.album))
    }
    pub fn matches(&self, words: &[String]) -> bool {
        words.is_empty() || {
            let all = fold(&format!("{}\n{}\n{}\n{}\n{}", self.name(), self.artist, self.album, self.album_artist, self.composer));
            words.iter().all(|w| all.contains(w.as_str()))
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u32,
    pub name: String,
    pub tracks: Vec<u32>,
}

/// Changes to tags. What is None stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub year: Option<u32>,
    pub disc: Option<u32>,
    pub track: Option<u32>,
}

/// Playlists that fill themselves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Auto {
    RecentlyAdded,
    MostPlayed,
}

impl Auto {
    pub const ALL: [Auto; 2] = [Auto::RecentlyAdded, Auto::MostPlayed];

    pub fn name(self) -> &'static str {
        match self {
            Auto::RecentlyAdded => "Recently Added",
            Auto::MostPlayed => "Top 25 Most Played",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Col {
    Name,
    Time,
    Artist,
    Album,
    Genre,
    Rating,
    Plays,
    Year,
    Track,
    Source,
    AlbumArtist,
    Composer,
    BitRate,
    Size,
    Kind,
    Added,
    LastPlayed,
    Disc,
}

impl Col {
    pub const ALL: [Col; 18] = [
        Col::Name, Col::Time, Col::Artist, Col::Album, Col::Genre, Col::Rating, Col::Plays, Col::Year, Col::Track, Col::Source, Col::Disc,
        Col::AlbumArtist, Col::Composer, Col::BitRate, Col::Size, Col::Kind, Col::Added, Col::LastPlayed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Col::Name => "Name",
            Col::Time => "Time",
            Col::Artist => "Artist",
            Col::Album => "Album",
            Col::Genre => "Genre",
            Col::Rating => "Rating",
            Col::Plays => "Plays",
            Col::Year => "Year",
            Col::Track => "Track #",
            Col::Source => "Source",
            Col::AlbumArtist => "Album Artist",
            Col::Composer => "Composer",
            Col::BitRate => "Bit Rate",
            Col::Size => "Size",
            Col::Kind => "Kind",
            Col::Added => "Date Added",
            Col::LastPlayed => "Last Played",
            Col::Disc => "Disc",
        }
    }
    /// Its heading above a list of videos.
    pub fn video_label(self) -> &'static str {
        match self {
            Col::Album => "Series",
            Col::Disc => "Season",
            Col::Track => "Episode",
            c => c.label(),
        }
    }
    pub fn default_width(self) -> f32 {
        match self {
            Col::Name => 210.0,
            Col::Artist | Col::Album | Col::AlbumArtist => 160.0,
            Col::Genre | Col::Source => 100.0,
            Col::Composer | Col::Added | Col::LastPlayed => 120.0,
            Col::Rating => 86.0,
            Col::BitRate | Col::Size => 74.0,
            _ => 56.0,
        }
    }
    pub fn right_aligned(self) -> bool {
        matches!(self, Col::Time | Col::Plays | Col::Year | Col::BitRate | Col::Size)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    List,
    AlbumList,
    #[default]
    Grid,
    CoverFlow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// The usual accent colour: blue.
pub const ACCENT: [u8; 3] = [96, 160, 245];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub view: View,
    /// Lists of videos have a view of their own once one is chosen there.
    pub video_view: Option<View>,
    /// The first artwork of a season has put the videos in groups.
    pub grouped: bool,
    pub browser: bool,
    pub artwork: bool,
    pub columns: Vec<(Col, f32)>,
    pub sort: (Col, bool),
    pub video_columns: Vec<(Col, f32)>,
    pub video_sort: (Col, bool),
    pub grid_size: f32,
    /// Red, green and blue of everything that is highlighted.
    pub accent: [u8; 3],
    /// Templates that make file names from tags, for songs and for videos.
    pub song_names: Templates,
    pub video_names: Templates,
    /// Templates that fill tags from file names.
    pub song_tags: Templates,
    pub video_tags: Templates,
    pub eq: Eq,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.8,
            shuffle: false,
            repeat: Repeat::Off,
            view: View::Grid,
            video_view: None,
            grouped: false,
            browser: true,
            artwork: true,
            columns: Col::ALL[..10].iter().filter(|c| **c != Col::Track).map(|c| (*c, c.default_width())).collect(),
            sort: (Col::Artist, true),
            video_columns: [Col::Name, Col::Time, Col::Album, Col::Disc, Col::Track, Col::Genre, Col::Rating, Col::Plays, Col::Year, Col::Source].map(|c| (c, c.default_width())).to_vec(),
            video_sort: (Col::Album, true),
            grid_size: 140.0,
            accent: ACCENT,
            song_names: Templates::new(&["%6 - %3", "%1 - %3", "%6 - %1 - %3", "%1 - %2 - %6 - %3", "%6. %3"]),
            video_names: Templates::new(&["%2 %Dx%6 - %3", "%2 %Dx%6", "%2 S0%DE%6 - %3", "%2 S0%DE%6", "%6 - %3", "%3 (%4)"]),
            song_tags: Templates::new(&["%6 - %3", "%1 - %3", "%6 - %1 - %3", "%1 - %2 - %6 - %3", "%1 - %2\\%6 - %3", "%1 - %2 (%4)\\%6 - %3", "%1\\%2\\%6 - %3"]),
            video_tags: Templates::new(&["%2 %Dx%6 - %3", "%2 S%DE%6 %3", "%2 S%DE%6", "%2 S%D E%6", "%2 - %6 - %3", "%6 - %3", "%2\\Season %D\\%6 - %3", "%3 (%4)"]),
            eq: Eq::default(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    version: u32,
    next_id: u32,
    settings: Settings,
    sources: Vec<Source>,
    playlists: Vec<Playlist>,
    tracks: Vec<Track>,
}

#[derive(Default)]
pub struct Library {
    pub settings: Settings,
    pub sources: Vec<Source>,
    pub playlists: Vec<Playlist>,
    pub tracks: HashMap<u32, Track>,
    next_id: u32,
}

/// Songs of one album, in order.
#[derive(Clone, Debug)]
pub struct Album {
    pub key: String,
    /// For videos, the series, its season, and how many episodes there are.
    pub title: String,
    pub artist: String,
    pub note: String,
    pub tracks: Vec<u32>,
}

impl Library {
    pub fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    pub fn load(path: &Path) -> Result<Library, String> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Library::default()),
            Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
        };
        let mut f: File = serde_json::from_slice(&bytes).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        f.settings.eq.tidy();
        // The grid became the usual view in version 2. A view chosen since then stays.
        if f.version < 2 {
            f.settings.view = View::Grid;
        }
        // Version 3 understands more names of episodes.
        if f.version < 3 {
            f.tracks.iter_mut().filter(|t| !t.tagged && t.is_video()).for_each(Track::guess_series);
        }
        // Before version 4, episodes without a name were called "Episode 1".
        if f.version < 4 {
            f.tracks.iter_mut().filter(|t| t.is_video() && t.title == format!("Episode {}", t.track_no)).for_each(|t| t.title.clear());
        }
        // Before version 5, the titles inside of videos were not read.
        if f.version < 5 {
            f.tracks.iter_mut().filter(|t| t.is_video() && (t.title.is_empty() || !t.tagged)).for_each(|t| t.mtime = 0);
        }
        let top = f.sources.iter().map(|s| s.id).chain(f.playlists.iter().map(|p| p.id)).chain(f.tracks.iter().map(|t| t.id)).max();
        let mut lib = Library {
            next_id: f.next_id.max(top.unwrap_or(0)),
            settings: f.settings,
            sources: f.sources,
            playlists: f.playlists,
            tracks: f.tracks.into_iter().map(|t| (t.id, t)).collect(),
        };
        let removed: Vec<u32> = lib.tracks.values().filter(|t| t.removed).map(|t| t.id).collect();
        lib.remove(&removed);
        Ok(lib)
    }

    /// Writes a new file first, so a crash cannot leave half a library.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        #[derive(Serialize)]
        struct Out<'a> {
            version: u32,
            next_id: u32,
            settings: &'a Settings,
            sources: &'a [Source],
            playlists: &'a [Playlist],
            tracks: Vec<&'a Track>,
        }
        let mut tracks: Vec<&Track> = self.tracks.values().collect();
        tracks.sort_unstable_by_key(|t| t.id);
        let out = Out { version: 5, next_id: self.next_id, settings: &self.settings, sources: &self.sources, playlists: &self.playlists, tracks };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.new");
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&serde_json::to_vec(&out)?)?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)
        };
        write().map_err(|e| format!("Cannot save {}: {e}", path.display()))
    }

    pub fn source(&self, id: u32) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }

    pub fn source_name(&self, id: u32) -> &str {
        self.source(id).map_or("", |s| s.name.as_str())
    }

    /// Adds one file. Returns the source it now belongs to, which then needs a
    /// scan: the one that covers its folder, or one with only chosen files.
    pub fn add_file(&mut self, folder: &Path, volume: Option<Volume>, name: &str) -> u32 {
        let way = |s: &Source| s.way_to(folder, volume.as_ref());
        let whole = self.sources.iter().filter(|s| s.only.is_none()).find_map(|s| Some((s.id, way(s)?)));
        let found = whole.or_else(|| self.sources.iter().filter(|s| s.only.is_some()).find_map(|s| way(s).filter(String::is_empty).map(|w| (s.id, w))));
        let Some((id, way)) = found else {
            let id = self.new_id();
            let label = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
            self.sources.push(Source { id, name: label, root: folder.into(), volume, only: Some(vec![name.into()]), hidden: Vec::new() });
            return id;
        };
        if let Some(only) = self.sources.iter_mut().find(|s| s.id == id).and_then(|s| s.only.as_mut()).filter(|o| !o.iter().any(|f| f == name)) {
            only.push(name.into());
        }
        // Adding something that was removed puts it back.
        let path = if way.is_empty() { name.to_string() } else { format!("{way}/{name}") };
        self.show(id, &path);
        id
    }

    /// Scans find this file again.
    fn show(&mut self, source: u32, path: &str) {
        self.sources.iter_mut().filter(|s| s.id == source).for_each(|s| s.hidden.retain(|h| h != path));
    }

    /// Adding a folder again brings back what was removed from it. Returns the
    /// source it is in, which then needs a scan, if there was anything.
    pub fn show_folder(&mut self, folder: &Path, volume: Option<&Volume>) -> Option<u32> {
        self.sources.iter_mut().find_map(|s| {
            let way = s.way_to(folder, volume)?;
            let before = s.hidden.len();
            s.hidden.retain(|h| !way.is_empty() && !h.strip_prefix(&way).is_some_and(|r| r.starts_with('/')));
            (s.hidden.len() < before).then_some(s.id)
        })
    }

    /// Moves the files added one by one from inside a new source into it, with
    /// their ratings, tags and playlists. Returns the sources that this ends.
    pub fn absorb(&mut self, into: &Source) -> Vec<u32> {
        let small: Vec<(u32, String)> = self.sources.iter().filter(|s| s.only.is_some() && s.id != into.id).filter_map(|s| Some((s.id, s.way_from(&into.root, into.volume.as_ref())?))).collect();
        for (id, way) in &small {
            for t in self.tracks.values_mut().filter(|t| t.source == *id) {
                t.source = into.id;
                if !way.is_empty() {
                    t.path = format!("{way}/{}", t.path);
                }
            }
        }
        self.sources.retain(|s| !small.iter().any(|x| x.0 == s.id));
        small.into_iter().map(|s| s.0).collect()
    }

    /// Forgets a source, its songs, and their places in playlists.
    pub fn remove_source(&mut self, id: u32) {
        self.sources.retain(|s| s.id != id);
        self.tracks.retain(|_, t| t.source != id);
        for p in &mut self.playlists {
            p.tracks.retain(|t| self.tracks.contains_key(t));
        }
    }

    /// What the scanner needs to skip files that have not changed.
    pub fn known(&self, source: u32) -> HashMap<String, (i64, u64)> {
        // Videos read while libmpv was missing have no length yet.
        let again = |t: &Track| t.millis == 0 && t.is_video() && crate::video::available();
        let of = self.tracks.values().filter(|t| t.source == source && !again(t));
        of.map(|t| (t.path.clone(), (t.mtime, t.size))).collect()
    }

    /// Adds scanned songs, or updates their tags. Ratings, play counts and
    /// playlists stay. A missing file that turns up elsewhere in the source
    /// with the same name and size is the same song, moved.
    pub fn merge(&mut self, source: u32, found: Vec<Track>) {
        let Some(s) = self.source(source) else { return };
        // Removed while the scan was reading it.
        let hidden: HashSet<String> = s.hidden.iter().cloned().collect();
        let mut by_path = HashMap::new();
        let mut lost = HashMap::new();
        for t in self.tracks.values().filter(|t| t.source == source) {
            by_path.insert(t.path.clone(), t.id);
            if t.missing {
                lost.insert((t.file_name().to_string(), t.size), t.id);
            }
        }
        for mut t in found.into_iter().filter(|t| !hidden.contains(&t.path)) {
            let old = by_path.get(&t.path).copied().or_else(|| lost.remove(&(t.file_name().to_string(), t.size)));
            t.source = source;
            t.missing = false;
            if let Some(o) = old.and_then(|id| self.tracks.get(&id)) {
                t.inherit(o);
            } else {
                t.id = self.new_id();
                t.added = now();
            }
            by_path.insert(t.path.clone(), t.id);
            self.tracks.insert(t.id, t);
        }
    }

    /// Marks songs whose files were not there in a complete scan. Songs in
    /// folders that could not be read are left alone. Nothing is deleted.
    /// Returns the albums and seasons that got another key, as `join_moved`.
    pub fn mark_missing(&mut self, source: u32, seen: &HashSet<String>, unreadable: &[String]) -> Vec<(String, String)> {
        let unknown = |path: &str| unreadable.iter().any(|d| path.strip_prefix(d.as_str()).is_some_and(|r| d.is_empty() || r.starts_with('/')));
        for t in self.tracks.values_mut().filter(|t| t.source == source && !unknown(&t.path)) {
            t.missing = !seen.contains(&t.path);
        }
        // A removed file that is gone from the drive needs no hiding.
        self.sources.iter_mut().filter(|s| s.id == source).for_each(|s| s.hidden.retain(|h| seen.contains(h) || unknown(h)));
        self.join_moved()
    }

    /// A song that vanished, and an untouched one that appeared later and is
    /// the same file, was moved or renamed, maybe into another source. Keeps
    /// the old song, with its tags, rating and playlists, at the new place.
    fn join_moved(&mut self) -> Vec<(String, String)> {
        let listed: HashSet<u32> = self.playlists.iter().flat_map(|p| p.tracks.iter().copied()).collect();
        let mut moved = Vec::new();
        // Moved files have the same name and size. Renamed ones have the same
        // size and date, which has to be true for one file only.
        for renamed in [false, true] {
            let key = |t: &Track| {
                let name = if renamed { String::new() } else { format!("{}/{}", t.source, t.file_name()) };
                (name, t.size, if renamed { t.mtime } else { 0 }, t.is_video())
            };
            let mut fresh: HashMap<_, Vec<u32>> = HashMap::new();
            let mut lost: HashMap<_, Vec<u32>> = HashMap::new();
            for t in self.tracks.values().filter(|t| !renamed || t.mtime > 0) {
                if t.missing {
                    lost.entry(key(t)).or_default().push(t.id);
                } else if t.plays == 0 && t.rating == 0 && !t.tagged && !listed.contains(&t.id) {
                    fresh.entry(key(t)).or_default().push(t.id);
                }
            }
            for (k, mut old) in lost {
                let Some(new) = fresh.get_mut(&k) else { continue };
                old.sort_unstable();
                // One that was there before the other vanished is a copy.
                new.retain(|n| *n > old[0]);
                if renamed && (old.len() > 1 || new.len() > 1) {
                    continue;
                }
                new.sort_unstable();
                for id in old {
                    if new.last().is_some_and(|n| *n > id) {
                        let new = self.tracks.remove(&new.pop().unwrap()).unwrap();
                        moved.extend(self.place(id, new));
                    }
                }
            }
        }
        moved
    }

    /// Puts the song `id` where the file `new` is. Whatever the library had
    /// there becomes part of it. Returns its old and new key if they differ.
    pub fn place(&mut self, id: u32, mut new: Track) -> Option<(String, String)> {
        let mut old = self.tracks.get(&id)?.clone();
        let there = self.tracks.values().find(|t| t.id != id && t.source == new.source && t.path == new.path).map(|t| t.id);
        if let Some(t) = there.and_then(|t| self.tracks.remove(&t)) {
            old.plays += t.plays;
            old.rating = old.rating.max(t.rating);
            old.last_played = old.last_played.max(t.last_played);
            for p in self.playlists.iter_mut().flat_map(|p| &mut p.tracks).filter(|p| **p == t.id) {
                *p = id;
            }
        }
        new.inherit(&old);
        new.missing = false;
        self.show(new.source, &new.path);
        let keys = (old.album_key(), new.album_key());
        self.tracks.insert(id, new);
        (keys.0 != keys.1).then_some(keys)
    }

    /// Notes the new paths of files that were renamed here. Returns the old
    /// and new keys of albums and seasons, where they differ.
    pub fn renamed(&mut self, list: &[(u32, String)]) -> Vec<(String, String)> {
        let mut keys = Vec::new();
        for (id, path) in list {
            // Whatever had this name before is gone, or was renamed as well.
            let source = self.tracks.get(id).map(|t| t.source);
            let gone = self.tracks.values().find(|t| Some(t.source) == source && t.path == *path && !list.iter().any(|x| x.0 == t.id)).map(|t| t.id);
            if let Some(gone) = gone {
                self.tracks.remove(&gone);
                self.playlists.iter_mut().for_each(|p| p.tracks.retain(|t| *t != gone));
            }
            source.iter().for_each(|s| self.show(*s, path));
            let Some(t) = self.tracks.get_mut(id) else { continue };
            let (key, old) = (t.album_key(), std::mem::replace(&mut t.path, path.clone()));
            // The tags of a video came from its old name: they stay.
            t.tagged |= t.is_video();
            if key != t.album_key() {
                keys.push((key, t.album_key()));
            }
            let only = self.sources.iter_mut().filter(|s| Some(s.id) == source).find_map(|s| s.only.as_mut());
            if let Some(only) = only {
                // Files that swap names both stay.
                only.retain(|n| *n != old || list.iter().any(|x| x.1 == old));
                if !only.contains(path) {
                    only.push(path.clone());
                }
            }
        }
        keys
    }

    /// Changes the tags of songs and videos in the library. `filetags` then
    /// writes them into the files.
    pub fn tag(&mut self, ids: &[u32], tags: &Tags) {
        for id in ids {
            let Some(t) = self.tracks.get_mut(id) else { continue };
            let text = |to: &mut String, v: &Option<String>| v.iter().for_each(|v| *to = v.trim().into());
            text(&mut t.title, &tags.title);
            text(&mut t.artist, &tags.artist);
            text(&mut t.album_artist, &tags.album_artist);
            text(&mut t.album, &tags.album);
            text(&mut t.genre, &tags.genre);
            text(&mut t.composer, &tags.composer);
            t.disc = tags.disc.unwrap_or(t.disc);
            t.track_no = tags.track.unwrap_or(t.track_no);
            t.year = tags.year.unwrap_or(t.year);
            t.tagged = true;
        }
    }

    /// The tags of a song are now in its file, which has a new date and size.
    /// Not if they were changed again since.
    pub fn stored(&mut self, id: u32, tags: &crate::tags::Values, mtime: i64, size: u64) {
        if let Some(t) = self.tracks.get_mut(&id).filter(|t| crate::tags::values(t) == *tags) {
            (t.tagged, t.mtime, t.size) = (false, mtime, size);
        }
    }

    /// Goes back to the tags from the file and its name. The next scan reads it again.
    pub fn untag(&mut self, ids: &[u32]) {
        for id in ids {
            if let Some(t) = self.tracks.get_mut(id) {
                if t.is_video() {
                    t.guess_series();
                }
                (t.tagged, t.mtime) = (false, 0);
            }
        }
    }

    /// Takes songs and videos out of the library and its playlists. Never
    /// touches their files. Returns the sources that had no other files, which
    /// are gone as well.
    pub fn remove(&mut self, ids: &[u32]) -> Vec<u32> {
        let ids: HashSet<u32> = ids.iter().copied().collect();
        for t in ids.iter().filter_map(|id| self.tracks.remove(id)) {
            let Some(s) = self.sources.iter_mut().find(|s| s.id == t.source) else { continue };
            match &mut s.only {
                Some(only) => only.retain(|n| *n != t.path),
                // Without a file there is nothing to keep out: if it comes
                // back, it is loaded like a new one.
                None if t.missing => {}
                None => s.hidden.push(t.path),
            }
        }
        for p in &mut self.playlists {
            p.tracks.retain(|t| !ids.contains(t));
        }
        let empty: Vec<u32> = self.sources.iter().filter(|s| s.only.as_ref().is_some_and(Vec::is_empty)).map(|s| s.id).collect();
        self.sources.retain(|s| !empty.contains(&s.id));
        empty
    }

    pub fn auto(&self, a: Auto) -> Vec<u32> {
        let recent = now() - 14 * 86400;
        let mut v: Vec<&Track> = self.tracks.values().filter(|t| !t.missing).filter(|t| match a {
            Auto::RecentlyAdded => t.added > recent,
            Auto::MostPlayed => t.plays > 0,
        }).collect();
        v.sort_by_cached_key(|t| {
            let first = match a {
                // Newest day first, with each album kept together.
                Auto::RecentlyAdded => t.added / 86400,
                Auto::MostPlayed => i64::from(t.plays),
            };
            (std::cmp::Reverse(first), album_order(t))
        });
        if a == Auto::MostPlayed {
            v.truncate(25);
        }
        v.iter().map(|t| t.id).collect()
    }

    pub fn sort(&self, ids: &mut [u32], col: Col, ascending: bool) {
        let t = |id: &u32| &self.tracks[id];
        let num = |id: &u32| -> i64 {
            let t = t(id);
            match col {
                Col::Time => t.millis as i64,
                Col::Rating => i64::from(t.rating),
                Col::Plays => i64::from(t.plays),
                Col::Year => i64::from(t.year),
                Col::Track => i64::from(t.disc) * 10_000 + i64::from(t.track_no),
                Col::Disc => i64::from(t.disc),
                Col::BitRate => i64::from(t.bitrate),
                Col::Size => t.size as i64,
                Col::Added => t.added,
                Col::LastPlayed => t.last_played,
                _ => 0,
            }
        };
        let name = |id: &u32| -> String {
            let t = t(id);
            match col {
                Col::Name => sort_key(t.name()),
                Col::Artist => sort_key(&t.artist),
                Col::Album => sort_key(&t.album),
                Col::Genre => sort_key(&t.genre),
                Col::Source => sort_key(self.source_name(t.source)),
                Col::AlbumArtist => sort_key(if t.album_artist.is_empty() { &t.artist } else { &t.album_artist }),
                Col::Composer => sort_key(&t.composer),
                Col::Kind => t.kind(),
                _ => String::new(),
            }
        };
        ids.sort_by_cached_key(|id| album_order(t(id)));
        if ascending {
            ids.sort_by_cached_key(|id| (num(id), name(id)));
        } else {
            ids.sort_by_cached_key(|id| std::cmp::Reverse((num(id), name(id))));
        }
    }

    /// Groups songs into albums, by artist and then title.
    pub fn albums(&self, ids: &[u32]) -> Vec<Album> {
        let mut groups: HashMap<String, Vec<u32>> = HashMap::new();
        for id in ids {
            groups.entry(self.tracks[id].album_key()).or_default().push(*id);
        }
        let mut albums: Vec<Album> = groups.into_iter().map(|(key, mut tracks)| {
            tracks.sort_by_cached_key(|id| {
                let t = &self.tracks[id];
                (t.disc, t.track_no, t.path.clone())
            });
            let first = &self.tracks[&tracks[0]];
            if first.is_video() {
                let n = tracks.len();
                let (title, artist, note) = if first.album.is_empty() {
                    (first.name().to_string(), first.about(), String::new())
                } else {
                    let season = if first.disc > 0 { format!("Season {}", first.disc) } else { String::new() };
                    (first.album.clone(), season, format!("{n} episode{}", if n == 1 { "" } else { "s" }))
                };
                return Album { key, title, artist, note, tracks };
            }
            let artist = if !first.album_artist.is_empty() {
                first.album_artist.clone()
            } else if tracks.iter().all(|t| fold(&self.tracks[t].artist) == fold(&first.artist)) {
                first.artist.clone()
            } else {
                "Various Artists".into()
            };
            let title = if first.album.is_empty() { "Unknown Album".into() } else { first.album.clone() };
            Album { key, title, artist, note: String::new(), tracks }
        }).collect();
        albums.sort_by_cached_key(|a| {
            let t = &self.tracks[&a.tracks[0]];
            let video = t.is_video();
            (if video { sort_key("") } else { sort_key(&a.artist) }, sort_key(&a.title), if video { t.disc } else { 0 }, a.key.clone())
        });
        albums
    }

    pub fn unique_playlist_name(&self, base: &str) -> String {
        let taken = |n: &str| self.playlists.iter().any(|p| p.name == n);
        if !taken(base) {
            return base.into();
        }
        (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap()
    }
}

type AlbumOrder = (String, String, u32, u32, String);

fn album_order(t: &Track) -> AlbumOrder {
    let by = if t.album_artist.is_empty() { &t.artist } else { &t.album_artist };
    (sort_key(by), sort_key(&t.album), t.disc, t.track_no, t.path.clone())
}

/// Where the library is kept. `RD_ZENTUNES_DIR` moves everything elsewhere.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("RD_ZENTUNES_DIR") {
        Some(d) => d.into(),
        None => dirs::data_dir().unwrap_or_else(|| ".".into()).join("rd_zentunes"),
    }
}

pub fn cache_dir() -> PathBuf {
    match std::env::var_os("RD_ZENTUNES_DIR") {
        Some(d) => PathBuf::from(d).join("cache"),
        None => dirs::cache_dir().unwrap_or_else(|| ".".into()).join("rd_zentunes"),
    }
}
