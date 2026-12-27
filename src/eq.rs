//! The graphic equalizer. Neighbouring filters overlap, so setting each one to
//! its slider would give another curve than the one drawn. Here the filters
//! are solved together: the sound follows the sliders exactly.
use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most a slider can raise or lower its band, in dB.
pub const RANGE: f32 = 12.0;
const TEN: [f32; 10] = [31.5, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
const THIRDS: [f32; 31] = [
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0,
    6300.0, 8000.0, 10000.0, 12500.0, 16000.0, 20000.0,
];

pub const PRESETS: [(&str, [f32; 10]); 16] = [
    ("Flat", [0.0; 10]),
    ("Acoustic", [3.0, 3.0, 2.5, 0.5, 1.0, 1.0, 2.0, 2.5, 2.0, 1.5]),
    ("Bass Boost", [6.5, 5.5, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Classical", [3.5, 3.0, 2.0, 1.0, -0.5, -0.5, 0.0, 1.5, 2.5, 3.0]),
    ("Dance", [4.5, 6.0, 4.0, 0.0, 1.0, 2.0, 3.5, 3.5, 3.0, 0.5]),
    ("Electronic", [5.0, 4.5, 1.5, 0.0, -1.5, 1.5, 0.5, 1.5, 4.0, 5.0]),
    ("Headphones", [3.5, 2.5, 1.0, 0.0, -0.5, 0.0, 1.0, -1.0, 1.5, 2.5]),
    ("Hip-Hop", [5.5, 4.5, 1.5, 2.5, -1.0, -1.0, 1.0, -0.5, 1.5, 2.5]),
    ("Jazz", [3.0, 2.5, 1.0, 1.5, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Late Night", [-6.0, -4.0, -1.5, 0.5, 1.5, 2.0, 2.0, 1.0, -0.5, -2.0]),
    ("Latin", [3.5, 2.5, 0.0, 0.0, -1.0, -1.0, -1.0, 0.0, 2.5, 4.0]),
    ("Pop", [-1.0, 0.0, 1.5, 3.0, 3.5, 3.0, 1.5, 0.0, -0.5, -1.0]),
    ("Rock", [5.0, 4.0, 2.5, 0.5, -1.0, -0.5, 1.5, 3.0, 4.0, 4.5]),
    ("Small Speakers", [-6.0, -1.0, 4.0, 3.5, 1.5, 0.0, 0.5, 1.5, 2.5, 3.0]),
    ("Treble Boost", [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 2.0, 4.0, 5.5, 6.5]),
    ("Voice", [-6.0, -4.0, -1.5, 0.5, 2.5, 3.5, 3.5, 2.5, 0.5, -1.5]),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub bands: Vec<f32>,
    #[serde(default)]
    pub preamp: f32,
}

impl Preset {
    /// Reads a preset file, made by `write`.
    pub fn read(file: &Path) -> Result<Preset, String> {
        let text = std::fs::read(file).map_err(|e| format!("Cannot read {}: {e}", file.display()))?;
        let p: Preset = serde_json::from_slice(&text).map_err(|_| "This is not an equalizer preset saved by rd_zentunes.".to_string())?;
        // Goes through the same repairs as the library.
        let mut eq = Eq { own: vec![p], ..Default::default() };
        eq.tidy();
        let mut p = eq.own.remove(0);
        if p.name.trim().is_empty() {
            p.name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        }
        Ok(p)
    }
    pub fn write(&self, file: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(file, text + "\n").map_err(|e| format!("Cannot save {}: {e}", file.display()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eq {
    pub on: bool,
    /// 10 bands an octave wide, or 31 of a third.
    pub bands: Vec<f32>,
    pub preamp: f32,
    /// Lowers the volume just enough for boosted bands not to distort.
    pub auto: bool,
    /// The chosen preset; empty once a slider was moved.
    pub preset: String,
    pub own: Vec<Preset>,
}

impl Default for Eq {
    fn default() -> Self {
        Eq { on: false, bands: vec![0.0; 10], preamp: 0.0, auto: true, preset: "Flat".into(), own: Vec::new() }
    }
}

pub fn centers(bands: usize) -> &'static [f32] {
    if bands == THIRDS.len() { &THIRDS } else { &TEN }
}

/// The same curve with another number of bands.
pub fn resample(bands: &[f32], count: usize) -> Vec<f32> {
    let from = centers(bands.len());
    let value = |f: f32| match from.iter().position(|c| *c >= f) {
        Some(0) => bands[0],
        None => *bands.last().unwrap_or(&0.0),
        Some(i) => {
            let t = (f / from[i - 1]).ln() / (from[i] / from[i - 1]).ln();
            bands[i - 1] + (bands[i] - bands[i - 1]) * t
        }
    };
    centers(count).iter().map(|f| value(*f)).collect()
}

impl Eq {
    /// Repairs what a hand-edited or damaged file may hold.
    pub fn tidy(&mut self) {
        let fix = |b: &mut Vec<f32>| {
            if b.len() != TEN.len() && b.len() != THIRDS.len() {
                *b = vec![0.0; TEN.len()];
            }
            b.iter_mut().for_each(|g| *g = if g.is_finite() { g.clamp(-RANGE, RANGE) } else { 0.0 });
        };
        fix(&mut self.bands);
        self.own.iter_mut().for_each(|p| fix(&mut p.bands));
        for v in self.own.iter_mut().map(|p| &mut p.preamp).chain([&mut self.preamp]) {
            *v = if v.is_finite() { v.clamp(-RANGE, RANGE) } else { 0.0 };
        }
    }
    pub fn choose(&mut self, name: &str) {
        let own = self.own.iter().find(|p| p.name == name).cloned();
        if let Some(p) = &own {
            self.preamp = p.preamp;
        }
        let Some(b) = own.map(|p| p.bands).or_else(|| PRESETS.iter().find(|p| p.0 == name).map(|p| p.1.to_vec())) else { return };
        self.bands = resample(&b, self.bands.len());
        self.preset = name.into();
    }
    /// The curve as it is now.
    pub fn now(&self, name: &str) -> Preset {
        Preset { name: name.into(), bands: self.bands.clone(), preamp: self.preamp }
    }
    /// Adds a preset to the user's own, or replaces the one with its name, and uses it.
    pub fn keep(&mut self, mut p: Preset) {
        if PRESETS.iter().any(|b| b.0.eq_ignore_ascii_case(&p.name)) {
            p.name += " (mine)";
        }
        let name = p.name.clone();
        self.own.retain(|x| x.name != name);
        self.own.push(p);
        self.own.sort_by_key(|p| crate::text::sort_key(&p.name));
        self.choose(&name);
    }
    pub fn set(&mut self, band: usize, db: f32) {
        // Settles on zero when near it, and moves in steps of a tenth.
        let db = (db.clamp(-RANGE, RANGE) * 10.0).round() / 10.0;
        self.bands[band] = if db.abs() < 0.25 { 0.0 } else { db };
        self.preset.clear();
    }
    pub fn set_count(&mut self, count: usize) {
        self.bands = resample(&self.bands, count);
    }
}

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}

/// Raises or lowers a band `width` octaves wide. The width is corrected for the
/// highest notes, where digital filters would otherwise get too narrow.
fn peaking(f: f64, width: f64, db: f64, rate: f64) -> Biquad {
    let w = 2.0 * PI * f / rate;
    let (sin, cos) = w.sin_cos();
    let (alpha, g) = (sin * (2f64.ln() / 2.0 * width * w / sin).sinh(), 10f64.powf(db / 40.0));
    let a0 = 1.0 + alpha / g;
    Biquad { b: [(1.0 + alpha * g) / a0, -2.0 * cos / a0, (1.0 - alpha * g) / a0], a: [-2.0 * cos / a0, (1.0 - alpha / g) / a0] }
}

impl Biquad {
    /// How much it raises frequency `f`, in dB.
    fn at(&self, f: f64, rate: f64) -> f64 {
        let w = 2.0 * PI * f / rate;
        let (c1, c2) = (w.cos(), (2.0 * w).cos());
        let power = |x: f64, y: f64, z: f64| x * x + y * y + z * z + 2.0 * (x * y + y * z) * c1 + 2.0 * x * z * c2;
        10.0 * (power(self.b[0], self.b[1], self.b[2]) / power(1.0, self.a[0], self.a[1]).max(1e-30)).max(1e-30).log10()
    }
}

/// Filters for one sample rate.
#[derive(Clone, Debug)]
pub struct Design {
    pub rate: f64,
    /// In octaves.
    pub width: f64,
    pub centers: &'static [f32],
    /// What each filter does by itself, in dB.
    pub gains: Vec<f64>,
    /// Applied before the filters, in dB.
    pub pre: f64,
}

pub fn design(eq: &Eq, rate: f64) -> Design {
    let centers = centers(eq.bands.len());
    let width = if centers.len() == TEN.len() { 1.0 } else { 1.0 / 3.0 };
    let mut d = Design { rate, width, centers, gains: vec![0.0; centers.len()], pre: 0.0 };
    if !eq.on {
        return d;
    }
    // Bands the sound cannot hold are left out.
    let n = centers.iter().take_while(|c| f64::from(**c) < rate * 0.46).count();
    if eq.bands.iter().any(|b| *b != 0.0) {
        let f = |i: usize| f64::from(centers[i]);
        let mut left: Vec<f64> = eq.bands[..n].iter().map(|b| f64::from(*b)).collect();
        for _ in 0..40 {
            for i in 0..n {
                let old = d.gains[i];
                let new = (old + left[i]).clamp(-30.0, 30.0);
                if (new - old).abs() < 1e-4 {
                    continue;
                }
                let (was, is) = (peaking(f(i), width, old, rate), peaking(f(i), width, new, rate));
                for (j, l) in left.iter_mut().enumerate() {
                    *l -= is.at(f(j), rate) - was.at(f(j), rate);
                }
                d.gains[i] = new;
            }
            if left.iter().all(|l| l.abs() < 0.01) {
                break;
            }
        }
    }
    d.pre = f64::from(eq.preamp);
    if eq.auto {
        d.pre -= d.curve(240).iter().fold(0.0, |m, (_, db)| f64::max(m, *db));
    }
    d
}

impl Design {
    fn filters(&self, gains: &[f64]) -> Vec<Biquad> {
        gains.iter().zip(self.centers).map(|(g, f)| peaking(f64::from(*f).min(self.rate * 0.49), self.width, *g, self.rate)).collect()
    }

    /// Frequencies from 20 Hz to 20 kHz and what the filters do there, in dB.
    pub fn curve(&self, points: usize) -> Vec<(f32, f64)> {
        let filters: Vec<Biquad> = self.filters(&self.gains).into_iter().zip(&self.gains).filter(|(_, g)| **g != 0.0).map(|(b, _)| b).collect();
        (0..points).map(|i| {
            let f = 20.0 * 1000f64.powf(i as f64 / (points - 1) as f64);
            let at = f.min(self.rate * 0.49);
            (f as f32, filters.iter().map(|b| b.at(at, self.rate)).sum())
        }).collect()
    }
}

/// Settings going to the sound thread, and what it plays coming back.
pub struct Shared {
    version: AtomicU32,
    eq: Mutex<Eq>,
    heard: Mutex<Heard>,
    /// What the limiter takes away now, in hundredths of a dB.
    limited: AtomicU32,
}

struct Heard {
    ring: Vec<f32>,
    at: usize,
    rate: f32,
    when: Instant,
}

const WINDOW: usize = 4096;

impl Shared {
    pub fn new(eq: &Eq) -> Arc<Self> {
        let heard = Heard { ring: vec![0.0; WINDOW], at: 0, rate: 44100.0, when: Instant::now() };
        Arc::new(Shared { version: AtomicU32::new(1), eq: Mutex::new(eq.clone()), heard: Mutex::new(heard), limited: AtomicU32::new(0) })
    }
    pub fn set(&self, eq: &Eq) {
        *self.eq.lock().unwrap() = eq.clone();
        self.version.fetch_add(1, Ordering::Release);
    }
    pub fn limited(&self) -> f32 {
        self.limited.load(Ordering::Relaxed) as f32 / 100.0
    }

    /// The loudness of `bars` slices from 20 Hz to 20 kHz, from 0 to 1.
    pub fn spectrum(&self, bars: usize) -> Vec<f32> {
        let (mut re, rate) = {
            let h = self.heard.lock().unwrap();
            if h.when.elapsed() > Duration::from_millis(400) {
                return vec![0.0; bars];
            }
            ([&h.ring[h.at..], &h.ring[..h.at]].concat(), h.rate)
        };
        for (i, s) in re.iter_mut().enumerate() {
            *s *= 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / WINDOW as f32).cos();
        }
        let mut im = vec![0.0; WINDOW];
        fft(&mut re, &mut im);
        let edge = |i: usize| 20.0 * 1000f32.powf(i as f32 / bars as f32) * WINDOW as f32 / rate;
        (0..bars).map(|i| {
            let (from, to) = (edge(i), edge(i + 1));
            let level = |k: usize| if k < WINDOW / 2 { (re[k] * re[k] + im[k] * im[k]).sqrt() * 4.0 / WINDOW as f32 } else { 0.0 };
            let first = from.ceil() as usize;
            // Low slices are narrower than one step of the transform.
            let top = if first as f32 >= to {
                let k = (from + to) / 2.0;
                level(k as usize) * (1.0 - k.fract()) + level(k as usize + 1) * k.fract()
            } else {
                (first..=(to as usize)).map(level).fold(0.0, f32::max)
            };
            // Music falls off by about 3 dB each octave: tilt it level.
            let db = 20.0 * top.max(1e-7).log10() + 3.0 * (i as f32 / bars as f32 * 9.97 - 5.0);
            ((db + 66.0) / 60.0).clamp(0.0, 1.0)
        }).collect()
    }
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let turn = -2.0 * PI / len as f64;
        for k in 0..len / 2 {
            let (s, c) = (turn * k as f64).sin_cos();
            let (s, c) = (s as f32, c as f32);
            for a in (k..n).step_by(len) {
                let b = a + len / 2;
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                re[a] += x;
                im[a] += y;
            }
        }
        len *= 2;
    }
}

/// A song going through the equalizer.
pub struct Equalized<S> {
    input: S,
    shared: Arc<Shared>,
    version: u32,
    design: Design,
    /// Gains glide to those of the design, so moving a slider makes no clicks.
    gains: Vec<f64>,
    pre: f64,
    filters: Vec<Biquad>,
    memory: Vec<[f64; 2]>,
    on: bool,
    limit: f64,
    frame: Vec<Sample>,
    next: usize,
    count: usize,
    mono: Vec<f32>,
}

const BLOCK: usize = 32;

impl<S: Source> Equalized<S> {
    pub fn new(input: S, shared: Arc<Shared>) -> Self {
        let design = design(&Eq::default(), 44100.0);
        let mut e = Equalized {
            input, shared, version: 0, gains: Vec::new(), pre: 0.0, filters: Vec::new(), memory: Vec::new(), on: false, limit: 1.0,
            frame: Vec::new(), next: 0, count: 0, mono: Vec::with_capacity(512), design,
        };
        e.update();
        // A new song starts with its final sound.
        e.gains.clone_from(&e.design.gains);
        e.pre = e.design.pre;
        e.filters = e.design.filters(&e.gains);
        e
    }

    fn update(&mut self) {
        let rate = f64::from(self.input.sample_rate().get());
        let version = self.shared.version.load(Ordering::Acquire);
        if version == self.version && rate == self.design.rate {
            return;
        }
        let eq = self.shared.eq.lock().unwrap().clone();
        self.version = version;
        self.design = design(&eq, rate);
        self.on = eq.on;
        if self.gains.len() != self.design.gains.len() {
            self.gains = vec![0.0; self.design.gains.len()];
            self.memory.clear();
        }
        self.filters = self.design.filters(&self.gains);
    }

    fn glide(&mut self) {
        let step = |now: &mut f64, to: f64| {
            let moved = *now != to;
            *now = if (to - *now).abs() < 0.005 { to } else { *now + (to - *now) * 0.06 };
            moved
        };
        step(&mut self.pre, self.design.pre);
        for (i, g) in self.gains.iter_mut().enumerate() {
            if step(g, self.design.gains[i]) {
                self.filters[i] = peaking(f64::from(self.design.centers[i]).min(self.design.rate * 0.49), self.design.width, *g, self.design.rate);
            }
        }
    }

    fn process(&mut self) {
        let channels = self.frame.len();
        if self.count.is_multiple_of(BLOCK) {
            self.update();
            self.glide();
        }
        self.count += 1;
        self.memory.resize(channels * self.filters.len(), [0.0; 2]);
        let pre = if self.pre == 0.0 { 1.0 } else { 10f64.powf(self.pre / 20.0) };
        let mut peak = 0f64;
        for (c, s) in self.frame.iter_mut().enumerate() {
            let mut x = f64::from(*s) * pre;
            for (i, f) in self.filters.iter().enumerate() {
                if self.gains[i] == 0.0 {
                    continue;
                }
                let m = &mut self.memory[c * self.filters.len() + i];
                let y = f.b[0] * x + m[0];
                m[0] = f.b[1] * x - f.a[0] * y + m[1];
                m[1] = f.b[2] * x - f.a[1] * y;
                x = y;
            }
            peak = peak.max(x.abs());
            *s = x as Sample;
        }
        // Only what the equalizer made too loud is held back.
        let need = if self.on && peak > 0.985 { 0.985 / peak } else { 1.0 };
        self.limit = if need < self.limit { need } else { (self.limit + (1.0 - self.limit) * 10.0 / self.design.rate).min(need) };
        if self.limit < 0.9999 {
            self.frame.iter_mut().for_each(|s| *s *= self.limit as Sample);
        }
        self.mono.push(self.frame.iter().sum::<Sample>() / channels as f32);
        if self.mono.len() == 512 {
            if let Ok(mut h) = self.shared.heard.try_lock() {
                let at = h.at;
                h.ring[at..at + 512].copy_from_slice(&self.mono);
                h.at = (at + 512) % WINDOW;
                h.rate = self.design.rate as f32;
                h.when = Instant::now();
            }
            self.shared.limited.store((-2000.0 * self.limit.log10()) as u32, Ordering::Relaxed);
            self.mono.clear();
        }
    }
}

impl<S: Source> Iterator for Equalized<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        if self.next >= self.frame.len() {
            self.frame.clear();
            self.next = 0;
            let first = self.input.next()?;
            let channels = usize::from(self.input.channels().get());
            self.frame.push(first);
            while self.frame.len() < channels {
                self.frame.push(self.input.next().unwrap_or(0.0));
            }
            self.process();
        }
        self.next += 1;
        Some(self.frame[self.next - 1])
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.input.size_hint()
    }
}

impl<S: Source> Source for Equalized<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.input.current_span_len()
    }
    fn channels(&self) -> ChannelCount {
        self.input.channels()
    }
    fn sample_rate(&self) -> SampleRate {
        self.input.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.input.total_duration()
    }
    fn try_seek(&mut self, to: Duration) -> Result<(), SeekError> {
        self.input.try_seek(to)?;
        self.frame.clear();
        self.next = 0;
        self.memory.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;

    fn tone(f: f32, level: f32) -> SamplesBuffer {
        let s: Vec<f32> = (0..44100).flat_map(|i| [level * (2.0 * std::f32::consts::PI * f * i as f32 / 44100.0).sin(); 2]).collect();
        SamplesBuffer::new(ChannelCount::new(2).unwrap(), SampleRate::new(44100).unwrap(), s)
    }

    /// How much a tone at `f` is raised, in dB, measured on the sound itself.
    fn measured(eq: &Eq, f: f32) -> f32 {
        let out: Vec<f32> = Equalized::new(tone(f, 0.01), Shared::new(eq)).collect();
        assert_eq!(out.len(), 88200);
        20.0 * (out[44100..].iter().fold(0f32, |m, s| m.max(s.abs())) / 0.01).log10()
    }

    #[test]
    fn the_sound_follows_the_sliders() {
        for count in [10, 31] {
            let mut eq = Eq { on: true, auto: false, ..Default::default() };
            eq.choose("Rock");
            eq.set_count(count);
            eq.set(4, -9.0);
            eq.set(5, 8.0);
            for (i, f) in centers(count).iter().enumerate().filter(|(_, f)| (40.0..15000.0).contains(*f)) {
                let got = measured(&eq, *f);
                assert!((got - eq.bands[i]).abs() < 0.35, "{count} bands, {f} Hz: {got} instead of {}", eq.bands[i]);
            }
        }
    }

    #[test]
    fn the_curve_stays_between_its_sliders() {
        for (count, rate) in [(10, 44100.0), (31, 44100.0), (31, 48000.0)] {
            let mut eq = Eq { on: true, auto: false, bands: vec![-6.0; 10], ..Default::default() };
            eq.set_count(count);
            for (f, db) in design(&eq, rate).curve(400).into_iter().filter(|(f, _)| (40.0..16000.0).contains(f)) {
                assert!((-7.5..-4.5).contains(&db), "{count} bands at {rate}: {db} at {f} Hz");
            }
        }
    }

    #[test]
    fn off_changes_nothing_and_loud_does_not_distort() {
        let mut eq = Eq { on: false, bands: vec![12.0; 10], preamp: 12.0, ..Default::default() };
        let same: Vec<f32> = Equalized::new(tone(440.0, 0.9), Shared::new(&eq)).collect();
        assert_eq!(same, tone(440.0, 0.9).collect::<Vec<_>>());
        eq.on = true;
        for auto in [true, false] {
            eq.auto = auto;
            assert!(Equalized::new(tone(440.0, 0.9), Shared::new(&eq)).all(|s| s.abs() <= 0.99));
        }
    }

    #[test]
    fn presets_bands_and_spectrum() {
        let mut eq = Eq::default();
        eq.choose("Jazz");
        let ten = eq.bands.clone();
        eq.set_count(31);
        assert_eq!((eq.bands.len(), eq.preset.as_str()), (31, "Jazz"));
        eq.set_count(10);
        assert!(eq.bands.iter().zip(&ten).all(|(a, b)| (a - b).abs() < 0.01), "{:?}", eq.bands);

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.json");
        eq.set(2, 7.0);
        eq.preamp = -2.0;
        let mine = eq.now("Rock");
        mine.write(&file).unwrap();
        eq.choose("Flat");
        eq.preamp = 0.0;
        eq.keep(Preset::read(&file).unwrap());
        assert_eq!((eq.preset.as_str(), &eq.bands, eq.preamp), ("Rock (mine)", &mine.bands, -2.0));
        std::fs::write(&file, "{}").unwrap();
        assert!(Preset::read(&file).is_err());

        eq.bands = vec![f32::NAN; 3];
        eq.tidy();
        assert_eq!(eq.bands, [0.0; 10]);
        eq.on = false;

        let shared = Shared::new(&eq);
        assert_eq!(Equalized::new(tone(1000.0, 0.5), shared.clone()).count(), 88200);
        let bars = shared.spectrum(60);
        let top = (0..60).max_by(|a, b| bars[*a].total_cmp(&bars[*b])).unwrap();
        assert_eq!(top, (60.0 * (1000f32 / 20.0).ln() / 1000f32.ln()) as usize);
    }
}
