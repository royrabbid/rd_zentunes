//! Covers: the grid and Cover Flow.
use crate::app::{App, Cmd};
use crate::chrome::ink;
use crate::paint::{self, bold, cell, font, gradient, grey};
use eframe::egui::{self, pos2, vec2, Align, Color32, Id, Mesh, Painter, Pos2, Rect, ScrollArea, Sense, Stroke, TextureHandle, Ui, Vec2};

const UV: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

/// Draws a picture as large as fits, keeping its shape.
pub fn fit(p: &Painter, t: &TextureHandle, area: Rect) {
    let s = t.resolution_vec2();
    let k = (area.width() / s.x).min(area.height() / s.y);
    p.image(t.id(), Rect::from_center_size(area.center(), s * k), UV, Color32::WHITE);
}

/// The square middle of a picture, for videos and other wide ones.
fn square(t: &TextureHandle) -> Rect {
    let s = t.resolution_vec2();
    let part = Vec2::splat(s.min_elem()) / s;
    Rect::from_center_size(UV.center(), part)
}

/// The round button on the picture of an album or season.
pub fn play_button(ui: &Ui, c: Pos2, id: Id) -> egui::Response {
    let b = ui.interact(Rect::from_center_size(c, Vec2::splat(44.0)), id, Sense::click()).on_hover_text("Play all of it");
    let p = ui.painter();
    p.circle_filled(c, 20.0, Color32::from_black_alpha(if b.hovered() { 210 } else { 140 }));
    p.circle_stroke(c, 20.0, Stroke::new(1.5, Color32::WHITE));
    paint::triangle(p, c + vec2(2.0, 0.0), 8.0, Color32::WHITE);
    b
}

/// An album cover, or a note when there is none. Faded when not connected.
pub fn cover(app: &App, p: &Painter, r: Rect, key: &str, songs: &[u32], ready: bool) {
    match app.cover(key, songs) {
        Some(t) => drop(p.image(t.id(), r, square(&t), Color32::from_white_alpha(if ready { 255 } else { 90 }))),
        None => {
            gradient(p, r, 0.0, grey(if ready { 78 } else { 46 }), grey(if ready { 54 } else { 38 }));
            let ink = grey(if ready { 135 } else { 74 });
            if songs.first().is_some_and(|id| app.lib.tracks[id].is_video()) {
                paint::film(p, r.center(), r.width() * 0.42, ink);
            } else {
                paint::note(p, r.center(), r.width() * 0.25, ink);
            }
        }
    }
    p.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_black_alpha(if ready { 90 } else { 40 })), egui::StrokeKind::Outside);
}

impl App {
    pub fn grid(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let albums = self.albums.clone();
        egui::Panel::top("size").frame(egui::Frame::NONE.fill(grey(46)).inner_margin(4.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{} {}", rd_zentunes::text::thousands(albums.len()), if self.videos { "seasons and videos" } else { "albums" })).color(grey(210)));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let mut size = self.lib.settings.grid_size;
                    if ui.add(egui::Slider::new(&mut size, 90.0..=250.0).show_value(false)).on_hover_text("Cover size").changed() {
                        out.push(Cmd::GridSize(size));
                    }
                });
            });
        });
        ui.painter().rect_filled(ui.available_rect_before_wrap(), 0.0, grey(24));
        let size = self.lib.settings.grid_size;
        let columns = (((ui.available_width() - 24.0) / (size + 22.0)).floor() as usize).max(1);
        let step = vec2((ui.available_width() - 24.0) / columns as f32, size + 58.0);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut scroll = ScrollArea::vertical().id_salt("grid").auto_shrink(false);
        if self.scroll_to.take() == Some(0) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_rows(ui, step.y, albums.len().div_ceil(columns), |ui, range| {
            for line in range {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), step.y), Sense::hover());
                for (i, a) in albums.iter().enumerate().skip(line * columns).take(columns) {
                    let left = r.left() + 6.0 + step.x * (i % columns) as f32 + (step.x - size) / 2.0;
                    let art = Rect::from_min_size(pos2(left, r.top() + 12.0), Vec2::splat(size));
                    let ready = a.tracks.iter().any(|t| self.available(&self.lib.tracks[t]));
                    let on = a.tracks.iter().all(|t| self.selection.contains(t));
                    let resp = ui.interact(art.with_max_y(art.bottom() + 46.0), Id::unique(("album", i)), Sense::click());
                    let p = ui.painter();
                    if on {
                        p.rect_filled(art.expand(4.0), 3.0, paint::accent());
                    }
                    cover(self, p, art, &a.key, &a.tracks, ready);
                    let text = |n: f32| Rect::from_min_size(art.left_bottom() + vec2(0.0, 5.0 + 14.0 * n), vec2(size, 14.0));
                    cell(p, text(0.0), &a.title, bold(11.5), grey(if ready { 240 } else { 120 }), Align::Min);
                    cell(p, text(1.0), &a.artist, font(11.5), grey(if ready { 170 } else { 100 }), Align::Min);
                    cell(p, text(if a.artist.is_empty() { 1.0 } else { 2.0 }), &a.note, font(11.0), grey(if ready { 140 } else { 90 }), Align::Min);
                    let mut resp = resp;
                    let mut play = false;
                    if ready && ui.rect_contains_pointer(art) {
                        let b = play_button(ui, art.center(), Id::unique(("play", i)));
                        play = b.clicked();
                        // The button covers the tile: the menu has to open from it too.
                        resp = resp.union(b);
                    }
                    // A video of its own has nothing more to show.
                    let single = a.tracks.len() == 1 && self.lib.tracks[&a.tracks[0]].is_video();
                    if play || (single && resp.double_clicked()) {
                        out.push(Cmd::PlayAll(a.tracks.clone()));
                    } else if resp.double_clicked() {
                        out.push(Cmd::OpenAlbum(Some(a.key.clone())));
                    } else if resp.clicked() {
                        out.push(Cmd::Select(a.tracks.clone()));
                    }
                    // Several tiles can be chosen before the menu is opened.
                    if resp.secondary_clicked() && !on {
                        out.push(Cmd::Select(a.tracks.clone()));
                    }
                    resp.context_menu(|ui| {
                        let ids = if on { self.selected() } else { a.tracks.clone() };
                        self.menu(ui, &ids, Cmd::PlayAll(ids.clone()), out);
                    });
                }
            }
        });
    }

    pub fn cover_flow(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let area = ui.max_rect();
        let resp = ui.allocate_rect(area, Sense::click());
        let albums = &self.albums;
        if albums.is_empty() {
            return;
        }
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let last = albums.len() - 1;
        let mut target = self.flow_target.get().min(last);
        let wheel = ui.input(|i| i.smooth_scroll_delta);
        let wheel = if wheel.x.abs() > wheel.y.abs() { wheel.x } else { wheel.y };
        let mut at = self.flow.get();
        if resp.hovered() && wheel != 0.0 {
            at = (at - wheel / 60.0).clamp(0.0, last as f32);
            target = at.round() as usize;
        } else {
            // Glide to the chosen cover; jump most of the way if it is far.
            let gap = target as f32 - at;
            at = if gap.abs() > 12.0 { target as f32 - 12.0 * gap.signum() } else { at };
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            at += (target as f32 - at) * (1.0 - (-9.0 * dt).exp());
            if (target as f32 - at).abs() < 0.002 {
                at = target as f32;
            } else {
                ui.ctx().request_repaint();
            }
        }
        self.flow.set(at);

        let size = (area.height() * 0.62).min(area.width() * 0.5);
        let floor = area.top() + 18.0 + size;
        let middle = area.center().x;
        let reach = ((area.width() / 2.0 / (size * 0.24)).ceil() as usize + 2).min(24);
        let near = at.round() as usize;
        let mut shown: Vec<usize> = (near.saturating_sub(reach)..=(near + reach).min(last)).collect();
        // Far covers first, so nearer ones are drawn over them.
        shown.sort_by(|a, b| (*b as f32 - at).abs().total_cmp(&(*a as f32 - at).abs()));
        let click = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.double_clicked());
        let mut hit = None;
        for i in shown {
            let a = &albums[i];
            let d = i as f32 - at;
            let turn = d.clamp(-1.0, 1.0);
            let x = middle + turn * size * 0.52 + (d - turn) * size * 0.24;
            let q = Quad { x, floor, size, angle: turn * 68f32.to_radians(), depth: turn.abs() * 0.35 };
            let ready = a.tracks.iter().any(|t| self.available(&self.lib.tracks[t]));
            q.draw(&p, self.cover(&a.key, &a.tracks), if ready { 255 } else { 95 });
            if click.is_some_and(|c| q.bounds().contains(c)) {
                hit = Some(i);
            }
        }
        if let Some(i) = hit {
            if resp.double_clicked() && i == near {
                out.push(Cmd::PlayAll(albums[i].tracks.clone()));
            } else {
                target = i;
                out.push(Cmd::Select(albums[i].tracks.clone()));
            }
        }
        let a = &albums[near.min(last)];
        let ready = a.tracks.iter().any(|t| self.available(&self.lib.tracks[t]));
        let line = |up: f32| Rect::from_min_max(pos2(area.left() + 20.0, area.bottom() - up - 17.0), pos2(area.right() - 20.0, area.bottom() - up));
        let light = if ready { Color32::WHITE } else { ink(false, false) };
        cell(&p, line(42.0), &a.title, bold(13.0), light, Align::Center);
        cell(&p, line(26.0), &if a.note.is_empty() { a.artist.clone() } else { format!("{}  {}", a.artist, a.note) }, font(12.5), light, Align::Center);

        let bar = Rect::from_center_size(pos2(middle, area.bottom() - 14.0), vec2((area.width() * 0.6).max(100.0), 12.0));
        let slide = ui.interact(bar.expand(3.0), Id::unique("flow bar"), Sense::click_and_drag());
        p.rect_filled(bar, 6.0, grey(45));
        p.rect_stroke(bar, 6.0, Stroke::new(1.0, grey(95)), egui::StrokeKind::Middle);
        let room = bar.width() - 44.0;
        if let (true, Some(m)) = (slide.is_pointer_button_down_on() || slide.clicked(), slide.interact_pointer_pos()) {
            target = (((m.x - bar.left() - 22.0) / room).clamp(0.0, 1.0) * last as f32).round() as usize;
            ui.ctx().request_repaint();
        }
        let knob = Rect::from_min_size(pos2(bar.left() + room * at / last.max(1) as f32, bar.top()), vec2(44.0, 12.0));
        gradient(&p, knob, 6.0, grey(190), grey(110));
        self.flow_target.set(target);
    }
}

/// A square standing on the floor, turned around its vertical middle.
struct Quad {
    x: f32,
    floor: f32,
    size: f32,
    angle: f32,
    depth: f32,
}

impl Quad {
    /// Screen x, top and bottom at `t` from the left edge (0) to the right (1).
    fn edge(&self, t: f32) -> (f32, f32, f32) {
        let u = t - 0.5;
        let k = 2.4 / (2.4 + self.depth - u * self.angle.sin());
        let mid = self.floor - self.size * 0.5;
        (self.x + u * self.angle.cos() * self.size * k, mid - self.size * 0.5 * k, mid + self.size * 0.5 * k)
    }

    fn bounds(&self) -> Rect {
        let (l, r) = (self.edge(0.0), self.edge(1.0));
        Rect::from_min_max(pos2(l.0, l.1.min(r.1)), pos2(r.0, l.2.max(r.2)))
    }

    fn draw(&self, p: &Painter, picture: Option<TextureHandle>, light: u8) {
        // Thin strips, because one skewed quad would bend the picture.
        const N: usize = 16;
        let mut back = Mesh::default();
        let mut front = picture.as_ref().map(|t| Mesh::with_texture(t.id()));
        let part = picture.as_ref().map_or(UV, square);
        let shade = |k: f32| grey((f32::from(light) * k) as u8);
        for i in 0..=N {
            let t = i as f32 / N as f32;
            let (x, top, bottom) = self.edge(t);
            let deep = bottom + (bottom - top) * 0.45;
            // The picture, then its reflection fading into the floor.
            let corners = [(top, 0.0, shade(1.0)), (bottom, 1.0, shade(1.0)), (bottom + 1.0, 1.0, shade(0.32)), (deep, 0.55, Color32::BLACK)];
            for (y, v, color) in corners {
                back.colored_vertex(pos2(x, y), if picture.is_some() { Color32::BLACK } else { color.gamma_multiply(1.0).lerp_to_gamma(Color32::BLACK, 0.55 - 0.25 * (1.0 - v)) });
                if let Some(m) = &mut front {
                    m.vertices.push(egui::epaint::Vertex { pos: pos2(x, y), uv: part.lerp_inside(vec2(t, v)), color });
                }
            }
            if i > 0 {
                let n = (i as u32 - 1) * 4;
                for m in std::iter::once(&mut back).chain(front.as_mut()) {
                    for s in [0, 2] {
                        m.add_triangle(n + s, n + s + 1, n + s + 4);
                        m.add_triangle(n + s + 1, n + s + 5, n + s + 4);
                    }
                }
            }
        }
        p.add(back);
        match front {
            Some(m) => drop(p.add(m)),
            None => {
                let b = self.bounds();
                if self.angle.abs() < 0.3 {
                    paint::note(p, b.center(), b.width() * 0.25, grey(light / 2));
                }
            }
        }
    }
}
