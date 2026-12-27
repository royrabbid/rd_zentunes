//! Album covers, loaded in the background. Small copies are kept on this
//! computer, so covers still show when their source is not connected.
use lofty::prelude::*;
use lofty::probe::Probe;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};

pub const SIZE: u32 = 256;

pub struct Job {
    pub key: u64,
    /// None when the source is not connected: only the kept copy is tried.
    pub song: Option<PathBuf>,
}

pub struct Cover {
    pub key: u64,
    /// Width, height and RGBA pixels.
    pub image: Option<(u32, u32, Vec<u8>)>,
}

#[derive(Clone, Default)]
pub struct Loader {
    jobs: Arc<(Mutex<Vec<Job>>, Condvar)>,
}

impl Loader {
    pub fn new(cache: PathBuf, tx: Sender<Cover>, wake: impl Fn() + Send + Clone + 'static) -> Self {
        let loader = Loader::default();
        for _ in 0..2 {
            let (jobs, cache, tx, wake) = (loader.jobs.clone(), cache.clone(), tx.clone(), wake.clone());
            std::thread::spawn(move || loop {
                let job = {
                    let mut q = jobs.0.lock().unwrap();
                    loop {
                        // Newest first: that is what is on screen now.
                        match q.pop() {
                            Some(j) => break j,
                            None => q = jobs.1.wait(q).unwrap(),
                        }
                    }
                };
                let image = std::panic::catch_unwind(|| load(&cache, &job)).ok().flatten();
                if tx.send(Cover { key: job.key, image }).is_err() {
                    return;
                }
                wake();
            });
        }
        loader
    }

    pub fn request(&self, job: Job) {
        self.jobs.0.lock().unwrap().push(job);
        self.jobs.1.notify_one();
    }
}

fn load(cache: &Path, job: &Job) -> Option<(u32, u32, Vec<u8>)> {
    let kept = cache.join(format!("{:016x}.jpg", job.key));
    if let Ok(i) = image::open(&kept) {
        let i = i.to_rgba8();
        return Some((i.width(), i.height(), i.into_raw()));
    }
    let song = job.song.as_ref()?;
    let small = if crate::video::is_video(&song.to_string_lossy()) {
        let picture = embedded(song).or_else(|| in_folder(song.parent()?, true));
        picture.map(|p| p.thumbnail(SIZE, SIZE)).or_else(|| {
            let (w, h, rgba) = crate::video::picture(song, SIZE)?;
            Some(image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, rgba)?))
        })?
    } else {
        embedded(song).or_else(|| in_folder(song.parent()?, false))?.thumbnail(SIZE, SIZE)
    };
    let small = small.to_rgb8();
    let _ = std::fs::create_dir_all(cache);
    let _ = small.save(&kept);
    let small = image::DynamicImage::ImageRgb8(small).to_rgba8();
    Some((small.width(), small.height(), small.into_raw()))
}

fn embedded(song: &Path) -> Option<image::DynamicImage> {
    let file = Probe::open(song).ok()?.guess_file_type().ok()?.read().ok()?;
    let pictures = || file.tags().iter().flat_map(|t| t.pictures());
    let front = pictures().find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront);
    front.into_iter().chain(pictures()).find_map(|p| image::load_from_memory(p.data()).ok())
}

/// `named_only`: only pictures whose name says they are a cover.
fn in_folder(dir: &Path, named_only: bool) -> Option<image::DynamicImage> {
    let mut images = Vec::new();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".jpg") || name.ends_with(".jpeg") || name.ends_with(".png") {
            images.push((name, e.path()));
        }
    }
    images.sort();
    let stem = |n: &str| n.rsplit_once('.').map_or(String::new(), |p| p.0.to_string());
    let named = ["cover", "folder", "front", "album", "poster"].iter().find_map(|w| images.iter().find(|(n, _)| stem(n) == *w));
    // Otherwise only when there is no doubt: a folder of mixed songs can
    // hold covers of many albums.
    let full: Vec<_> = images.iter().filter(|(n, _)| !n.contains("small")).collect();
    let pick = named.or_else(|| (!named_only && full.len() == 1).then(|| full[0]))?;
    image::open(&pick.1).ok()
}
