//! Video playback with libmpv. It is loaded when the app runs, so building
//! needs nothing extra, and music still plays on computers without it.
use crate::eq::{self, Design, Eq};
use crate::player::Event;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "mpg", "mpeg", "vob", "wmv", "flv", "ogv", "3gp", "divx", "rmvb", "ts", "mts", "m2ts",
];

pub fn is_video(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Source code can also be called ".ts" or ".mts": looks for the pattern
/// that video streams repeat every 188 or 192 bytes.
pub fn is_really_video(path: &Path) -> bool {
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(kind.as_str(), "ts" | "mts" | "m2ts") {
        return true;
    }
    let mut b = [0u8; 200];
    let read = std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b));
    read.is_ok() && ((b[0] == 0x47 && b[188] == 0x47) || (b[4] == 0x47 && b[196] == 0x47))
}

/// Whether a file has nothing but zeros, as when copying it was cut off: its
/// size is right, but what was in it never got there.
pub fn is_blank(path: &Path) -> bool {
    use std::os::unix::fs::FileExt;
    let Ok(f) = std::fs::File::open(path) else { return false };
    let size = f.metadata().map_or(0, |m| m.len());
    let mut b = [0u8; 4096];
    [0, size / 4, size / 2, size / 4 * 3, size.saturating_sub(4096)].iter().all(|at| f.read_at(&mut b, *at).is_ok_and(|n| b[..n].iter().all(|x| *x == 0)))
}

// ---- The library

type Handle = *mut c_void;

#[repr(C)]
struct RawEvent {
    id: c_int,
    error: c_int,
    reply: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

const DOUBLE: c_int = 5;
const EV_SHUTDOWN: c_int = 1;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const EV_RESTART: c_int = 21;
const EV_PROPERTY: c_int = 22;
const END_EOF: c_int = 0;
const END_ERROR: c_int = 4;

macro_rules! api {
    ($($name:ident: $symbol:literal fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _library: libloading::Library,
        }
        impl Api {
            unsafe fn load(library: libloading::Library) -> Result<Api, libloading::Error> {
                unsafe { Ok(Api { $($name: *library.get($symbol)?,)* _library: library }) }
            }
        }
    };
}

api! {
    create: b"mpv_create\0" fn() -> Handle;
    initialize: b"mpv_initialize\0" fn(Handle) -> c_int;
    destroy: b"mpv_terminate_destroy\0" fn(Handle);
    set_option: b"mpv_set_option_string\0" fn(Handle, *const c_char, *const c_char) -> c_int;
    command: b"mpv_command\0" fn(Handle, *const *const c_char) -> c_int;
    command_async: b"mpv_command_async\0" fn(Handle, u64, *const *const c_char) -> c_int;
    get_property: b"mpv_get_property\0" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int;
    observe: b"mpv_observe_property\0" fn(Handle, u64, *const c_char, c_int) -> c_int;
    wait_event: b"mpv_wait_event\0" fn(Handle, f64) -> *const RawEvent;
    wakeup: b"mpv_wakeup\0" fn(Handle);
    error: b"mpv_error_string\0" fn(c_int) -> *const c_char;
    render_create: b"mpv_render_context_create\0" fn(*mut Handle, Handle, *const Param) -> c_int;
    render_callback: b"mpv_render_context_set_update_callback\0" fn(Handle, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
    render_update: b"mpv_render_context_update\0" fn(Handle) -> u64;
    render: b"mpv_render_context_render\0" fn(Handle, *const Param) -> c_int;
    render_free: b"mpv_render_context_free\0" fn(Handle);
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        ["libmpv.so.2", "libmpv.so.1"].iter().find_map(|name| {
            // SAFETY: these are the names of libmpv's two stable interfaces,
            // and every function used here is the same in both.
            unsafe { Api::load(libloading::Library::new(name).ok()?).ok() }
        })
    }).as_ref()
}

/// Whether libmpv is installed.
pub fn available() -> bool {
    api().is_some()
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// One player inside libmpv. Its functions may be called from any thread.
struct Mpv {
    api: &'static Api,
    handle: Handle,
}

unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

impl Mpv {
    fn new(options: &[(&str, &str)]) -> Option<Mpv> {
        let api = api()?;
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return None;
        }
        let m = Mpv { api, handle };
        // Nothing from the Internet, no scripts, and no settings from elsewhere.
        // An option that a version does not know is skipped.
        let common = [
            ("config", "no"), ("terminal", "no"), ("load-scripts", "no"), ("ytdl", "no"), ("osc", "no"), ("input-default-bindings", "no"),
            ("access-references", "no"), ("demuxer-lavf-o", "protocol_whitelist=file"), ("audio-display", "no"), ("idle", "yes"), ("keep-open", "no"),
        ];
        for (k, v) in common.iter().chain(options) {
            unsafe { (api.set_option)(m.handle, c(k).as_ptr(), c(v).as_ptr()) };
        }
        (unsafe { (api.initialize)(m.handle) } >= 0).then_some(m)
    }

    fn command(&self, args: &[&str], wait: bool) {
        let args: Vec<CString> = args.iter().map(|a| c(a)).collect();
        let mut list: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        list.push(null());
        unsafe {
            if wait {
                (self.api.command)(self.handle, list.as_ptr());
            } else {
                (self.api.command_async)(self.handle, 0, list.as_ptr());
            }
        }
    }

    fn number(&self, name: &str) -> Option<f64> {
        let mut v = 0f64;
        let ok = unsafe { (self.api.get_property)(self.handle, c(name).as_ptr(), DOUBLE, (&raw mut v).cast()) };
        (ok >= 0 && v.is_finite()).then_some(v)
    }

    /// The next event's kind, and for a file's end the reason and error.
    fn event(&self, wait: f64) -> (c_int, c_int, c_int) {
        unsafe {
            let e = &*(self.api.wait_event)(self.handle, wait);
            let end = if e.id == EV_END_FILE && !e.data.is_null() { e.data.cast::<[c_int; 2]>().read() } else { [0, 0] };
            (e.id, end[0], end[1])
        }
    }

    /// Waits for one of these events. None after `until`, or if the file ends.
    fn wait_for(&self, wanted: c_int, until: Instant) -> Option<()> {
        while Instant::now() < until {
            match self.event(0.1).0 {
                e if e == wanted => return Some(()),
                EV_END_FILE | EV_SHUTDOWN => return None,
                _ => {}
            }
        }
        None
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe { (self.api.destroy)(self.handle) }
    }
}

// ---- Looking at files

/// Reads lengths for the scanner. Opens nothing until it is first needed.
#[derive(Default)]
pub struct Probe(Option<Mpv>);

impl Probe {
    pub fn millis(&mut self, path: &Path) -> u64 {
        if self.0.is_none() {
            self.0 = Mpv::new(&[("vo", "null"), ("ao", "null"), ("aid", "no"), ("sid", "no"), ("sub-auto", "no"), ("pause", "yes"), ("hwdec", "no")]);
        }
        let Some(m) = &self.0 else { return 0 };
        let until = Instant::now() + Duration::from_secs(10);
        m.command(&["loadfile", &path.to_string_lossy()], false);
        let loaded = m.wait_for(EV_FILE_LOADED, until);
        if loaded.is_none() {
            // Start afresh for the next file, whatever state this one left.
            self.0 = None;
            return 0;
        }
        let seconds = m.number("duration").unwrap_or(0.0);
        m.command(&["stop"], false);
        m.wait_for(EV_END_FILE, until);
        (seconds.max(0.0) * 1000.0) as u64
    }
}

/// A picture from the video, at most `size` wide and high. `start` is a time
/// in seconds, or a part such as "15%".
pub fn picture(path: &Path, size: u32, start: &str) -> Option<(u32, u32, Vec<u8>)> {
    let m = Mpv::new(&[("vo", "libmpv"), ("ao", "null"), ("aid", "no"), ("sid", "no"), ("sub-auto", "no"), ("pause", "yes"), ("hwdec", "no"), ("start", start), ("hr-seek", if start.ends_with('%') { "no" } else { "yes" })])?;
    let mut context = null_mut();
    let kind = c"sw";
    let params = [Param { kind: 1, data: kind.as_ptr() as *mut c_void }, Param { kind: 0, data: null_mut() }];
    if unsafe { (m.api.render_create)(&mut context, m.handle, params.as_ptr()) } < 0 {
        return None;
    }
    let picture = (|| {
        let until = Instant::now() + Duration::from_secs(15);
        m.command(&["loadfile", &path.to_string_lossy()], false);
        m.wait_for(EV_RESTART, until)?;
        while unsafe { (m.api.render_update)(context) } & 1 == 0 {
            if Instant::now() > until {
                return None;
            }
            m.event(0.02);
        }
        let (w, h) = (m.number("dwidth")?.max(1.0), m.number("dheight")?.max(1.0));
        let k = f64::from(size) / w.max(h);
        let mut wh = [((w * k) as c_int).max(2), ((h * k) as c_int).max(2)];
        // It wants rows that start at multiples of 64 bytes.
        let mut stride = (wh[0] as usize * 4).next_multiple_of(64);
        let mut buffer = vec![0u8; stride * wh[1] as usize + 64];
        let start = buffer.as_ptr().align_offset(64);
        let format = c"rgb0";
        let mut block: c_int = 0;
        let params = [
            Param { kind: 17, data: wh.as_mut_ptr().cast() },
            Param { kind: 18, data: format.as_ptr() as *mut c_void },
            Param { kind: 19, data: (&raw mut stride).cast() },
            Param { kind: 20, data: buffer[start..].as_mut_ptr().cast() },
            Param { kind: 12, data: (&raw mut block).cast() },
            Param { kind: 0, data: null_mut() },
        ];
        if unsafe { (m.api.render)(context, params.as_ptr()) } < 0 {
            return None;
        }
        let width = wh[0] as usize * 4;
        let mut rgba: Vec<u8> = buffer[start..].chunks(stride).take(wh[1] as usize).flat_map(|row| &row[..width]).copied().collect();
        rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        Some((wh[0] as u32, wh[1] as u32, rgba))
    })();
    unsafe { (m.api.render_free)(context) };
    picture
}

// ---- Playing

#[derive(Clone, Copy, Default)]
struct State {
    loaded: bool,
    /// Asked for, but not open yet.
    opening: bool,
    paused: bool,
    position: Duration,
    length: Duration,
}

/// What the callback from libmpv's own threads needs.
struct Update {
    dirty: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}

pub struct Video {
    mpv: Arc<Mpv>,
    context: Handle,
    update: Arc<Update>,
    state: Arc<Mutex<State>>,
    pub events: Receiver<Event>,
    closing: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The filters libmpv has now.
    filters: Option<Design>,
}

type GetProc<'a> = &'a dyn Fn(&CStr) -> *const c_void;

unsafe extern "C" fn get_proc(finder: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe { (*finder.cast::<GetProc>())(CStr::from_ptr(name)).cast_mut() }
}

unsafe extern "C" fn new_frame(update: *mut c_void) {
    let update = unsafe { &*update.cast::<Update>() };
    update.dirty.store(true, Ordering::Release);
    (update.wake)();
}

/// libmpv's volume is cubic, the music player's is square: make them equal.
fn volume(v: f32) -> String {
    format!("{:.2}", 100.0 * v.clamp(0.0, 1.0).powf(2.0 / 3.0))
}

fn filter(label: &str, what: &str) -> String {
    format!("@{label}:lavfi=[{what}]")
}

impl Video {
    /// Must be called, used and dropped where the window's OpenGL is active.
    pub fn new(finder: GetProc, v: f32, wake: impl Fn() + Send + Sync + 'static) -> Option<Video> {
        let mpv = Arc::new(Mpv::new(&[
            ("vo", "libmpv"), ("hwdec", "auto-copy"), ("sub-auto", "fuzzy"), ("audio-client-name", "rd_zentunes"), ("volume", &volume(v)),
        ])?);
        #[repr(C)]
        struct Init {
            get_proc: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
            data: *mut c_void,
            extra: *const c_char,
        }
        let mut finder = finder;
        let mut init = Init { get_proc, data: (&raw mut finder).cast(), extra: null() };
        let kind = c"opengl";
        let params = [Param { kind: 1, data: kind.as_ptr() as *mut c_void }, Param { kind: 2, data: (&raw mut init).cast() }, Param { kind: 0, data: null_mut() }];
        let mut context = null_mut();
        if unsafe { (mpv.api.render_create)(&mut context, mpv.handle, params.as_ptr()) } < 0 {
            return None;
        }
        let update = Arc::new(Update { dirty: AtomicBool::new(false), wake: Box::new(wake) });
        for name in [c"time-pos", c"duration"] {
            unsafe { (mpv.api.observe)(mpv.handle, 0, name.as_ptr(), DOUBLE) };
        }
        unsafe { (mpv.api.render_callback)(context, Some(new_frame), Arc::as_ptr(&update).cast_mut().cast()) };
        let state = Arc::new(Mutex::new(State::default()));
        let closing = Arc::new(AtomicBool::new(false));
        let (tx, events) = channel();
        let thread = std::thread::spawn({
            let (mpv, state, closing, update) = (mpv.clone(), state.clone(), closing.clone(), update.clone());
            move || listen(&mpv, &state, &closing, &update, &tx)
        });
        Some(Video { mpv, context, update, state, events, closing, thread: Some(thread), filters: None })
    }

    pub fn play(&self, path: &Path) {
        *self.state.lock().unwrap() = State { loaded: true, opening: true, ..Default::default() };
        while self.events.try_recv().is_ok() {}
        self.mpv.command(&["set", "pause", "no"], false);
        self.mpv.command(&["loadfile", &path.to_string_lossy()], false);
    }
    pub fn stop(&self) {
        let was = std::mem::take(&mut *self.state.lock().unwrap());
        if was.loaded {
            self.mpv.command(&["stop"], false);
        }
    }
    pub fn toggle(&self) {
        let mut s = self.state.lock().unwrap();
        s.paused = !s.paused;
        self.mpv.command(&["set", "pause", if s.paused { "yes" } else { "no" }], false);
    }
    pub fn seek(&self, to: Duration) {
        self.state.lock().unwrap().position = to;
        self.mpv.command(&["seek", &format!("{:.3}", to.as_secs_f64()), "absolute", "exact"], false);
    }
    pub fn set_volume(&self, v: f32) {
        self.mpv.command(&["set", "volume", &volume(v)], false);
    }
    /// Goes to the next sound track ("audio") or subtitles ("sub"), and says so.
    pub fn cycle(&self, what: &str) {
        self.mpv.command(&["osd-msg-bar", "cycle", what], false);
    }
    pub fn is_playing(&self) -> bool {
        let s = self.state.lock().unwrap();
        s.loaded && !s.paused
    }
    pub fn position(&self) -> Duration {
        self.state.lock().unwrap().position
    }
    pub fn length(&self) -> Duration {
        self.state.lock().unwrap().length
    }

    pub fn set_eq(&mut self, eq: &Eq) {
        let new = eq.on.then(|| eq::design(eq, 48000.0));
        let gain = |g: f64| format!("{g:.2}");
        match (&self.filters, &new) {
            (None, None) => {}
            // Same filters: adjust them while they play, without a gap.
            (Some(a), Some(b)) if a.centers.len() == b.centers.len() => {
                if a.pre != b.pre {
                    self.mpv.command(&["af-command", "pre", "volume", &format!("{:.2}dB", b.pre)], false);
                }
                for (i, (x, y)) in a.gains.iter().zip(&b.gains).enumerate() {
                    if gain(*x) != gain(*y) {
                        self.mpv.command(&["af-command", &format!("b{i}"), "gain", &gain(*y)], false);
                    }
                }
            }
            (_, Some(d)) => {
                let mut list = vec![filter("pre", &format!("volume=volume={:.2}dB:precision=double", d.pre))];
                list.extend(d.gains.iter().zip(d.centers).enumerate().map(|(i, (g, f))| filter(&format!("b{i}"), &format!("equalizer=f={f}:t=o:w={:.4}:g={}", d.width, gain(*g)))));
                list.push(filter("limit", "alimiter=limit=0.985:level=disabled"));
                self.mpv.command(&["set", "af", &list.join(",")], false);
            }
            (_, None) => self.mpv.command(&["set", "af", ""], false),
        }
        self.filters = new;
    }

    /// Whether there is a new picture to draw.
    pub fn has_frame(&self) -> bool {
        self.update.dirty.swap(false, Ordering::AcqRel) && unsafe { (self.mpv.api.render_update)(self.context) } & 1 != 0
    }

    /// Draws the current picture, top row first, into an OpenGL framebuffer.
    pub fn draw(&self, framebuffer: u32, width: i32, height: i32) {
        let mut target: [c_int; 4] = [framebuffer as c_int, width, height, 0];
        let mut block: c_int = 0;
        let params = [
            Param { kind: 3, data: target.as_mut_ptr().cast() },
            Param { kind: 12, data: (&raw mut block).cast() },
            Param { kind: 0, data: null_mut() },
        ];
        unsafe { (self.mpv.api.render)(self.context, params.as_ptr()) };
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        unsafe {
            (self.mpv.api.wakeup)(self.mpv.handle);
            (self.mpv.api.render_callback)(self.context, None, null_mut());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // This has to go before the player itself.
        unsafe { (self.mpv.api.render_free)(self.context) };
    }
}

fn listen(m: &Mpv, state: &Mutex<State>, closing: &AtomicBool, update: &Update, tx: &Sender<Event>) {
    while !closing.load(Ordering::Acquire) {
        let e = unsafe { &*(m.api.wait_event)(m.handle, -1.0) };
        match e.id {
            EV_SHUTDOWN => return,
            EV_FILE_LOADED => state.lock().unwrap().opening = false,
            EV_PROPERTY if !e.data.is_null() => {
                let p = unsafe { &*e.data.cast::<RawProperty>() };
                if p.format != DOUBLE || p.data.is_null() {
                    continue;
                }
                let value = Duration::try_from_secs_f64(unsafe { *p.data.cast::<f64>() }).unwrap_or_default();
                let mut s = state.lock().unwrap();
                if !s.opening {
                    match unsafe { CStr::from_ptr(p.name) }.to_bytes() {
                        b"time-pos" => s.position = value,
                        _ => s.length = value,
                    }
                }
            }
            EV_END_FILE if !e.data.is_null() => {
                let [reason, error] = unsafe { e.data.cast::<[c_int; 2]>().read() };
                let opening = state.lock().unwrap().opening;
                let event = match reason {
                    // While another file opens, this is about the one before.
                    END_EOF if !opening => Event::Finished,
                    END_ERROR => {
                        let why = unsafe { CStr::from_ptr((m.api.error)(error)) }.to_string_lossy();
                        Event::Failed(format!("The video could not be played: {why}"))
                    }
                    _ => continue,
                };
                let _ = tx.send(event);
                (update.wake)();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_video_from_source_code() {
        assert!(is_video("a/b.MKV") && is_video("x.ts") && !is_video("a.mp3") && !is_video("mkv"));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.ts");
        std::fs::write(&file, "import { x } from 'y';\n".repeat(50)).unwrap();
        assert!(!is_really_video(&file));
        let mut b = vec![0u8; 400];
        (b[0], b[188]) = (0x47, 0x47);
        std::fs::write(&file, b).unwrap();
        assert!(is_really_video(&file) && !is_blank(&file));
        for blank in [vec![0u8; 50_000], vec![0; 10], vec![]] {
            std::fs::write(&file, blank).unwrap();
            assert!(is_blank(&file));
        }
        let mut b = vec![0u8; 50_000];
        b[49_999] = 1;
        std::fs::write(&file, b).unwrap();
        assert!(!is_blank(&file));
    }
}
