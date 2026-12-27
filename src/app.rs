//! Application state, and the commands that change it.
use crate::paint;
use crate::stage::{Deck, Screen};
use crate::tagger::{Form, Turn};
use eframe::egui::{self, Key, Modifiers, ViewportCommand};
use rd_zentunes::art::{self, Cover, Loader};
use rd_zentunes::eq::{self, Eq, Preset};
use rd_zentunes::library::{self, Album, Auto, Col, Library, Playlist, Repeat, Tags, Track, View};
use rd_zentunes::player::Event;
use rd_zentunes::queue::Queue;
use rd_zentunes::sources::{self, Source};
use rd_zentunes::text::{self, fold};
use rd_zentunes::tags::{self, Templates, Values};
use rd_zentunes::{filetags, import, rename, scan, video};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nav {
    /// All music.
    All,
    Videos,
    /// Songs and videos whose files are gone.
    NotFound,
    Source(u32),
    Auto(Auto),
    Playlist(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Source,
    /// Songs and videos, one by one.
    Files,
    /// A picture for `art_for`.
    Art,
    Relocate(u32),
    /// The file of a song that was not found.
    Locate(u32),
    Xml,
    M3u,
    Export(u32),
    /// An equalizer preset, from a file and to one.
    LoadPreset,
    StorePreset,
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Pick(Pick),
    AskRemoveSource(u32),
    RemoveSource(u32),
    Rescan(Option<u32>),
    Rename(Nav),
    NewPlaylist(Vec<u32>),
    AskDeletePlaylist(u32),
    DeletePlaylist(u32),
    AddTo(u32, Vec<u32>),
    RemoveFromPlaylist,
    AskRemove(Vec<u32>),
    /// From the library only. The files stay.
    Remove(Vec<u32>),
    MoveTo(Vec<u32>, usize),
    Go(Nav),
    View(View),
    Browse(usize, Option<String>),
    Sort(Option<Col>),
    ToggleCol(Col),
    Width(Col, f32),
    OpenAlbum(Option<String>),
    Click(usize, Modifiers),
    Select(Vec<u32>),
    SelectAll,
    PlayAt(usize),
    PlayAll(Vec<u32>),
    PlayNext(Vec<u32>),
    PlayPause,
    Next,
    Previous,
    Seek(f32),
    Volume(f32),
    Shuffle,
    Repeat,
    ShowCurrent,
    Rate(Vec<u32>, u8),
    Check(Vec<u32>, bool),
    Info(u32),
    EditTags(Vec<u32>),
    Tag(Vec<(u32, Tags)>),
    /// Renames files on the drive, to these paths in their sources.
    RenameFiles(Vec<(u32, String)>, Turn),
    /// Keeps the list of templates.
    Templates { extract: bool, video: bool, set: Templates },
    /// Pictures for albums and seasons, by their keys.
    ChooseArt(Vec<String>),
    FrameArt(Vec<String>),
    ResetArt(Vec<String>),
    /// Back to the tags in the files.
    Untag(Vec<u32>),
    Reveal(u32),
    /// Shows the playing video large, or the list.
    Watch(bool),
    Fullscreen(bool),
    /// Next subtitles ("sub") or sound track ("audio").
    Cycle(&'static str),
    Eq(Eq),
    ToggleEq,
    SavePreset,
    ToggleBrowser,
    ToggleArtwork,
    GridSize(f32),
    /// Red, green and blue of everything that is highlighted.
    Accent([u8; 3]),
    Preferences,
    About,
    Quit,
}

pub enum Dialog {
    Message(String, String),
    Confirm(String, String, &'static str, Cmd),
    Rename(Nav, String),
    Info(u32),
    Tags(Box<Form>),
    /// The name for an equalizer preset.
    SavePreset(String),
    Preferences,
    About,
}

/// Songs being dragged.
pub struct Songs(pub Vec<u32>);

struct Texture {
    handle: egui::TextureHandle,
    used: Cell<u64>,
}

pub struct Art {
    loader: Loader,
    rx: Receiver<Cover>,
    textures: HashMap<u64, Texture>,
    pending: HashSet<u64>,
    none: HashSet<u64>,
}

pub struct Scan {
    stop: Arc<AtomicBool>,
    pub files: usize,
}

struct Watch {
    root: Option<PathBuf>,
    heard: Instant,
    /// The check stops when this is dropped.
    _alive: Arc<()>,
}

/// How long the full progress bar stays when all is done.
const FINISHED_SHOWN: Duration = Duration::from_millis(3000);

fn files(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{} files", text::thousands(n)) }
}

/// Writes tags into files, one after the other.
struct Writer {
    jobs: Option<Sender<(u32, PathBuf, Values)>>,
    done: Receiver<(u32, Values, Result<(i64, u64), String>)>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The files that are still to be written.
    left: Vec<u32>,
    /// How many there were when the first of them began, or were added since.
    total: usize,
    /// How far the file being written is, up to 1000.
    part: Arc<AtomicU32>,
    failed: Vec<String>,
}

impl Writer {
    fn new(ctx: egui::Context) -> Self {
        let (jobs, todo) = channel::<(u32, PathBuf, Values)>();
        let (tx, done) = channel();
        let part = Arc::new(AtomicU32::new(0));
        let now = part.clone();
        let thread = std::thread::spawn(move || {
            for (id, path, tags) in todo {
                now.store(0, Ordering::Relaxed);
                let r = filetags::write(&path, &tags, &now);
                now.store(0, Ordering::Relaxed);
                let _ = tx.send((id, tags, r));
                ctx.request_repaint();
            }
        });
        Writer { jobs: Some(jobs), done, thread: Some(thread), left: Vec::new(), total: 0, part, failed: Vec::new() }
    }
}

/// News about the artwork of an album or season.
enum Artwork {
    Chosen(Result<(), String>),
    /// Whether there is one in the folder of the season.
    Folder(bool),
}

pub struct App {
    pub ctx: egui::Context,
    file: PathBuf,
    pub lib: Library,
    pub player: Deck,
    pub eq: Arc<eq::Shared>,
    /// When the equalizer last changed for the video player, and if it has to.
    eq_sent: (Instant, bool),
    pub show_eq: bool,
    /// The name typed for a preset that goes to a file.
    pub preset_name: String,
    pub screen: Option<Screen>,
    /// The video is shown large, instead of the list.
    pub watching: bool,
    pub fullscreen: bool,
    awake: Instant,
    pub queue: Queue,
    pub playing: Option<u32>,
    failures: u32,
    pub art: RefCell<Art>,
    /// What the picture being chosen is for.
    art_for: Vec<String>,
    art_tx: Sender<(String, Artwork)>,
    art_rx: Receiver<(String, Artwork)>,

    watches: HashMap<u32, Watch>,
    watch_tx: Sender<(u32, Option<PathBuf>)>,
    watch_rx: Receiver<(u32, Option<PathBuf>)>,
    pub scans: HashMap<u32, Scan>,
    scan_tx: Sender<scan::Msg>,
    scan_rx: Receiver<scan::Msg>,
    writer: Writer,
    /// What was done to files a moment ago.
    finished: Option<(String, Instant)>,
    pick_tx: Sender<(Pick, PathBuf)>,
    pick_rx: Receiver<(Pick, PathBuf)>,

    pub nav: Nav,
    /// The list holds only videos.
    pub videos: bool,
    pub search: String,
    /// Chosen genre, artist and album in the column browser.
    pub filter: [Option<String>; 3],
    pub columns: [Vec<String>; 3],
    /// A playlist's own order, until a column header is clicked.
    pub list_sort: Option<(Col, bool)>,
    pub open_album: Option<String>,
    pub rows: Arc<Vec<u32>>,
    pub albums: Arc<Vec<Album>>,
    pub summary: String,
    pub selection: HashSet<u32>,
    pub cursor: usize,
    pub scroll_to: Cell<Option<usize>>,
    /// Which bar is being dragged, and to where.
    pub scrub: Cell<Option<(&'static str, f32)>>,
    pub flow: Cell<f32>,
    pub flow_target: Cell<usize>,
    pub focus_search: bool,
    stale: bool,

    unsaved: bool,
    /// Not to wait with saving, except while the mouse is still choosing.
    save_now: bool,
    saved: Instant,
    save_failed: bool,
    pub dialog: Option<Dialog>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        let ctx = &cc.egui_ctx;
        paint::setup(ctx);
        let file = library::data_dir().join("library.json");
        let mut dialog = None;
        let lib = Library::load(&file).unwrap_or_else(|e| {
            // Keep the unreadable file: it may still be rescued by hand.
            let kept = file.with_extension(format!("unreadable-{}.json", text::now()));
            let moved = std::fs::rename(&file, &kept).is_ok();
            let place = if moved { format!("\n\nThe file was kept as {}.", kept.display()) } else { String::new() };
            dialog = Some(Dialog::Message("Your library could not be opened".into(), format!("{e}{place}\n\nStarting with an empty library.")));
            Library::default()
        });
        paint::set_accent(ctx, lib.settings.accent);
        let wake = |ctx: &egui::Context| {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        let (watch_tx, watch_rx) = channel();
        let (scan_tx, scan_rx) = channel();
        let (pick_tx, pick_rx) = channel();
        let (art_tx, art_rx) = channel();
        let (chosen_tx, chosen_rx) = channel();
        let art = Art {
            loader: Loader::new(library::cache_dir().join("covers"), art_dir(), art_tx, wake(ctx)),
            rx: art_rx,
            textures: HashMap::new(),
            pending: HashSet::new(),
            none: HashSet::new(),
        };
        let eq = eq::Shared::new(&lib.settings.eq);
        let mut app = App {
            player: Deck::new(cc, lib.settings.volume, eq.clone()),
            eq,
            eq_sent: (Instant::now(), true),
            show_eq: false,
            preset_name: String::new(),
            screen: None,
            watching: false,
            fullscreen: false,
            awake: Instant::now(),
            ctx: ctx.clone(),
            file,
            lib,
            queue: Queue::default(),
            playing: None,
            failures: 0,
            art: RefCell::new(art),
            art_for: Vec::new(),
            art_tx: chosen_tx,
            art_rx: chosen_rx,
            watches: HashMap::new(),
            watch_tx,
            watch_rx,
            scans: HashMap::new(),
            writer: Writer::new(cc.egui_ctx.clone()),
            finished: None,
            scan_tx,
            scan_rx,
            pick_tx,
            pick_rx,
            nav: Nav::All,
            videos: false,
            search: String::new(),
            filter: Default::default(),
            columns: Default::default(),
            list_sort: None,
            open_album: None,
            rows: Arc::default(),
            albums: Arc::default(),
            summary: String::new(),
            selection: HashSet::new(),
            cursor: 0,
            scroll_to: Cell::new(None),
            scrub: Cell::new(None),
            flow: Cell::new(0.0),
            flow_target: Cell::new(0),
            focus_search: false,
            stale: true,
            unsaved: false,
            save_now: false,
            saved: Instant::now(),
            save_failed: false,
            dialog,
        };
        for s in app.lib.sources.clone() {
            app.watch(s);
        }
        app
    }

    // ---- Sources

    fn watch(&mut self, source: Source) {
        let ctx = self.ctx.clone();
        let id = source.id;
        let alive = sources::watch(source, self.watch_tx.clone(), move || ctx.request_repaint());
        self.watches.insert(id, Watch { root: None, heard: Instant::now(), _alive: alive });
    }

    /// The source's folder, if it is connected.
    pub fn root(&self, source: u32) -> Option<&Path> {
        self.watches.get(&source)?.root.as_deref()
    }

    pub fn available(&self, t: &Track) -> bool {
        !t.missing && self.root(t.source).is_some()
    }

    fn path(&self, t: &Track) -> Option<PathBuf> {
        Some(self.root(t.source)?.join(&t.path))
    }

    fn poll_sources(&mut self) {
        while let Ok((id, root)) = self.watch_rx.try_recv() {
            let Some(w) = self.watches.get_mut(&id) else { continue };
            w.heard = Instant::now();
            if w.root == root {
                continue;
            }
            w.root = root.clone();
            match root {
                Some(r) => {
                    if let Some(s) = self.lib.sources.iter_mut().find(|s| s.id == id && s.root != r) {
                        s.root = r;
                        self.unsaved = true;
                    }
                    self.art.borrow_mut().none.clear();
                    self.rescan(id);
                }
                None => self.stop_scan(id),
            }
        }
        // A dead network drive does not say so: its check just never returns.
        let silent: Vec<u32> = self.watches.iter().filter(|(_, w)| w.root.is_some() && w.heard.elapsed().as_secs() > 10).map(|(id, _)| *id).collect();
        for id in silent {
            self.watches.get_mut(&id).unwrap().root = None;
            self.stop_scan(id);
        }
    }

    fn stop_scan(&mut self, id: u32) {
        if let Some(s) = self.scans.get(&id) {
            s.stop.store(true, Ordering::Relaxed);
        }
    }

    fn rescan(&mut self, id: u32) {
        let (Some(source), Some(root)) = (self.lib.source(id).cloned(), self.root(id).map(Path::to_path_buf)) else { return };
        if self.scans.contains_key(&id) {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.scans.insert(id, Scan { stop: stop.clone(), files: 0 });
        let ctx = self.ctx.clone();
        scan::start(source, root, self.lib.known(id), stop, self.scan_tx.clone(), move || ctx.request_repaint());
    }

    fn poll_scans(&mut self) {
        while let Ok(m) = self.scan_rx.try_recv() {
            match m {
                scan::Msg::Progress(id, n) => {
                    if let Some(s) = self.scans.get_mut(&id) {
                        s.files = n;
                    }
                }
                scan::Msg::Found(id, tracks) => {
                    self.lib.merge(id, tracks);
                    self.changed();
                }
                scan::Msg::Done { source, seen, unreadable, complete } => {
                    let stopped = self.scans.remove(&source).is_some_and(|s| s.stop.load(Ordering::Relaxed));
                    if complete {
                        let moved = self.lib.mark_missing(source, &seen, &unreadable);
                        self.move_art(moved);
                        self.leave_empty();
                        self.changed();
                        self.look_for_art(source);
                    }
                    if (stopped || !complete) && self.root(source).is_some() {
                        // It came back, or got more files, while this one was finishing.
                        self.rescan(source);
                    }
                }
            }
        }
    }

    /// Finds artwork that was put into the folders of seasons.
    fn look_for_art(&self, source: u32) {
        let mut seasons = HashMap::new();
        for t in self.lib.tracks.values().filter(|t| t.source == source && t.is_video() && !t.album.is_empty() && !t.missing) {
            if let std::collections::hash_map::Entry::Vacant(e) = seasons.entry(t.album_key())
                && let Some(p) = self.path(t)
            {
                e.insert((p, t.album.clone(), t.disc));
            }
        }
        let (tx, ctx) = (self.art_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            for (key, (path, series, season)) in seasons {
                let found = path.parent().is_some_and(|d| art::season_picture(d, &series, season).is_some());
                let _ = tx.send((key, Artwork::Folder(found)));
            }
            ctx.request_repaint();
        });
    }

    fn add_source(&mut self, root: PathBuf) {
        let volume = sources::volume_of(&root);
        if let Some(id) = self.lib.show_folder(&root, volume.as_ref()) {
            // One that is running still passes over these files: it starts over.
            self.stop_scan(id);
            self.rescan(id);
            self.nav = Nav::Source(id);
            self.reset_view();
            self.changed();
            return;
        }
        if let Some(s) = self.lib.sources.iter().filter(|s| s.only.is_none()).find(|s| s.overlaps(&root, volume.as_ref())) {
            let text = format!("“{}” already covers {}, or is inside it.\n\nEach song should come from only one source.", s.name, root.display());
            self.dialog = Some(Dialog::Message("This folder is already in your library".into(), text));
            return;
        }
        let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
        let source = Source { id: self.lib.new_id(), name, root, volume, only: None, hidden: Vec::new() };
        self.nav = Nav::Source(source.id);
        self.lib.sources.push(source.clone());
        for old in self.lib.absorb(&source) {
            self.stop_scan(old);
            self.watches.remove(&old);
        }
        self.watch(source);
        self.reset_view();
        self.changed();
    }

    /// Adds one song or video, without the rest of its folder.
    fn add_file(&mut self, path: &Path) {
        let known = |n: &str| video::is_video(n) || n.rsplit_once('.').is_some_and(|(_, e)| scan::EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)));
        let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()).filter(|n| known(n))) else {
            self.dialog = Some(Dialog::Message("This file cannot be added".into(), format!("{}\n\nIt is not a kind of music or video that can be played.", path.display())));
            return;
        };
        let id = self.lib.add_file(folder, sources::volume_of(folder), name);
        if self.watches.contains_key(&id) {
            // One that is running does not know about this file: it starts over.
            self.stop_scan(id);
            self.rescan(id);
        } else if let Some(s) = self.lib.source(id).cloned() {
            self.watch(s);
        }
        self.nav = if video::is_video(name) { Nav::Videos } else { Nav::All };
        self.watching = false;
        self.search.clear();
        self.reset_view();
        self.changed();
    }

    /// Gives a song that was not found its file back, under whatever name.
    fn locate(&mut self, id: u32, path: &Path) {
        let Some(t) = self.lib.tracks.get(&id) else { return };
        let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return };
        let song = name.rsplit_once('.').is_some_and(|(_, e)| scan::EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)));
        if video::is_video(name) != t.is_video() || !(song || t.is_video()) {
            let text = format!("“{}” is a {}, and this file is not:\n{}", t.name(), if t.is_video() { "video" } else { "song" }, path.display());
            self.dialog = Some(Dialog::Message("This file does not fit".into(), text));
            return;
        }
        let inside = |s: &Source| {
            let rel = path.strip_prefix(self.root(s.id)?).ok()?.to_str()?.to_string();
            s.only.as_ref().is_none_or(|o| o.contains(&rel)).then_some((s.id, rel))
        };
        let place = self.lib.sources.iter().find_map(inside);
        // A file outside of all sources is added like any single file.
        let new = place.is_none();
        let (source, rel) = place.unwrap_or_else(|| (self.lib.add_file(folder, sources::volume_of(folder), name), name.to_string()));
        match scan::one(path, &rel, source) {
            Ok(found) => {
                let moved = self.lib.place(id, found);
                self.move_art(moved.into_iter().collect());
            }
            Err(e) => self.dialog = Some(Dialog::Message("This file cannot be read".into(), e.to_string())),
        }
        if new && self.watches.contains_key(&source) {
            self.stop_scan(source);
            self.rescan(source);
        } else if new && let Some(s) = self.lib.source(source).cloned() {
            self.watch(s);
        }
        self.leave_empty();
        self.changed();
    }

    /// Puts the tags of the library into the files of these.
    fn write_tags(&mut self, ids: &[u32]) {
        for t in ids.iter().filter_map(|id| self.lib.tracks.get(id)) {
            match self.path(t).filter(|_| !t.missing) {
                Some(p) => {
                    if let Some(jobs) = &self.writer.jobs {
                        let _ = jobs.send((t.id, p, tags::values(t)));
                        self.writer.left.push(t.id);
                        self.writer.total += 1;
                    }
                }
                None => self.writer.failed.push(format!("{}: the file is not there now", t.file_name())),
            }
        }
    }

    fn poll_writer(&mut self) {
        while let Ok((id, tags, done)) = self.writer.done.try_recv() {
            if let Some(i) = self.writer.left.iter().position(|x| *x == id) {
                self.writer.left.remove(i);
            }
            match done {
                Ok((mtime, size)) => self.lib.stored(id, &tags, mtime, size),
                Err(e) => self.writer.failed.push(format!("{}: {e}", self.lib.tracks.get(&id).map_or("", |t| t.file_name()))),
            }
            self.unsaved = true;
            if self.writer.left.is_empty() {
                let n = std::mem::take(&mut self.writer.total);
                if self.writer.failed.is_empty() {
                    self.finished = Some((format!("Tags saved in {}", files(n)), Instant::now()));
                }
            }
        }
        if !self.writer.left.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        } else if let Some((_, t)) = &self.finished {
            match FINISHED_SHOWN.checked_sub(t.elapsed()) {
                Some(rest) => self.ctx.request_repaint_after(rest),
                None => self.finished = None,
            }
        }
        if self.writer.left.is_empty() && !self.writer.failed.is_empty() && self.dialog.is_none() {
            let failed = std::mem::take(&mut self.writer.failed);
            let more = if failed.len() > 8 { format!("\n… and {} more", failed.len() - 8) } else { String::new() };
            let text = format!("{}{more}\n\nThese tags are only in your library. Open the tag editor and press Save to try again.", failed.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
            self.dialog = Some(Dialog::Message("Some tags are not in their files".into(), text));
        }
    }

    /// What is being done to files, or was just finished, and how far it is, up to 1.
    pub fn progress(&self) -> Option<(String, f32)> {
        let w = &self.writer;
        if w.left.is_empty() {
            return self.finished.as_ref().map(|f| (f.0.clone(), 1.0));
        }
        let done = w.total.saturating_sub(w.left.len());
        let text = if w.total == 1 { "Saving tags…".into() } else { format!("Saving tags — {} of {}", done + 1, w.total) };
        Some((text, (done as f32 + w.part.load(Ordering::Relaxed) as f32 / 1000.0) / w.total.max(1) as f32))
    }

    /// Gives files the names from the tag editor, on the drive and in the library.
    fn rename_files(&mut self, list: Vec<(u32, String)>, turn: Turn) {
        let (mut items, mut moves, mut errors) = (Vec::new(), Vec::new(), Vec::new());
        for (id, new) in list {
            let Some(t) = self.lib.tracks.get(&id).filter(|t| t.path != new) else { continue };
            // A scan that already passed it would report the old name.
            if self.scans.contains_key(&t.source) {
                errors.push(format!("{}: its source is being scanned, try again when that is done", t.file_name()));
                continue;
            }
            if self.writer.left.contains(&id) {
                errors.push(format!("{}: its tags are being written, try again when that is done", t.file_name()));
                continue;
            }
            match (self.path(t), self.root(t.source)) {
                (Some(from), Some(root)) if !t.missing => {
                    moves.push((from, root.join(&new)));
                    items.push((id, t.path.clone(), new));
                }
                _ => errors.push(format!("{}: the file is not there now", t.file_name())),
            }
        }
        let (done, failed) = rename::all(&moves);
        errors.extend(failed);
        let done: Vec<(u32, String, String)> = done.into_iter().map(|i| items[i].clone()).collect();
        let paths: Vec<(u32, String)> = done.iter().map(|d| (d.0, d.2.clone())).collect();
        let moved = self.lib.renamed(&paths);
        self.move_art(moved);
        self.changed();
        if !done.is_empty() {
            let not = if errors.is_empty() { String::new() } else { format!(", {} not", errors.len()) };
            self.finished = Some((format!("{} renamed{not}", files(done.len())), Instant::now()));
        }
        if let Some(Dialog::Tags(form)) = &mut self.dialog {
            form.renamed(&done, errors, turn);
        }
    }

    /// These lists are only in the sidebar while something is in them.
    fn leave_empty(&mut self) {
        let mut all = self.lib.tracks.values();
        let empty = match self.nav {
            Nav::NotFound => !all.any(|t| t.missing),
            _ => false,
        };
        if empty {
            self.nav = if self.videos { Nav::Videos } else { Nav::All };
            self.reset_view();
        }
    }

    fn relocate(&mut self, id: u32, root: PathBuf) {
        let volume = sources::volume_of(&root);
        if self.lib.sources.iter().any(|s| s.id != id && s.overlaps(&root, volume.as_ref())) {
            self.dialog = Some(Dialog::Message("This folder is already in your library".into(), "Another source already covers it.".into()));
            return;
        }
        let Some(s) = self.lib.sources.iter_mut().find(|s| s.id == id) else { return };
        (s.root, s.volume) = (root, volume);
        let s = s.clone();
        self.stop_scan(id);
        self.watch(s);
        self.changed();
    }

    // ---- What is shown

    fn changed(&mut self) {
        self.stale = true;
        self.unsaved = true;
    }

    fn reset_view(&mut self) {
        self.filter = Default::default();
        self.list_sort = None;
        self.open_album = None;
        self.selection.clear();
        self.cursor = 0;
        self.scroll_to.set(Some(0));
        self.flow_target.set(0);
        self.flow.set(0.0);
        self.stale = true;
    }

    /// Songs can be reordered by dragging: a playlist, in its own order.
    pub fn manual_order(&self) -> bool {
        matches!(self.nav, Nav::Playlist(_)) && self.list_sort.is_none() && self.search.is_empty() && self.filter.iter().all(Option::is_none) && self.view() == View::List
    }

    pub fn sort_shown(&self) -> Option<(Col, bool)> {
        match self.nav {
            Nav::Source(_) if self.videos => Some(self.lib.settings.video_sort),
            Nav::Videos => Some(self.lib.settings.video_sort),
            Nav::All | Nav::Source(_) => Some(self.lib.settings.sort),
            _ => self.list_sort,
        }
    }

    pub fn shown_columns(&self) -> &Vec<(Col, f32)> {
        let s = &self.lib.settings;
        if self.videos { &s.video_columns } else { &s.columns }
    }

    fn columns_mut(&mut self) -> &mut Vec<(Col, f32)> {
        let s = &mut self.lib.settings;
        if self.videos { &mut s.video_columns } else { &mut s.columns }
    }

    pub fn col_label(&self, c: Col) -> &'static str {
        if self.videos { c.video_label() } else { c.label() }
    }

    fn refresh(&mut self) {
        self.stale = false;
        let lib = &self.lib;
        let mut ids: Vec<u32> = match self.nav {
            Nav::All => lib.tracks.values().filter(|t| !t.missing && !t.is_video()).map(|t| t.id).collect(),
            Nav::Videos => lib.tracks.values().filter(|t| !t.missing && t.is_video()).map(|t| t.id).collect(),
            Nav::Source(s) => lib.tracks.values().filter(|t| t.source == s && !t.missing).map(|t| t.id).collect(),
            Nav::NotFound => lib.tracks.values().filter(|t| t.missing).map(|t| t.id).collect(),
            Nav::Auto(a) => lib.auto(a),
            Nav::Playlist(p) => lib.playlists.iter().find(|x| x.id == p).map(|p| p.tracks.clone()).unwrap_or_default(),
        };
        ids.retain(|id| lib.tracks.contains_key(id));
        // A list with nothing but videos has their columns, wherever it is.
        self.videos = self.nav == Nav::Videos || (!ids.is_empty() && ids.iter().all(|id| lib.tracks[id].is_video()));
        let view = self.view();
        let words: Vec<String> = fold(&self.search).split_whitespace().map(str::to_string).collect();
        ids.retain(|id| lib.tracks[id].matches(&words));
        if lib.settings.browser && view == View::List {
            let videos = self.videos;
            // For videos: genre, series and season.
            let field = |t: &Track, i: usize| match i {
                0 => t.genre.clone(),
                1 if videos => t.album.clone(),
                2 if videos => if t.disc > 0 { format!("Season {}", t.disc) } else { String::new() },
                1 => if t.album_artist.is_empty() { t.artist.clone() } else { t.album_artist.clone() },
                _ => t.album.clone(),
            };
            for i in 0..3 {
                let mut names: HashMap<String, String> = HashMap::new();
                for id in &ids {
                    let v = field(&lib.tracks[id], i);
                    if !v.is_empty() {
                        names.entry(fold(&v)).or_insert(v);
                    }
                }
                let chosen = self.filter[i].as_deref().map(fold);
                match chosen {
                    Some(c) if names.contains_key(&c) => ids.retain(|id| fold(&field(&lib.tracks[id], i)) == c),
                    _ => self.filter[i] = None,
                }
                let mut names: Vec<String> = names.into_values().collect();
                names.sort_by_cached_key(|n| (if videos && i == 2 { n.len() } else { 0 }, text::sort_key(n)));
                self.columns[i] = names;
            }
        }
        if let Some((col, up)) = self.sort_shown() {
            lib.sort(&mut ids, col, up);
        }
        let mut albums = Vec::new();
        if view != View::List {
            albums = lib.albums(&ids);
            if view == View::Grid && let Some(key) = &self.open_album {
                albums.retain(|a| a.key == *key);
                if albums.is_empty() {
                    self.open_album = None;
                    self.stale = true; // show the whole grid again
                }
            }
            ids = albums.iter().flat_map(|a| a.tracks.iter().copied()).collect();
        }
        let videos = ids.iter().filter(|id| lib.tracks[id].is_video()).count();
        let noun = if videos == 0 { "song" } else if videos == ids.len() { "video" } else { "item" };
        let (ms, bytes) = ids.iter().fold((0, 0), |(m, b), id| (m + lib.tracks[id].millis, b + lib.tracks[id].size));
        self.summary = text::summary(ids.len(), noun, ms, bytes);
        let shown: HashSet<u32> = ids.iter().copied().collect();
        self.selection.retain(|id| shown.contains(id));
        self.cursor = self.cursor.min(ids.len().saturating_sub(1));
        self.flow_target.set(self.flow_target.get().min(albums.len().saturating_sub(1)));
        self.rows = Arc::new(ids);
        self.albums = Arc::new(albums);
    }

    /// The selected songs, in the order shown.
    pub fn selected(&self) -> Vec<u32> {
        self.rows.iter().copied().filter(|id| self.selection.contains(id)).collect()
    }

    fn album_of_row(&self, row: usize) -> usize {
        let mut n = 0;
        self.albums.iter().position(|a| {
            n += a.tracks.len();
            row < n
        }).unwrap_or(0)
    }

    fn select_row(&mut self, row: usize) {
        if let Some(id) = self.rows.get(row) {
            self.selection = [*id].into();
            self.cursor = row;
            self.scroll_to.set(Some(row));
            self.flow_target.set(self.album_of_row(row));
        }
    }

    // ---- Artwork

    /// The cover for an album, or None while it loads or when there is none.
    pub fn cover(&self, key: &str, songs: &[u32]) -> Option<egui::TextureHandle> {
        let hash = text::hash(key);
        let mut art = self.art.borrow_mut();
        if let Some(t) = art.textures.get(&hash) {
            t.used.set(self.ctx.cumulative_pass_nr());
            return Some(t.handle.clone());
        }
        if !art.none.contains(&hash) && art.pending.insert(hash) {
            let tracks = || songs.iter().filter_map(|id| self.lib.tracks.get(id));
            let song = tracks().find(|t| self.available(t)).and_then(|t| self.path(t));
            let season = tracks().next().filter(|t| t.is_video() && !t.album.is_empty()).map(|t| (t.album.clone(), t.disc));
            art.loader.request(art::Job { key: hash, song, season });
        }
        None
    }

    pub fn has_own_art(&self, key: &str) -> bool {
        art::chosen(&art_dir(), key).exists()
    }

    /// Reads it again when it is next shown.
    fn forget_art(&mut self, key: &str) {
        let hash = text::hash(key);
        let art = self.art.get_mut();
        art.textures.remove(&hash);
        art.pending.remove(&hash);
        art.none.remove(&hash);
        self.ctx.request_repaint();
    }

    pub fn view(&self) -> View {
        let s = &self.lib.settings;
        s.video_view.filter(|_| self.videos).unwrap_or(s.view)
    }

    /// Shows the videos like the albums, with the artwork beside its episodes.
    /// Once only for those who then prefer tiles; a plain list has no artwork.
    fn group_videos(&mut self) {
        let s = &mut self.lib.settings;
        let now = s.video_view.unwrap_or(s.view);
        let before = std::mem::replace(&mut s.grouped, true);
        if now == View::AlbumList || (before && now != View::List) {
            return;
        }
        s.video_view = Some(View::AlbumList);
        self.changed();
        if self.videos && !self.watching {
            self.run(Cmd::View(View::AlbumList));
        } else {
            self.refresh();
        }
    }

    /// A chosen picture follows an album or season that was renamed, but not a
    /// few episodes that went to another one.
    fn move_art(&mut self, moved: Vec<(String, String)>) {
        let mut group = false;
        for (from, to) in &moved {
            let (old, new) = (art::chosen(&art_dir(), from), art::chosen(&art_dir(), to));
            if old.exists() && !new.exists() && !self.lib.tracks.values().any(|t| t.album_key() == *from) {
                let _ = std::fs::copy(&old, &new);
                self.forget_art(to);
                group |= to.starts_with("series/") && !from.starts_with("series/");
            }
        }
        // Videos that got a picture first, and now a season.
        if group {
            self.group_videos();
        }
    }

    fn set_art(&self, keys: Vec<String>, from: art::From) {
        let (tx, ctx) = (self.art_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            for k in keys {
                let done = art::choose(&art_dir(), &k, &from);
                let failed = done.is_err();
                let _ = tx.send((k, Artwork::Chosen(done)));
                ctx.request_repaint();
                if failed {
                    return;
                }
            }
        });
    }

    /// Says what went wrong, without closing a tag editor with unsaved work.
    fn complain(&mut self, title: &str, text: String) {
        match &mut self.dialog {
            Some(Dialog::Tags(form)) => form.note = text,
            d => *d = Some(Dialog::Message(title.into(), text)),
        }
    }

    fn poll_art(&mut self) {
        while let Ok((key, done)) = self.art_rx.try_recv() {
            match done {
                Artwork::Chosen(Ok(())) => {
                    self.forget_art(&key);
                    if key.starts_with("series/") {
                        self.group_videos();
                    }
                }
                Artwork::Chosen(Err(e)) => self.complain("The picture was not changed", e),
                Artwork::Folder(found) => {
                    self.forget_art(&key);
                    // At every start it is found again: then the view stays.
                    if found && !self.lib.settings.grouped {
                        self.group_videos();
                    }
                }
            }
        }
        let art = self.art.get_mut();
        let now = self.ctx.cumulative_pass_nr();
        while let Ok(c) = art.rx.try_recv() {
            art.pending.remove(&c.key);
            match c.image {
                Some((w, h, rgba)) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                    let handle = self.ctx.load_texture("cover", image, egui::TextureOptions::LINEAR);
                    art.textures.insert(c.key, Texture { handle, used: Cell::new(now) });
                }
                None => {
                    art.none.insert(c.key);
                }
            }
        }
        if art.textures.len() > 500 {
            let mut ages: Vec<u64> = art.textures.values().map(|t| t.used.get()).collect();
            ages.sort_unstable();
            let old = ages[200];
            art.textures.retain(|_, t| t.used.get() > old || t.used.get() + 2 > now);
        }
    }

    // ---- Playing

    fn play(&mut self, id: u32) {
        let Some(t) = self.lib.tracks.get(&id).filter(|t| !t.missing) else { return };
        let (Some(path), video) = (self.path(t), t.is_video()) else { return };
        // A video that starts shows itself, unless another one was playing small.
        let small = self.player.screen().is_some() && !self.watching;
        self.player.play(path, video);
        self.watching = video && !small;
        if !video {
            self.set_fullscreen(false);
        }
        self.playing = Some(id);
        self.scrub.set(None);
    }

    /// Connected, and something here can play it.
    fn playable(&self, t: &Track) -> bool {
        self.available(t) && (self.player.video.is_some() || !t.is_video())
    }

    fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen != on {
            self.fullscreen = on;
            self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
        }
    }

    /// Nothing plays any more.
    fn halt(&mut self) {
        self.player.stop();
        self.playing = None;
        self.watching = false;
        self.scrub.set(None);
        self.set_fullscreen(false);
    }

    fn play_from(&mut self, items: Vec<u32>, first: usize) {
        let Some(t) = items.get(first).and_then(|id| self.lib.tracks.get(id)) else { return };
        if !self.available(t) {
            let source = self.lib.source_name(t.source);
            let why = if t.missing {
                format!("Its file was not found in “{source}”:\n{}\n\nIf you know where it is, right-click it and choose Locate….", t.path)
            } else {
                format!("Its source, “{source}”, is not connected.")
            };
            self.dialog = Some(Dialog::Message(format!("“{}” cannot be played", t.name()), why));
            return;
        }
        if !self.playable(t) {
            let why = "Videos are played by libmpv, and it is not installed.\n\nClose the app and open it again with run.sh, which installs it. Or install the package yourself: libmpv1 or libmpv2 on Ubuntu, mpv-libs on Fedora, mpv on Arch.";
            self.dialog = Some(Dialog::Message(format!("“{}” cannot be played", t.name()), why.into()));
            return;
        }
        if self.path(t).is_some_and(|p| video::is_blank(&p)) {
            let why = format!("There is nothing in this file but zeros. It was probably not copied or downloaded completely, so it has to be copied again:\n{}", t.path);
            self.dialog = Some(Dialog::Message(format!("“{}” is empty", t.name()), why));
            return;
        }
        self.failures = 0;
        self.queue.start(items, first, self.lib.settings.shuffle);
        if let Some(id) = self.queue.current() {
            self.play(id);
            // Asked for by hand, so show it large.
            self.watching = self.player.screen().is_some();
        }
    }

    fn advance(&mut self, ended: bool) {
        let mut queue = std::mem::take(&mut self.queue);
        let s = &self.lib.settings;
        let next = queue.next(ended, s.repeat, s.shuffle, |id| self.lib.tracks.get(&id).is_some_and(|t| self.playable(t) && !t.unchecked));
        self.queue = queue;
        match next {
            Some(id) => self.play(id),
            None => self.halt(),
        }
    }

    /// Playing stopped early. If the file is gone, the drive probably is too:
    /// stop using that source now, and let its next check decide.
    fn doubt_source(&mut self, id: u32) {
        if let Some(t) = self.lib.tracks.get(&id)
            && self.path(t).is_some_and(|p| !p.exists())
            && let Some(w) = self.watches.get_mut(&t.source)
        {
            w.root = None;
        }
    }

    fn poll_player(&mut self) {
        if let (Some(id), Some(v)) = (self.playing, self.player.screen()) {
            // Its length, if the scanner could not find it.
            let ms = v.length().as_millis() as u64;
            if ms > 0 && let Some(t) = self.lib.tracks.get_mut(&id).filter(|t| t.millis == 0) {
                t.millis = ms;
                self.changed();
            }
        }
        while let Some(e) = self.player.event() {
            let Some(id) = self.playing else { continue };
            match e {
                Event::Finished => {
                    let at = self.player.position().as_millis() as u64;
                    let whole = self.lib.tracks.get(&id).is_none_or(|t| at + 5000 >= t.millis);
                    if let (true, Some(t)) = (whole, self.lib.tracks.get_mut(&id)) {
                        t.plays += 1;
                        t.last_played = text::now();
                        self.failures = 0;
                        self.changed();
                    } else {
                        self.doubt_source(id);
                    }
                    self.advance(true);
                }
                Event::Failed(e) => {
                    self.doubt_source(id);
                    self.failures += 1;
                    if self.failures > 5 || e.starts_with("No sound device") {
                        self.halt();
                        self.dialog = Some(Dialog::Message("Playing has stopped".into(), e));
                    } else {
                        eprintln!("{e}");
                        self.advance(false);
                    }
                }
            }
        }
    }

    // ---- Commands

    fn pick(&self, what: Pick) {
        let tx = self.pick_tx.clone();
        let ctx = self.ctx.clone();
        let name = match what {
            Pick::Export(id) => self.lib.playlists.iter().find(|p| p.id == id).map_or("Playlist".into(), |p| p.name.replace('/', "-")),
            Pick::StorePreset => self.preset_name.replace('/', "-"),
            Pick::Locate(id) => self.lib.tracks.get(&id).map_or(String::new(), |t| t.name().to_string()),
            _ => String::new(),
        };
        // Artwork is likely to be beside the episodes or songs.
        let of_art = |t: &&Track| what == Pick::Art && self.art_for.contains(&t.album_key()) && self.available(t);
        let folder = self.lib.tracks.values().find(of_art).and_then(|t| Some(self.path(t)?.parent()?.to_path_buf()));
        // A renamed file is likely to be where it was, or near.
        let lost = if let Pick::Locate(id) = what { self.lib.tracks.get(&id).and_then(|t| self.path(t)) } else { None };
        let folder = folder.or_else(|| lost?.ancestors().skip(1).find(|p| p.is_dir()).map(Path::to_path_buf));
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new();
            if let Some(f) = folder {
                d = d.set_directory(f);
            }
            let kinds: Vec<String> = scan::EXTENSIONS.iter().chain(video::EXTENSIONS).flat_map(|e| [e.to_string(), e.to_uppercase()]).collect();
            if what == Pick::Files {
                for p in d.set_title("Choose songs or videos").add_filter("Music and videos", &kinds).pick_files().into_iter().flatten() {
                    let _ = tx.send((what, p));
                }
                return ctx.request_repaint();
            }
            let path = match what {
                Pick::Source | Pick::Relocate(_) => d.set_title("Choose a folder or drive with music or videos").pick_folder(),
                Pick::Files => None,
                Pick::Locate(_) => d.set_title(format!("Where is “{name}”?")).add_filter("Music and videos", &kinds).pick_file(),
                Pick::Art => d.set_title("Choose a picture").add_filter("Pictures", &["jpg", "jpeg", "png", "webp", "bmp", "gif", "JPG", "JPEG", "PNG", "WEBP"]).pick_file(),
                Pick::Xml => d.set_title("Import Library").add_filter("Library XML", &["xml"]).pick_file(),
                Pick::M3u => d.set_title("Import Playlist").add_filter("Playlists", &["m3u", "m3u8"]).pick_file(),
                Pick::LoadPreset => d.set_title("Load Equalizer Preset").add_filter("Equalizer presets", &["json"]).pick_file(),
                Pick::StorePreset => d.set_title("Save Equalizer Preset").add_filter("Equalizer presets", &["json"]).set_file_name(format!("{name}.json")).save_file(),
                Pick::Export(_) => d.set_title("Export Playlist").set_file_name(format!("{name}.m3u8")).save_file(),
            };
            if let Some(p) = path {
                let _ = tx.send((what, p));
                ctx.request_repaint();
            }
        });
    }

    fn picked(&mut self, what: Pick, path: PathBuf) {
        let message = match what {
            Pick::LoadPreset => Preset::read(&path).map(|p| {
                let mut eq = self.lib.settings.eq.clone();
                eq.keep(p);
                eq.on = true;
                self.run(Cmd::Eq(eq));
                None
            }),
            Pick::StorePreset => self.lib.settings.eq.now(&self.preset_name).write(&path).map(|()| None),
            Pick::Source => return self.add_source(path),
            Pick::Files => return self.add_file(&path),
            Pick::Art => {
                let keys = std::mem::take(&mut self.art_for);
                return self.set_art(keys, art::From::File(path));
            }
            Pick::Relocate(id) => return self.relocate(id, path),
            Pick::Locate(id) => return self.locate(id, &path),
            Pick::Xml => import::library_xml(&mut self.lib, &path).map(|r| {
                let missing = if r.matched < r.songs { "\n\nSongs that were not found are not in any of your sources. After adding a source, you can import the file again." } else { "" };
                Some(format!("Found {} of its {} songs in your library, and added {} playlists.\n\nPlay counts, ratings and dates were copied.{missing}", text::thousands(r.matched), text::thousands(r.songs), r.playlists))
            }),
            Pick::M3u => import::m3u(&mut self.lib, &path).map(|(id, read, found)| {
                self.nav = Nav::Playlist(id);
                (found < read).then(|| format!("Found {found} of its {read} songs in your library."))
            }),
            Pick::Export(id) => match self.lib.playlists.iter().find(|p| p.id == id) {
                Some(p) => import::write_m3u(&self.lib, p, |s| self.root(s).map(Path::to_path_buf).or_else(|| self.lib.source(s).map(|s| s.root.clone())).unwrap_or_default(), &path).map(|()| None),
                None => Ok(None),
            },
        };
        match message {
            Ok(Some(m)) => self.dialog = Some(Dialog::Message("Import finished".into(), m)),
            Ok(None) => {}
            Err(e) => self.dialog = Some(Dialog::Message("That did not work".into(), e)),
        }
        self.changed();
    }

    pub fn run(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Pick(p) => self.pick(p),
            Cmd::AskRemoveSource(id) => {
                let n = self.lib.tracks.values().filter(|t| t.source == id).count();
                let text = format!("Its {} songs and videos leave your library and playlists, with their ratings, play counts and tags.\n\nThe files are not deleted.", text::thousands(n));
                self.dialog = Some(Dialog::Confirm(format!("Remove “{}”?", self.lib.source_name(id)), text, "Remove", Cmd::RemoveSource(id)));
            }
            Cmd::RemoveSource(id) => {
                self.stop_scan(id);
                self.watches.remove(&id);
                self.lib.remove_source(id);
                if self.playing.is_some_and(|p| !self.lib.tracks.contains_key(&p)) {
                    self.halt();
                }
                if self.nav == Nav::Source(id) {
                    self.nav = Nav::All;
                    self.reset_view();
                }
                self.changed();
            }
            Cmd::Rescan(Some(id)) => self.rescan(id),
            Cmd::Rescan(None) => {
                for s in self.lib.sources.iter().map(|s| s.id).collect::<Vec<_>>() {
                    self.rescan(s);
                }
            }
            Cmd::Rename(n) => {
                let name = match n {
                    Nav::Source(id) => self.lib.source_name(id).to_string(),
                    Nav::Playlist(id) => self.lib.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default(),
                    _ => return,
                };
                self.dialog = Some(Dialog::Rename(n, name));
            }
            Cmd::NewPlaylist(tracks) => {
                let name = self.lib.unique_playlist_name("untitled playlist");
                let id = self.lib.new_id();
                self.lib.playlists.push(Playlist { id, name, tracks });
                self.changed();
                self.run(Cmd::Go(Nav::Playlist(id)));
                self.run(Cmd::Rename(Nav::Playlist(id)));
            }
            Cmd::AskDeletePlaylist(id) => {
                let Some(p) = self.lib.playlists.iter().find(|p| p.id == id) else { return };
                if p.tracks.is_empty() {
                    return self.run(Cmd::DeletePlaylist(id));
                }
                self.dialog = Some(Dialog::Confirm(format!("Delete the playlist “{}”?", p.name), "Its songs stay in your library.".into(), "Delete", Cmd::DeletePlaylist(id)));
            }
            Cmd::DeletePlaylist(id) => {
                self.lib.playlists.retain(|p| p.id != id);
                if self.nav == Nav::Playlist(id) {
                    self.nav = Nav::All;
                    self.reset_view();
                }
                self.changed();
            }
            Cmd::AddTo(id, songs) => {
                if let Some(p) = self.lib.playlists.iter_mut().find(|p| p.id == id) {
                    for s in songs {
                        if !p.tracks.contains(&s) {
                            p.tracks.push(s);
                        }
                    }
                    self.changed();
                }
            }
            Cmd::RemoveFromPlaylist => {
                if let Nav::Playlist(id) = self.nav && let Some(p) = self.lib.playlists.iter_mut().find(|p| p.id == id) {
                    p.tracks.retain(|t| !self.selection.contains(t));
                    self.changed();
                }
            }
            Cmd::AskRemove(ids) => {
                let ids: Vec<u32> = ids.into_iter().filter(|id| self.lib.tracks.contains_key(id)).collect();
                let what = match ids[..] {
                    [] => return,
                    [id] => format!("“{}”", self.lib.tracks[&id].name()),
                    _ => format!("{} items", text::thousands(ids.len())),
                };
                let (file, it) = if ids.len() == 1 { ("The file stays on your drive. Nothing is deleted there.", "it") } else { ("The files stay on your drive. Nothing is deleted there.", "them") };
                let text = format!("{file}\n\nThis takes {it} out of the library and your playlists, with the ratings you gave {it}. To have {it} in the library again, add the file or its folder again.");
                let text = if ids.iter().all(|id| self.lib.tracks[id].missing) {
                    let file = if ids.len() == 1 { "Its file was" } else { "Their files were" };
                    format!("{file} not found. This takes {it} out of the library and your playlists, with the tags and ratings you gave {it}.\n\nIf a file comes back, it is loaded again as a new one.")
                } else {
                    text
                };
                self.dialog = Some(Dialog::Confirm(format!("Remove {what} from the library?"), text, "Remove from Library", Cmd::Remove(ids)));
            }
            Cmd::Remove(ids) => {
                for source in self.lib.remove(&ids) {
                    self.stop_scan(source);
                    self.watches.remove(&source);
                    if self.nav == Nav::Source(source) {
                        self.nav = if self.videos { Nav::Videos } else { Nav::All };
                        self.reset_view();
                    }
                }
                if self.playing.is_some_and(|p| ids.contains(&p)) {
                    self.halt();
                }
                self.leave_empty();
                self.changed();
            }
            Cmd::MoveTo(songs, row) => {
                if let (Nav::Playlist(id), true) = (self.nav, self.manual_order()) && let Some(p) = self.lib.playlists.iter_mut().find(|p| p.id == id) {
                    let before = p.tracks.iter().take(row).filter(|t| !songs.contains(t)).count();
                    p.tracks.retain(|t| !songs.contains(t));
                    p.tracks.splice(before..before, songs);
                    self.changed();
                }
            }
            Cmd::Go(n) => {
                self.nav = n;
                self.watching = false;
                self.search.clear();
                self.reset_view();
            }
            Cmd::View(v) => {
                self.watching = false;
                if self.videos {
                    self.lib.settings.video_view = Some(v);
                } else {
                    // The videos stay as they were.
                    let s = &mut self.lib.settings;
                    s.video_view.get_or_insert(s.view);
                    s.view = v;
                }
                self.open_album = None;
                self.changed();
                self.refresh();
                let row = self.rows.iter().position(|id| self.selection.contains(id));
                self.scroll_to.set(row);
                if let Some(r) = row {
                    self.flow_target.set(self.album_of_row(r));
                    self.flow.set(self.flow_target.get() as f32);
                }
            }
            Cmd::Browse(i, v) => {
                self.filter[i] = v;
                self.filter[i + 1..].fill(None);
                self.scroll_to.set(Some(0));
                self.stale = true;
            }
            Cmd::Sort(col) => {
                let next = |now: Option<(Col, bool)>, c: Col| (c, now.is_none_or(|n| n.0 != c || !n.1));
                match (self.nav, col) {
                    (Nav::Videos | Nav::Source(_), Some(c)) if self.videos => self.lib.settings.video_sort = next(Some(self.lib.settings.video_sort), c),
                    (Nav::Videos, None) => {}
                    (Nav::All | Nav::Source(_), Some(c)) => self.lib.settings.sort = next(Some(self.lib.settings.sort), c),
                    (Nav::All | Nav::Source(_), None) => {}
                    (_, c) => self.list_sort = c.map(|c| next(self.list_sort, c)),
                }
                self.changed();
            }
            Cmd::ToggleCol(c) => {
                let cols = self.columns_mut();
                match cols.iter().position(|x| x.0 == c) {
                    Some(i) => drop(cols.remove(i)),
                    None => cols.push((c, c.default_width())),
                }
                self.unsaved = true;
            }
            Cmd::Width(c, w) => {
                if let Some(x) = self.columns_mut().iter_mut().find(|x| x.0 == c) {
                    x.1 = w.clamp(30.0, 900.0);
                    self.unsaved = true;
                }
            }
            Cmd::OpenAlbum(k) => {
                self.open_album = k;
                self.scroll_to.set(Some(0));
                self.stale = true;
            }
            Cmd::Click(row, m) => {
                let Some(&id) = self.rows.get(row) else { return };
                if m.shift {
                    let (a, b) = (self.cursor.min(row), self.cursor.max(row));
                    if !m.command {
                        self.selection.clear();
                    }
                    self.selection.extend(&self.rows[a..=b]);
                } else if m.command {
                    if !self.selection.remove(&id) {
                        self.selection.insert(id);
                    }
                    self.cursor = row;
                } else {
                    self.selection = [id].into();
                    self.cursor = row;
                    self.flow_target.set(self.album_of_row(row));
                }
            }
            Cmd::Select(ids) => {
                self.selection = ids.into_iter().collect();
                self.cursor = self.rows.iter().position(|id| self.selection.contains(id)).unwrap_or(0);
                self.scroll_to.set(Some(self.cursor));
            }
            Cmd::SelectAll => self.selection = self.rows.iter().copied().collect(),
            Cmd::PlayAt(row) => self.play_from(self.rows.to_vec(), row),
            Cmd::PlayAll(ids) => {
                let first = ids.iter().position(|id| self.lib.tracks.get(id).is_some_and(|t| self.playable(t) && !t.unchecked)).unwrap_or(0);
                self.play_from(ids, first);
            }
            Cmd::PlayNext(ids) => {
                if self.playing.is_some() {
                    self.queue.play_next(&ids);
                } else {
                    self.play_from(ids, 0);
                }
            }
            Cmd::PlayPause => {
                if self.playing.is_some() {
                    self.player.toggle();
                } else if self.selection.is_empty() {
                    self.run(Cmd::PlayAll(self.rows.to_vec()));
                } else {
                    self.play_from(self.rows.to_vec(), self.rows.iter().position(|id| self.selection.contains(id)).unwrap_or(0));
                }
            }
            Cmd::Next => {
                if self.playing.is_some() {
                    self.failures = 0;
                    self.advance(false);
                }
            }
            Cmd::Previous => {
                if self.playing.is_none() {
                    return;
                }
                let mut queue = std::mem::take(&mut self.queue);
                let back = if self.player.position().as_secs() >= 3 { None } else { queue.previous(|id| self.lib.tracks.get(&id).is_some_and(|t| self.playable(t) && !t.unchecked)) };
                self.queue = queue;
                match back {
                    Some(id) => self.play(id),
                    None => self.player.seek(Duration::ZERO),
                }
            }
            Cmd::Seek(part) => {
                if let Some(t) = self.playing.and_then(|id| self.lib.tracks.get(&id)) {
                    self.player.seek(Duration::from_millis((t.millis as f32 * part.clamp(0.0, 0.999)) as u64));
                }
            }
            Cmd::Volume(v) => {
                self.lib.settings.volume = v.clamp(0.0, 1.0);
                self.player.set_volume(self.lib.settings.volume);
                self.unsaved = true;
            }
            Cmd::Shuffle => {
                self.lib.settings.shuffle ^= true;
                self.queue.set_shuffle(self.lib.settings.shuffle);
                self.unsaved = true;
            }
            Cmd::Repeat => {
                let r = &mut self.lib.settings.repeat;
                *r = match r {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.unsaved = true;
            }
            Cmd::ShowCurrent => {
                let Some(id) = self.playing else { return };
                self.watching = false;
                self.set_fullscreen(false);
                if !self.rows.contains(&id) {
                    let video = self.lib.tracks.get(&id).is_some_and(Track::is_video);
                    self.run(Cmd::Go(if video { Nav::Videos } else { Nav::All }));
                    self.refresh();
                }
                if let Some(row) = self.rows.iter().position(|r| *r == id) {
                    self.select_row(row);
                }
            }
            Cmd::Rate(ids, r) => {
                for id in ids {
                    if let Some(t) = self.lib.tracks.get_mut(&id) {
                        t.rating = r;
                    }
                }
                self.changed();
            }
            Cmd::Check(ids, on) => {
                for id in ids {
                    if let Some(t) = self.lib.tracks.get_mut(&id) {
                        t.unchecked = !on;
                    }
                }
                self.unsaved = true;
            }
            Cmd::Info(id) => self.dialog = Some(Dialog::Info(id)),
            Cmd::EditTags(ids) => {
                self.dialog = Form::new(self, &ids).map(|f| Dialog::Tags(Box::new(f)));
            }
            Cmd::Tag(list) => {
                let ids: Vec<u32> = list.iter().map(|x| x.0).collect();
                let mut moved = Vec::new();
                for (id, tags) in list {
                    let Some(old) = self.lib.tracks.get(&id).map(Track::album_key) else { continue };
                    self.lib.tag(&[id], &tags);
                    let new = self.lib.tracks[&id].album_key();
                    if old != new {
                        moved.push((old, new));
                    }
                }
                self.move_art(moved);
                self.art.get_mut().none.clear();
                self.write_tags(&ids);
                self.changed();
            }
            Cmd::RenameFiles(list, turn) => self.rename_files(list, turn),
            Cmd::Templates { extract, video, set } => {
                let s = &mut self.lib.settings;
                *match (extract, video) {
                    (false, false) => &mut s.song_names,
                    (false, true) => &mut s.video_names,
                    (true, false) => &mut s.song_tags,
                    (true, true) => &mut s.video_tags,
                } = set;
                self.unsaved = true;
            }
            Cmd::Accent(c) => {
                self.lib.settings.accent = c;
                paint::set_accent(&self.ctx, c);
                (self.unsaved, self.save_now) = (true, true);
            }
            Cmd::Preferences => self.dialog = Some(Dialog::Preferences),
            Cmd::Untag(ids) => {
                self.lib.untag(&ids);
                self.changed();
                let sources: HashSet<u32> = ids.iter().filter_map(|id| self.lib.tracks.get(id)).map(|t| t.source).collect();
                sources.into_iter().for_each(|s| self.rescan(s));
            }
            Cmd::ChooseArt(keys) => {
                self.art_for = keys;
                self.pick(Pick::Art);
            }
            Cmd::FrameArt(keys) => {
                if let Some(p) = self.player.screen().and(self.playing).and_then(|id| self.lib.tracks.get(&id)).and_then(|t| self.path(t)) {
                    self.set_art(keys, art::From::Frame(p, self.player.position().as_secs_f64()));
                }
            }
            Cmd::ResetArt(keys) => {
                for k in keys {
                    // Only the app's own copy: see `art::choose`.
                    let _ = std::fs::remove_file(art::chosen(&art_dir(), &k));
                    self.forget_art(&k);
                    // The artwork in the folder counts like a chosen one.
                    let song = self.lib.tracks.values().find(|t| t.album_key() == k && t.is_video() && !t.album.is_empty() && self.available(t));
                    let found = song.and_then(|t| art::season_picture(self.path(t)?.parent()?, &t.album, t.disc));
                    if found.is_some() {
                        self.group_videos();
                    }
                }
            }
            Cmd::Watch(on) => {
                self.watching = on && self.player.screen().is_some();
                if !on {
                    self.set_fullscreen(false);
                }
            }
            Cmd::Fullscreen(on) => {
                if self.player.screen().is_some() {
                    self.watching = true;
                    self.set_fullscreen(on);
                }
            }
            Cmd::Cycle(what) => {
                if let Some(v) = self.player.screen() {
                    v.cycle(what);
                }
            }
            Cmd::Eq(eq) => {
                self.eq.set(&eq);
                self.lib.settings.eq = eq;
                self.eq_sent.1 = true;
                self.unsaved = true;
            }
            Cmd::ToggleEq => self.show_eq ^= true,
            Cmd::SavePreset => self.dialog = Some(Dialog::SavePreset(self.lib.settings.eq.preset.clone())),
            Cmd::Reveal(id) => {
                if let Some(p) = self.lib.tracks.get(&id).and_then(|t| self.path(t)) {
                    reveal(p);
                }
            }
            Cmd::ToggleBrowser => {
                self.lib.settings.browser ^= true;
                self.filter = Default::default();
                self.changed();
            }
            Cmd::ToggleArtwork => {
                self.lib.settings.artwork ^= true;
                self.unsaved = true;
            }
            Cmd::GridSize(s) => {
                self.lib.settings.grid_size = s;
                self.unsaved = true;
            }
            Cmd::About => self.dialog = Some(Dialog::About),
            Cmd::Quit => self.ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn keys(&mut self) {
        if self.dialog.is_some() {
            return;
        }
        let (c, n) = (Modifiers::COMMAND, Modifiers::NONE);
        let ctx = self.ctx.clone();
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let mut cmds = Vec::new();
        let picked = self.selected();
        let one = picked.first().copied();
        for (m, k, cmd) in [
            (c, Key::O, Some(Cmd::Pick(Pick::Source))),
            (c, Key::N, Some(Cmd::NewPlaylist(Vec::new()))),
            (c, Key::B, Some(Cmd::ToggleBrowser)),
            (c, Key::G, Some(Cmd::ToggleArtwork)),
            (c, Key::L, Some(Cmd::ShowCurrent)),
            (c, Key::I, one.map(Cmd::Info)),
            (c, Key::T, one.map(|_| Cmd::EditTags(picked))),
            (c, Key::E, Some(Cmd::ToggleEq)),
            (c, Key::R, one.map(Cmd::Reveal)),
            (c, Key::Q, Some(Cmd::Quit)),
            (c, Key::Comma, Some(Cmd::Preferences)),
            (n, Key::F5, Some(Cmd::Rescan(None))),
        ] {
            if hit(m, k) {
                cmds.extend(cmd);
            }
        }
        if hit(c, Key::F) {
            self.focus_search = true;
        }
        if !self.ctx.text_edit_focused() {
            let v = self.lib.settings.volume;
            if self.watching && let Some(t) = self.playing.and_then(|id| self.lib.tracks.get(&id)) {
                let (now, all) = (self.player.position().as_secs_f32(), (t.millis as f32 / 1000.0).max(1.0));
                for (k, cmd) in [
                    (Key::F, Cmd::Fullscreen(!self.fullscreen)),
                    (Key::F11, Cmd::Fullscreen(!self.fullscreen)),
                    (Key::Escape, if self.fullscreen { Cmd::Fullscreen(false) } else { Cmd::Watch(false) }),
                    (Key::ArrowRight, Cmd::Seek((now + 10.0) / all)),
                    (Key::ArrowLeft, Cmd::Seek((now - 10.0) / all)),
                    (Key::ArrowUp, Cmd::Volume(v + 0.05)),
                    (Key::ArrowDown, Cmd::Volume(v - 0.05)),
                    (Key::S, Cmd::Cycle("sub")),
                    (Key::A, Cmd::Cycle("audio")),
                    (Key::Space, Cmd::PlayPause),
                ] {
                    if hit(n, k) {
                        cmds.push(cmd);
                    }
                }
                // The list behind the video must not react.
                ctx.input_mut(|i| [Key::Enter, Key::Delete, Key::PageDown, Key::PageUp, Key::Home, Key::End].map(|k| i.consume_key(n, k)));
            }
            for (m, k, cmd) in [
                (c, Key::A, Cmd::SelectAll),
                (c, Key::ArrowRight, Cmd::Next),
                (c, Key::ArrowLeft, Cmd::Previous),
                (c, Key::ArrowUp, Cmd::Volume(v + 0.05)),
                (c, Key::ArrowDown, Cmd::Volume(v - 0.05)),
                (n, Key::Space, Cmd::PlayPause),
                (n, Key::Enter, Cmd::PlayAt(self.cursor)),
            ] {
                if hit(m, k) {
                    cmds.push(cmd);
                }
            }
            if hit(n, Key::Delete) && !self.selection.is_empty() {
                cmds.push(match self.nav {
                    Nav::Playlist(_) => Cmd::RemoveFromPlaylist,
                    _ => Cmd::AskRemove(self.selected()),
                });
            }
            let last = self.rows.len().saturating_sub(1);
            for (k, row) in [(Key::ArrowDown, self.cursor + 1), (Key::ArrowUp, self.cursor.saturating_sub(1)), (Key::PageDown, self.cursor + 20), (Key::PageUp, self.cursor.saturating_sub(20)), (Key::Home, 0), (Key::End, last)] {
                if hit(n, k) {
                    self.select_row(if self.selection.is_empty() { self.cursor } else { row.min(last) });
                }
            }
        }
        for c in cmds {
            self.run(c);
        }
    }

    fn save(&mut self) {
        self.saved = Instant::now();
        (self.unsaved, self.save_now) = (false, false);
        if let Err(e) = self.lib.save(&self.file) {
            eprintln!("{e}");
            self.unsaved = true;
            if !std::mem::replace(&mut self.save_failed, true) {
                self.dialog = Some(Dialog::Message("Your library could not be saved".into(), format!("{e}\n\nTrying again every few seconds.")));
            }
        } else {
            self.save_failed = false;
        }
    }
}

/// The pictures the user chose. Part of the library, not of the cache.
fn art_dir() -> PathBuf {
    library::data_dir().join("art")
}

/// Keeps the screen from locking during a video.
fn keep_awake() {
    std::thread::spawn(|| {
        let _ = std::process::Command::new("dbus-send")
            .args(["--session", "--dest=org.freedesktop.ScreenSaver", "/ScreenSaver", "org.freedesktop.ScreenSaver.SimulateUserActivity"])
            .status();
    });
}

/// Shows the file in the file manager, or its folder if that is not possible.
fn reveal(path: PathBuf) {
    std::thread::spawn(move || {
        let url: String = path.to_string_lossy().bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
        let shown = std::process::Command::new("dbus-send")
            .args(["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
            .arg(format!("array:string:file://{url}"))
            .arg("string:")
            .output();
        if !shown.is_ok_and(|o| o.status.success()) {
            let _ = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(&path)).status();
        }
    });
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll_sources();
        self.poll_scans();
        self.poll_writer();
        self.poll_art();
        self.poll_player();
        // Not on every step of a drag: the video player gets these one by one.
        if self.eq_sent.1 && self.eq_sent.0.elapsed().as_millis() > 60 {
            self.eq_sent = (Instant::now(), false);
            self.player.set_eq(&self.lib.settings.eq);
        } else if self.eq_sent.1 {
            ctx.request_repaint_after(Duration::from_millis(70));
        }
        if self.player.screen().is_some() && self.player.is_playing() && self.awake.elapsed().as_secs() > 40 {
            self.awake = Instant::now();
            keep_awake();
        }
        while let Ok((what, path)) = self.pick_rx.try_recv() {
            self.picked(what, path);
        }
        // Folders dropped on the window become sources; files are added singly.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped {
            if p.is_dir() {
                self.add_source(p);
            } else {
                self.add_file(&p);
            }
        }
        self.keys();
        let now = self.save_now && !self.save_failed && !ctx.input(|i| i.pointer.any_down());
        if self.unsaved && (now || self.saved.elapsed().as_secs() >= 5) {
            self.save();
        }
        let wait = if self.player.is_playing() { 250 } else { 2000 };
        ctx.request_repaint_after(Duration::from_millis(wait));
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.player.screen().is_some() {
            if self.screen.is_none() {
                self.screen = Screen::new(frame);
            }
            if let (Some(s), Some(v)) = (&mut self.screen, self.player.screen()) {
                s.update(v);
            }
        }
        if self.stale {
            self.refresh();
        }
        if self.stale {
            self.refresh();
        }
        let mut out = Vec::new();
        self.draw(ui, &mut out);
        self.equalizer(&mut out);
        self.draw_dialog(&mut out);
        self.draw_progress();
        if !out.is_empty() {
            self.ctx.request_repaint();
        }
        for c in out {
            self.run(c);
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        for s in self.scans.values() {
            s.stop.store(true, Ordering::Relaxed);
        }
        self.player.stop();
        // What was saved in the tag editor still goes into the files.
        self.writer.jobs = None;
        if let Some(t) = self.writer.thread.take() {
            let _ = t.join();
        }
        self.poll_writer();
        self.player.video = None; // while the window still exists
        self.save();
    }
}

impl App {
    pub fn searched(&mut self) {
        self.watching = false;
        self.stale = true;
        self.scroll_to.set(Some(0));
    }

    pub fn rename(&mut self, nav: Nav, name: &str) {
        if name.is_empty() {
            return;
        }
        match nav {
            Nav::Source(id) => self.lib.sources.iter_mut().filter(|s| s.id == id).for_each(|s| s.name = name.into()),
            Nav::Playlist(id) => self.lib.playlists.iter_mut().filter(|p| p.id == id).for_each(|p| p.name = name.into()),
            _ => {}
        }
        self.changed();
    }
}
