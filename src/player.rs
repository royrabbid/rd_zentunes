//! Playback, on its own thread so a slow or sleeping drive cannot freeze the window.
use crate::eq::{Equalized, Shared};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

enum Cmd {
    Load(PathBuf),
    Pause(bool),
    Stop,
    Seek(Duration),
    Volume(f32),
}

pub enum Event {
    /// The song played to its end.
    Finished,
    Failed(String),
}

#[derive(Clone, Copy, Default)]
struct State {
    loaded: bool,
    paused: bool,
    position: Duration,
}

pub struct Player {
    tx: Sender<Cmd>,
    pub events: Receiver<Event>,
    state: Arc<Mutex<State>>,
}

impl Player {
    pub fn new(volume: f32, eq: Arc<Shared>, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, commands) = channel();
        let (event_tx, events) = channel();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        std::thread::spawn(move || run(&commands, &event_tx, &shared, volume, &eq, &wake));
        Player { tx, events, state }
    }

    pub fn play(&self, path: PathBuf) {
        *self.state.lock().unwrap() = State { loaded: true, ..Default::default() };
        // Whatever the last song still had to say no longer matters.
        while self.events.try_recv().is_ok() {}
        let _ = self.tx.send(Cmd::Load(path));
    }
    pub fn stop(&self) {
        *self.state.lock().unwrap() = State::default();
        let _ = self.tx.send(Cmd::Stop);
    }
    pub fn toggle(&self) {
        let mut s = self.state.lock().unwrap();
        s.paused = !s.paused;
        let _ = self.tx.send(Cmd::Pause(s.paused));
    }
    pub fn seek(&self, to: Duration) {
        self.state.lock().unwrap().position = to;
        let _ = self.tx.send(Cmd::Seek(to));
    }
    pub fn set_volume(&self, v: f32) {
        let _ = self.tx.send(Cmd::Volume(v));
    }
    pub fn is_loaded(&self) -> bool {
        self.state.lock().unwrap().loaded
    }
    pub fn is_playing(&self) -> bool {
        let s = self.state.lock().unwrap();
        s.loaded && !s.paused
    }
    pub fn position(&self) -> Duration {
        self.state.lock().unwrap().position
    }
}

/// Hearing is not linear: half way on the slider should sound like half.
fn gain(volume: f32) -> f32 {
    volume.clamp(0.0, 1.0).powi(2)
}

/// The sound device, kept open between songs. Counts the errors it reports.
struct Device {
    sink: rodio::MixerDeviceSink,
    errors: Arc<AtomicU32>,
}

fn open_device() -> Result<Device, String> {
    let errors = Arc::new(AtomicU32::new(0));
    let count = errors.clone();
    let builder = rodio::DeviceSinkBuilder::from_default_device().map_err(|e| format!("No sound device: {e}"))?;
    let builder = builder.with_error_callback(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
    });
    let mut sink = builder.open_sink_or_fallback().map_err(|e| format!("No sound device: {e}"))?;
    sink.log_on_drop(false);
    Ok(Device { sink, errors })
}

fn open_song(device: &mut Option<Device>, path: &Path, volume: f32, eq: &Arc<Shared>) -> Result<rodio::Player, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let file = std::fs::File::open(path).map_err(|e| format!("“{name}” could not be opened: {e}"))?;
    let source = rodio::Decoder::try_from(file).map_err(|e| format!("“{name}” could not be played: {e}"))?;
    if device.is_none() {
        *device = Some(open_device()?);
    }
    let player = rodio::Player::connect_new(device.as_ref().unwrap().sink.mixer());
    player.set_volume(gain(volume));
    player.append(Equalized::new(source, eq.clone()));
    Ok(player)
}

fn run(commands: &Receiver<Cmd>, events: &Sender<Event>, state: &Mutex<State>, mut volume: f32, eq: &Arc<Shared>, wake: &dyn Fn()) {
    let mut device: Option<Device> = None;
    let mut song: Option<(PathBuf, rodio::Player)> = None;
    // When the position last moved, to notice a device that has died.
    let mut moved = (Duration::ZERO, Instant::now());
    let mut errors = 0;
    loop {
        let mut cmd = match commands.recv_timeout(Duration::from_millis(if song.is_some() { 50 } else { 3000 })) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut settled = true;
        while let Some(c) = cmd {
            match c {
                Cmd::Load(path) => {
                    song = None; // closes the previous file
                    match open_song(&mut device, &path, volume, eq) {
                        Ok(p) => song = Some((path, p)),
                        Err(e) => {
                            let _ = events.send(Event::Failed(e));
                            wake();
                        }
                    }
                }
                Cmd::Stop => {
                    song = None;
                    device = None;
                }
                Cmd::Pause(p) => match &song {
                    Some((_, o)) if p => o.pause(),
                    Some((_, o)) => o.play(),
                    None => {}
                },
                Cmd::Seek(to) => {
                    if let Some((_, o)) = &song {
                        let _ = o.try_seek(to);
                    }
                }
                Cmd::Volume(v) => {
                    volume = v;
                    if let Some((_, o)) = &song {
                        o.set_volume(gain(v));
                    }
                }
            }
            moved.1 = Instant::now();
            cmd = commands.try_recv().ok();
            settled = cmd.is_none();
        }
        let Some((path, o)) = &song else { continue };
        if o.empty() {
            song = None;
            let _ = events.send(Event::Finished);
            wake();
            continue;
        }
        let at = o.get_pos();
        if settled {
            state.lock().unwrap().position = at;
        }
        let failing = device.as_ref().map_or(0, |d| d.errors.load(Ordering::Relaxed));
        if at != moved.0 || o.is_paused() {
            moved = (at, Instant::now());
            errors = failing;
        } else if failing != errors && moved.1.elapsed() > Duration::from_secs(2) {
            // Unplugged headphones, or the computer woke up: start over here.
            let path = path.clone();
            song = None;
            device = None;
            errors = 0;
            moved.1 = Instant::now();
            match open_song(&mut device, &path, volume, eq) {
                Ok(p) => {
                    let _ = p.try_seek(at);
                    song = Some((path, p));
                }
                Err(e) => {
                    let _ = events.send(Event::Failed(e));
                    wake();
                }
            }
        }
    }
}

/// The length of a song according to its audio, for files whose tags are damaged.
pub fn length(path: &Path) -> Option<Duration> {
    use rodio::Source;
    rodio::Decoder::try_from(std::fs::File::open(path).ok()?).ok()?.total_duration()
}
