//! Application state, and the commands that change it.
use crate::paint;
use eframe::egui::{self, Key, Modifiers, ViewportCommand};
use rd_zentunes::art::{self, Cover, Loader};
use rd_zentunes::library::{self, Album, Auto, Col, Library, Playlist, Repeat, Track, View};
use rd_zentunes::player::{Event, Player};
use rd_zentunes::queue::Queue;
use rd_zentunes::sources::{self, Source};
use rd_zentunes::text::{self, fold};
use rd_zentunes::{import, scan};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nav {
    All,
    Source(u32),
    Auto(Auto),
    Playlist(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Source,
    Relocate(u32),
    Xml,
    M3u,
    Export(u32),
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
    Reveal(u32),
    ToggleBrowser,
    ToggleArtwork,
    GridSize(f32),
    About,
    Quit,
}

pub enum Dialog {
    Message(String, String),
    Confirm(String, String, &'static str, Cmd),
    Rename(Nav, String),
    Info(u32),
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

pub struct App {
    pub ctx: egui::Context,
    file: PathBuf,
    pub lib: Library,
    pub player: Player,
    pub queue: Queue,
    pub playing: Option<u32>,
    failures: u32,
    pub art: RefCell<Art>,

    watches: HashMap<u32, Watch>,
    watch_tx: Sender<(u32, Option<PathBuf>)>,
    watch_rx: Receiver<(u32, Option<PathBuf>)>,
    pub scans: HashMap<u32, Scan>,
    scan_tx: Sender<scan::Msg>,
    scan_rx: Receiver<scan::Msg>,
    pick_tx: Sender<(Pick, PathBuf)>,
    pick_rx: Receiver<(Pick, PathBuf)>,

    pub nav: Nav,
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
    pub scrub: Cell<Option<f32>>,
    pub flow: Cell<f32>,
    pub flow_target: Cell<usize>,
    pub focus_search: bool,
    stale: bool,

    unsaved: bool,
    saved: Instant,
    save_failed: bool,
    pub dialog: Option<Dialog>,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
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
        let wake = |ctx: &egui::Context| {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        let (watch_tx, watch_rx) = channel();
        let (scan_tx, scan_rx) = channel();
        let (pick_tx, pick_rx) = channel();
        let (art_tx, art_rx) = channel();
        let art = Art {
            loader: Loader::new(library::cache_dir().join("covers"), art_tx, wake(ctx)),
            rx: art_rx,
            textures: HashMap::new(),
            pending: HashSet::new(),
            none: HashSet::new(),
        };
        let mut app = App {
            player: Player::new(lib.settings.volume, wake(ctx)),
            ctx: ctx.clone(),
            file,
            lib,
            queue: Queue::default(),
            playing: None,
            failures: 0,
            art: RefCell::new(art),
            watches: HashMap::new(),
            watch_tx,
            watch_rx,
            scans: HashMap::new(),
            scan_tx,
            scan_rx,
            pick_tx,
            pick_rx,
            nav: Nav::All,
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
                    self.scans.remove(&source);
                    if complete {
                        self.lib.mark_missing(source, &seen, &unreadable);
                        self.changed();
                    } else if self.root(source).is_some() {
                        // It came back while the stopped scan was finishing.
                        self.rescan(source);
                    }
                }
            }
        }
    }

    fn add_source(&mut self, root: PathBuf) {
        let volume = sources::volume_of(&root);
        if let Some(s) = self.lib.sources.iter().find(|s| s.overlaps(&root, volume.as_ref())) {
            let text = format!("“{}” already covers {}, or is inside it.\n\nEach song should come from only one source.", s.name, root.display());
            self.dialog = Some(Dialog::Message("This folder is already in your library".into(), text));
            return;
        }
        let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
        let source = Source { id: self.lib.new_id(), name, root, volume };
        self.nav = Nav::Source(source.id);
        self.lib.sources.push(source.clone());
        self.watch(source);
        self.reset_view();
        self.changed();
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
        matches!(self.nav, Nav::Playlist(_)) && self.list_sort.is_none() && self.search.is_empty() && self.filter.iter().all(Option::is_none) && self.lib.settings.view == View::List
    }

    pub fn sort_shown(&self) -> Option<(Col, bool)> {
        match self.nav {
            Nav::All | Nav::Source(_) => Some(self.lib.settings.sort),
            _ => self.list_sort,
        }
    }

    fn refresh(&mut self) {
        self.stale = false;
        let lib = &self.lib;
        let mut ids: Vec<u32> = match self.nav {
            Nav::All => lib.tracks.values().filter(|t| !t.missing).map(|t| t.id).collect(),
            Nav::Source(s) => lib.tracks.values().filter(|t| t.source == s && !t.missing).map(|t| t.id).collect(),
            Nav::Auto(a) => lib.auto(a),
            Nav::Playlist(p) => lib.playlists.iter().find(|x| x.id == p).map(|p| p.tracks.clone()).unwrap_or_default(),
        };
        ids.retain(|id| lib.tracks.contains_key(id));
        let words: Vec<String> = fold(&self.search).split_whitespace().map(str::to_string).collect();
        ids.retain(|id| lib.tracks[id].matches(&words));
        if lib.settings.browser && lib.settings.view == View::List {
            let field = |t: &Track, i: usize| match i {
                0 => t.genre.clone(),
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
                names.sort_by_cached_key(|n| text::sort_key(n));
                self.columns[i] = names;
            }
        }
        if let Some((col, up)) = self.sort_shown() {
            lib.sort(&mut ids, col, up);
        }
        let mut albums = Vec::new();
        if lib.settings.view != View::List {
            albums = lib.albums(&ids);
            if lib.settings.view == View::Grid && let Some(key) = &self.open_album {
                albums.retain(|a| a.key == *key);
                if albums.is_empty() {
                    self.open_album = None;
                    self.stale = true; // show the whole grid again
                }
            }
            ids = albums.iter().flat_map(|a| a.tracks.iter().copied()).collect();
        }
        let (ms, bytes) = ids.iter().fold((0, 0), |(m, b), id| (m + lib.tracks[id].millis, b + lib.tracks[id].size));
        self.summary = text::summary(ids.len(), ms, bytes);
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
            let song = songs.iter().filter_map(|id| self.lib.tracks.get(id)).find(|t| self.available(t)).and_then(|t| self.path(t));
            art.loader.request(art::Job { key: hash, song });
        }
        None
    }

    fn poll_art(&mut self) {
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
        let Some(path) = self.lib.tracks.get(&id).filter(|t| !t.missing).and_then(|t| self.path(t)) else { return };
        self.player.play(path);
        self.playing = Some(id);
        self.scrub.set(None);
    }

    fn play_from(&mut self, items: Vec<u32>, first: usize) {
        let Some(t) = items.get(first).and_then(|id| self.lib.tracks.get(id)) else { return };
        if !self.available(t) {
            let source = self.lib.source_name(t.source);
            let why = if t.missing {
                format!("Its file was not found in “{source}”:\n{}", t.path)
            } else {
                format!("Its source, “{source}”, is not connected.")
            };
            self.dialog = Some(Dialog::Message(format!("“{}” cannot be played", t.title), why));
            return;
        }
        self.failures = 0;
        self.queue.start(items, first, self.lib.settings.shuffle);
        if let Some(id) = self.queue.current() {
            self.play(id);
        }
    }

    fn advance(&mut self, ended: bool) {
        let mut queue = std::mem::take(&mut self.queue);
        let s = &self.lib.settings;
        let next = queue.next(ended, s.repeat, s.shuffle, |id| self.lib.tracks.get(&id).is_some_and(|t| self.available(t) && !t.unchecked));
        self.queue = queue;
        match next {
            Some(id) => self.play(id),
            None => {
                self.player.stop();
                self.playing = None;
            }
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
        while let Ok(e) = self.player.events.try_recv() {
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
                        self.player.stop();
                        self.playing = None;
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
            _ => String::new(),
        };
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new();
            let path = match what {
                Pick::Source | Pick::Relocate(_) => d.set_title("Choose a music folder or drive").pick_folder(),
                Pick::Xml => d.set_title("Import Library").add_filter("Library XML", &["xml"]).pick_file(),
                Pick::M3u => d.set_title("Import Playlist").add_filter("Playlists", &["m3u", "m3u8"]).pick_file(),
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
            Pick::Source => return self.add_source(path),
            Pick::Relocate(id) => return self.relocate(id, path),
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
                let text = format!("Its {} songs leave your library and playlists, with their ratings and play counts.\n\nThe music files are not deleted.", text::thousands(n));
                self.dialog = Some(Dialog::Confirm(format!("Remove “{}”?", self.lib.source_name(id)), text, "Remove", Cmd::RemoveSource(id)));
            }
            Cmd::RemoveSource(id) => {
                self.stop_scan(id);
                self.watches.remove(&id);
                self.lib.remove_source(id);
                if self.playing.is_some_and(|p| !self.lib.tracks.contains_key(&p)) {
                    self.player.stop();
                    self.playing = None;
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
                self.search.clear();
                self.reset_view();
            }
            Cmd::View(v) => {
                self.lib.settings.view = v;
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
                    (Nav::All | Nav::Source(_), Some(c)) => self.lib.settings.sort = next(Some(self.lib.settings.sort), c),
                    (Nav::All | Nav::Source(_), None) => {}
                    (_, c) => self.list_sort = c.map(|c| next(self.list_sort, c)),
                }
                self.changed();
            }
            Cmd::ToggleCol(c) => {
                let cols = &mut self.lib.settings.columns;
                match cols.iter().position(|x| x.0 == c) {
                    Some(i) => drop(cols.remove(i)),
                    None => cols.push((c, c.default_width())),
                }
                self.unsaved = true;
            }
            Cmd::Width(c, w) => {
                if let Some(x) = self.lib.settings.columns.iter_mut().find(|x| x.0 == c) {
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
                let first = ids.iter().position(|id| self.lib.tracks.get(id).is_some_and(|t| self.available(t) && !t.unchecked)).unwrap_or(0);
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
                let back = if self.player.position().as_secs() >= 3 { None } else { queue.previous(|id| self.lib.tracks.get(&id).is_some_and(|t| self.available(t) && !t.unchecked)) };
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
                if !self.rows.contains(&id) {
                    self.run(Cmd::Go(Nav::All));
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
        let one = self.selected().first().copied();
        for (m, k, cmd) in [
            (c, Key::O, Some(Cmd::Pick(Pick::Source))),
            (c, Key::N, Some(Cmd::NewPlaylist(Vec::new()))),
            (c, Key::B, Some(Cmd::ToggleBrowser)),
            (c, Key::G, Some(Cmd::ToggleArtwork)),
            (c, Key::L, Some(Cmd::ShowCurrent)),
            (c, Key::I, one.map(Cmd::Info)),
            (c, Key::R, one.map(Cmd::Reveal)),
            (c, Key::Q, Some(Cmd::Quit)),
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
                cmds.push(Cmd::RemoveFromPlaylist);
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
        self.unsaved = false;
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
        self.poll_art();
        self.poll_player();
        while let Ok((what, path)) = self.pick_rx.try_recv() {
            self.picked(what, path);
        }
        // Folders dropped on the window become sources.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped.into_iter().filter(|p| p.is_dir()) {
            self.add_source(p);
        }
        self.keys();
        if self.unsaved && self.saved.elapsed().as_secs() >= 5 {
            self.save();
        }
        let wait = if self.player.is_playing() { 250 } else { 2000 };
        ctx.request_repaint_after(Duration::from_millis(wait));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if self.stale {
            self.refresh();
        }
        if self.stale {
            self.refresh();
        }
        let mut out = Vec::new();
        self.draw(ui, &mut out);
        self.draw_dialog(&mut out);
        if !out.is_empty() {
            self.ctx.request_repaint();
        }
        for c in out {
            self.run(c);
        }
    }

    fn on_exit(&mut self) {
        for s in self.scans.values() {
            s.stop.store(true, Ordering::Relaxed);
        }
        self.player.stop();
        self.save();
    }
}

impl App {
    pub fn searched(&mut self) {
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
