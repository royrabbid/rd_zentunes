//! Where videos are shown: in the window, small beside the sidebar, or on the
//! whole screen.
use crate::app::{App, Cmd};
use crate::paint::{self, bold, cell, font, grey};
use eframe::egui::{pos2, vec2, Align, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, TextureId, Ui};
use eframe::glow::{self, HasContext};
use rd_zentunes::eq::{Eq, Shared};
use rd_zentunes::player::{Event, Player};
use rd_zentunes::text;
use rd_zentunes::video::Video;
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Plays music and videos, one at a time, behind the same controls.
pub struct Deck {
    music: Player,
    /// None without libmpv or OpenGL.
    pub video: Option<Video>,
    on_video: bool,
}

impl Deck {
    pub fn new(cc: &eframe::CreationContext, volume: f32, eq: Arc<Shared>) -> Self {
        let wake = || {
            let ctx = cc.egui_ctx.clone();
            move || ctx.request_repaint()
        };
        let video = cc.get_proc_address.clone().filter(|_| cc.gl.is_some()).as_ref().and_then(|f| Video::new(&**f, volume, wake()));
        Deck { music: Player::new(volume, eq, wake()), video, on_video: false }
    }
    /// The video player, while a video is what plays.
    pub fn screen(&self) -> Option<&Video> {
        self.video.as_ref().filter(|_| self.on_video)
    }
    pub fn play(&mut self, path: PathBuf, video: bool) {
        if video != self.on_video {
            self.stop();
            self.on_video = video && self.video.is_some();
        }
        match self.screen() {
            Some(v) => v.play(&path),
            None => self.music.play(path),
        }
    }
    pub fn stop(&mut self) {
        match self.screen() {
            Some(v) => v.stop(),
            None => self.music.stop(),
        }
        self.on_video = false;
    }
    pub fn toggle(&self) {
        self.screen().map_or_else(|| self.music.toggle(), Video::toggle);
    }
    pub fn seek(&self, to: Duration) {
        self.screen().map_or_else(|| self.music.seek(to), |v| v.seek(to));
    }
    pub fn set_volume(&self, v: f32) {
        self.music.set_volume(v);
        self.video.iter().for_each(|x| x.set_volume(v));
    }
    pub fn set_eq(&mut self, eq: &Eq) {
        self.video.iter_mut().for_each(|v| v.set_eq(eq));
    }
    pub fn is_playing(&self) -> bool {
        self.screen().map_or_else(|| self.music.is_playing(), Video::is_playing)
    }
    pub fn position(&self) -> Duration {
        self.screen().map_or_else(|| self.music.position(), Video::position)
    }
    pub fn event(&self) -> Option<Event> {
        self.screen().map_or(&self.music.events, |v| &v.events).try_recv().ok()
    }
}

/// The picture of the video, as an OpenGL texture.
pub struct Screen {
    gl: Arc<glow::Context>,
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
    pub id: TextureId,
    size: [i32; 2],
    /// The size it was last shown at, in pixels.
    want: Cell<[i32; 2]>,
}

impl Screen {
    pub fn new(frame: &mut eframe::Frame) -> Option<Screen> {
        let gl = frame.gl()?.clone();
        // SAFETY: plain OpenGL calls, in the window's own context.
        let (texture, framebuffer) = unsafe {
            let t = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            (t, gl.create_framebuffer().ok()?)
        };
        let id = frame.register_native_glow_texture(texture);
        Some(Screen { gl, texture, framebuffer, id, size: [0, 0], want: Cell::new([320, 180]) })
    }

    /// Draws the next picture, if there is one or the size has changed.
    pub fn update(&mut self, video: &Video) {
        let new = video.has_frame();
        let want = self.want.get();
        if !new && want == self.size {
            return;
        }
        // SAFETY: as above; what is bound here is unbound again.
        unsafe {
            let gl = &self.gl;
            if want != self.size {
                self.size = want;
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, want[0], want[1], 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(self.texture), 0);
            }
            video.draw(self.framebuffer.0.get(), want[0], want[1]);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
    }

    pub fn show(&self, ui: &Ui, r: Rect) {
        let k = ui.ctx().pixels_per_point();
        self.want.set([((r.width() * k).round() as i32).clamp(2, 8192), ((r.height() * k).round() as i32).clamp(2, 8192)]);
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
        ui.painter().image(self.id, r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
}

impl App {
    /// The video, filling the space it is given, with controls that hide.
    pub fn stage(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let area = ui.max_rect();
        let resp = ui.interact(area, Id::unique("stage"), Sense::click());
        if let Some(s) = &self.screen {
            s.show(ui, area);
        }
        if resp.double_clicked() {
            out.push(Cmd::Fullscreen(!self.fullscreen));
        }
        resp.context_menu(|ui| {
            let item = crate::chrome::item;
            item(ui, out, if self.player.is_playing() { "Pause" } else { "Play" }, "Space", true, Cmd::PlayPause);
            item(ui, out, if self.fullscreen { "Leave Full Screen" } else { "Full Screen" }, "F", true, Cmd::Fullscreen(!self.fullscreen));
            ui.separator();
            if let Some(id) = self.playing {
                item(ui, out, "Use This Frame as Picture", "", true, Cmd::FrameArt(self.art_keys(&[id])));
                ui.separator();
            }
            item(ui, out, "Next Subtitles", "S", true, Cmd::Cycle("sub"));
            item(ui, out, "Next Sound Track", "A", true, Cmd::Cycle("audio"));
            ui.separator();
            item(ui, out, "Equalizer", "Ctrl+E", true, Cmd::ToggleEq);
            item(ui, out, "Back to the List", "Esc", true, Cmd::Watch(false));
        });

        let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - 58.0), area.max);
        let top = Rect::from_min_size(area.min, vec2(area.width(), 40.0));
        let (still, at) = ui.input(|i| (i.pointer.time_since_last_movement(), i.pointer.hover_pos()));
        let over = at.is_some_and(|p| bar.contains(p) || top.contains(p));
        let on = !self.player.is_playing() || self.scrub.get().is_some() || (at.is_some() && (still < 2.5 || over));
        let shown = ui.ctx().animate_bool_with_time(Id::unique("stage controls"), on, 0.2);
        if shown <= 0.0 {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::None);
            }
            return;
        }
        let Some(t) = self.playing.and_then(|id| self.lib.tracks.get(&id)) else { return };
        let p = ui.painter().clone();
        let fade = |c: Color32| c.gamma_multiply(shown);
        paint::gradient(&p, top, 0.0, fade(Color32::from_black_alpha(190)), Color32::TRANSPARENT);
        paint::gradient(&p, bar, 0.0, Color32::TRANSPARENT, fade(Color32::from_black_alpha(220)));

        let back = Rect::from_min_size(area.min + vec2(10.0, 8.0), vec2(70.0, 24.0));
        let b = ui.interact(back, Id::unique("stage back"), Sense::click()).on_hover_text("Back to the list. The video goes on playing.");
        p.rect_filled(back, 4.0, fade(Color32::from_white_alpha(if b.hovered() { 60 } else { 30 })));
        p.text(back.center(), Align2::CENTER_CENTER, "◀  List", font(12.5), fade(Color32::WHITE));
        if b.clicked() {
            out.push(Cmd::Watch(false));
        }
        let name = |y: f32| Rect::from_min_max(pos2(back.right() + 14.0, area.top() + y), pos2(area.right() - 14.0, area.top() + y + 16.0));
        let about = t.about();
        cell(&p, name(if about.is_empty() { 12.0 } else { 4.0 }), t.name(), bold(13.5), fade(Color32::WHITE), Align::Min);
        cell(&p, name(20.0), &about, font(12.0), fade(grey(200)), Align::Min);

        let y = bar.bottom() - 22.0;
        for (x, tip, cmd) in [(24.0, "Previous", Cmd::Previous), (56.0, "Play or pause", Cmd::PlayPause), (88.0, "Next", Cmd::Next)] {
            let c = pos2(bar.left() + x, y);
            let r = ui.interact(Rect::from_center_size(c, vec2(30.0, 30.0)), Id::unique(("stage", tip)), Sense::click()).on_hover_text(tip);
            let ink = fade(if r.hovered() { Color32::WHITE } else { grey(215) });
            match cmd {
                Cmd::PlayPause if self.player.is_playing() => [-4.0, 4.0].iter().for_each(|d| {
                    p.rect_filled(Rect::from_center_size(c + vec2(*d, 0.0), vec2(4.6, 16.0)), 0.5, ink);
                }),
                Cmd::PlayPause => paint::triangle(&p, c + vec2(1.0, 0.0), 9.0, ink),
                _ => {
                    let s = if matches!(cmd, Cmd::Next) { 5.0 } else { -5.0 };
                    paint::triangle(&p, c + vec2(-s * 0.8, 0.0), s, ink);
                    paint::triangle(&p, c + vec2(s * 0.9, 0.0), s, ink);
                }
            }
            if r.clicked() {
                out.push(cmd);
            }
        }
        let full = Rect::from_center_size(pos2(bar.right() - 24.0, y), vec2(30.0, 30.0));
        let r = ui.interact(full, Id::unique("stage full"), Sense::click()).on_hover_text("Full screen (F)");
        let s = Stroke::new(2.0, fade(if r.hovered() { Color32::WHITE } else { grey(215) }));
        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            // Corners pointing out, or in when it already fills the screen.
            let (tip, side) = if self.fullscreen { (3.0, 8.0) } else { (8.0, 3.0) };
            let at = |x: f32, y: f32| full.center() + vec2(x * dx, y * dy);
            p.line(vec![at(side, tip), at(tip, tip), at(tip, side)], s);
        }
        if r.clicked() {
            out.push(Cmd::Fullscreen(!self.fullscreen));
        }

        let track = Rect::from_min_max(pos2(bar.left() + 176.0, y - 3.0), pos2(full.left() - 72.0, y + 3.0));
        if track.width() < 40.0 {
            return;
        }
        let (part, now) = self.scrubber(ui, track.expand2(vec2(0.0, 8.0)), track, "stage scrub", t.millis, out);
        p.rect_filled(track, 3.0, fade(Color32::from_white_alpha(70)));
        p.rect_filled(Rect::from_min_max(track.min, pos2(track.left() + track.width() * part, track.bottom())), 3.0, fade(paint::accent()));
        let knob = pos2(track.left() + track.width() * part, y);
        p.circle_filled(knob, 7.0, fade(Color32::WHITE));
        p.text(track.left_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, text::clock(now), font(12.5), fade(Color32::WHITE));
        p.text(track.right_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, text::clock(t.millis), font(12.5), fade(Color32::WHITE));
    }

    /// The video small, in the pane under the sidebar.
    pub fn small_stage(&self, ui: &Ui, area: Rect, out: &mut Vec<Cmd>) {
        let Some(s) = &self.screen else { return };
        s.show(ui, area);
        let r = ui.interact(area, Id::unique("small stage"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Show the video large");
        if r.hovered() {
            ui.painter().rect_stroke(area, 0.0, Stroke::new(2.0, paint::accent()), StrokeKind::Inside);
        }
        if r.clicked() {
            out.push(Cmd::Watch(true));
        }
    }

    /// A bar for moving through what plays. Returns how far along to draw it,
    /// from 0 to 1, and the time there.
    pub fn scrubber(&self, ui: &Ui, touch: Rect, bar: Rect, id: &'static str, millis: u64, out: &mut Vec<Cmd>) -> (f32, u64) {
        let resp = ui.interact(touch, Id::unique(id), Sense::click_and_drag());
        let at = |x: f32| ((x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        if let (true, Some(x)) = (resp.clicked(), resp.interact_pointer_pos()) {
            self.scrub.set(None);
            out.push(Cmd::Seek(at(x.x)));
        } else if let (true, Some(x)) = (resp.is_pointer_button_down_on(), resp.interact_pointer_pos()) {
            self.scrub.set(Some((id, at(x.x))));
        } else if let Some((_, s)) = self.scrub.get().filter(|s| s.0 == id) {
            self.scrub.set(None);
            out.push(Cmd::Seek(s));
        }
        let now = self.player.position().as_millis() as u64;
        match self.scrub.get() {
            Some((_, part)) => (part, (millis as f32 * part) as u64),
            None => (if millis > 0 { (now as f32 / millis as f32).min(1.0) } else { 0.0 }, now),
        }
    }
}
