//! Colours, gradients and small hand-drawn icons.
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub const fn grey(v: u8) -> Color32 {
    Color32::from_gray(v)
}
pub const TEXT: Color32 = grey(226);
/// Songs and sources that are not connected.
pub const OFFLINE: Color32 = grey(100);
/// Something needs a look.
pub const WARN: Color32 = Color32::from_rgb(245, 165, 70);
pub const BACK: Color32 = Color32::from_rgb(28, 29, 32);
pub const STRIPE: Color32 = Color32::from_rgb(35, 37, 41);
pub const SIDEBAR: Color32 = Color32::from_rgb(40, 42, 47);
pub const LINE: Color32 = grey(14);

/// The accent colour, as 0xRRGGBB. Everything highlighted comes from it.
static ACCENT: AtomicU32 = AtomicU32::new(0);

pub fn accent() -> Color32 {
    let [_, r, g, b] = ACCENT.load(Ordering::Relaxed).to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// Changes the accent colour of the whole window.
pub fn set_accent(ctx: &egui::Context, [r, g, b]: [u8; 3]) {
    let new = u32::from_be_bytes([0, r, g, b]);
    if ACCENT.swap(new, Ordering::Relaxed) != new {
        let fill = filled();
        ctx.all_styles_mut(|s| {
            s.visuals.selection.bg_fill = fill;
            s.visuals.selection.stroke.color = Color32::WHITE;
            s.visuals.hyperlink_color = accent();
            s.visuals.text_cursor.stroke.color = accent();
        });
    }
}

/// The accent colour, dark enough for white text on it.
fn deep(light: f32) -> Color32 {
    let c = accent();
    let shine = (0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())).max(1.0);
    let part = (light / shine).min(1.0);
    let f = |v: u8| (f32::from(v) * part) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

/// For buttons that are pressed or on.
pub fn filled() -> Color32 {
    deep(94.0)
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Uses a common system font close to the classic look, if there is one.
pub fn setup(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = fonts.families[&FontFamily::Proportional].clone();
    let dirs = ["/usr/share/fonts/truetype/liberation", "/usr/share/fonts/truetype/liberation2", "/usr/share/fonts/liberation-sans-fonts", "/usr/share/fonts/liberation", "/usr/share/fonts/TTF"];
    let mut load = |file: &str| {
        let data = dirs.iter().find_map(|d| std::fs::read(format!("{d}/{file}")).ok())?;
        fonts.font_data.insert(file.into(), Arc::new(egui::FontData::from_owned(data)));
        Some(file.to_string())
    };
    let (regular, heavy) = (load("LiberationSans-Regular.ttf"), load("LiberationSans-Bold.ttf"));
    let mut strong = names.clone();
    if let Some(f) = regular {
        names.insert(0, f);
    }
    if let Some(f) = heavy {
        strong.insert(0, f);
    }
    fonts.families.insert(FontFamily::Proportional, names);
    fonts.families.insert(FontFamily::Name("bold".into()), strong);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        for id in s.text_styles.values_mut() {
            id.size = 12.5;
        }
        s.visuals = egui::Visuals::dark();
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.slider_trailing_fill = true;
        s.interaction.selectable_labels = false;
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.fade.strength = 0.0;
    });
}

/// The heading of the column that sorts the list.
pub fn heading(p: &Painter, r: Rect) {
    gradient(p, r, 0.0, deep(98.0), deep(68.0));
}

/// A rectangle with rounded corners and a gradient from top to bottom.
pub fn gradient(p: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    let mix = |y: f32| egui::lerp(egui::Rgba::from(top)..=egui::Rgba::from(bottom), ((y - r.top()) / r.height()).clamp(0.0, 1.0)).into();
    let mut m = Mesh::default();
    m.colored_vertex(r.center(), mix(r.center().y));
    let steps = if radius > 0.0 { 6 } else { 0 };
    for (corner, start) in [(r.right_bottom(), 0.0), (r.left_bottom(), 90.0), (r.left_top(), 180.0), (r.right_top(), 270.0f32)] {
        let c = corner + (r.center() - corner).signum_xy() * radius;
        for i in 0..=steps {
            let a = (start + 90.0 * i as f32 / steps.max(1) as f32).to_radians();
            let v = if radius > 0.0 { c + vec2(a.cos(), a.sin()) * radius } else { corner };
            m.colored_vertex(v, mix(v.y));
        }
    }
    let n = m.vertices.len() as u32 - 1;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(m);
}

trait SignumXy {
    fn signum_xy(self) -> Self;
}
impl SignumXy for egui::Vec2 {
    fn signum_xy(self) -> Self {
        vec2(self.x.signum(), self.y.signum())
    }
}

pub fn selection(p: &Painter, r: Rect) {
    gradient(p, r, 0.0, deep(108.0), deep(76.0));
}

/// One line of text that ends in "…" when it does not fit.
pub fn cell(p: &Painter, r: Rect, text: &str, font: FontId, color: Color32, align: egui::Align) {
    if text.is_empty() || r.width() < 4.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
    let g = p.layout_job(job);
    let x = match align {
        egui::Align::Min => r.left(),
        egui::Align::Center => (r.center().x - g.size().x / 2.0).max(r.left()),
        egui::Align::Max => r.right() - g.size().x,
    };
    p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, color);
}

/// Text with a dark edge below that makes it stand out.
pub fn etched(p: &Painter, at: Pos2, align: Align2, text: &str, font: FontId, color: Color32) {
    p.text(at + vec2(0.0, 1.0), align, text, font.clone(), Color32::from_black_alpha(170));
    p.text(at, align, text, font, color);
}

pub fn poly(p: &Painter, points: Vec<Pos2>, color: Color32) {
    p.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// A triangle pointing right, or left when `s` is negative.
pub fn triangle(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let h = s.abs();
    let mut v = vec![c + vec2(-s * 0.8, -h), c + vec2(s, 0.0), c + vec2(-s * 0.8, h)];
    if s < 0.0 {
        v.reverse();
    }
    poly(p, v, color);
}

/// Two bars, `s` high to each side.
pub fn pause(p: &Painter, c: Pos2, s: f32, color: Color32) {
    for x in [-0.45, 0.45] {
        p.rect_filled(Rect::from_center_size(c + vec2(x * s, 0.0), vec2(s * 0.52, s * 1.75)), 0.5, color);
    }
}

pub fn note(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let w = Stroke::new(s * 0.16, color);
    let (l, r) = (c + vec2(-0.30, 0.0) * s, c + vec2(0.5, 0.0) * s);
    p.circle_filled(l + vec2(-0.17, 0.62) * s, s * 0.24, color);
    p.circle_filled(r + vec2(-0.17, 0.42) * s, s * 0.24, color);
    p.line_segment([l + vec2(0.0, 0.62) * s, l + vec2(0.0, -0.62) * s], w);
    p.line_segment([r + vec2(0.0, 0.42) * s, r + vec2(0.0, -0.82) * s], w);
    poly(p, vec![l + vec2(-0.07, -0.65) * s, r + vec2(0.07, -0.87) * s, r + vec2(0.07, -0.5) * s, l + vec2(-0.07, -0.28) * s], color);
}

/// A strip of film, `w` wide.
pub fn film(p: &Painter, c: Pos2, w: f32, color: Color32) {
    let r = Rect::from_center_size(c, vec2(w, w * 0.78));
    p.rect_stroke(r, w * 0.08, Stroke::new((w * 0.08).max(1.2), color), egui::StrokeKind::Inside);
    for side in [-1.0, 1.0] {
        for i in -1..=1 {
            p.rect_filled(Rect::from_center_size(c + vec2(side * w * 0.34, i as f32 * w * 0.2), vec2(w, w) * 0.1), 0.0, color);
        }
    }
    triangle(p, c + vec2(w * 0.02, 0.0), w * 0.16, color);
}

pub fn drive(p: &Painter, c: Pos2, color: Color32, connected: bool) {
    let r = Rect::from_center_size(c, vec2(14.0, 9.0));
    if connected {
        p.rect_filled(r, 2.0, color);
        p.circle_filled(r.right_center() - vec2(3.5, 0.0), 1.4, Color32::from_rgb(120, 230, 120));
        p.line_segment([r.left_center() + vec2(2.5, 0.0), r.left_center() + vec2(7.0, 0.0)], Stroke::new(1.0, Color32::from_white_alpha(170)));
    } else {
        p.rect_stroke(r, 2.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
        p.line_segment([r.left_bottom() + vec2(0.0, 2.0), r.right_top() - vec2(0.0, 2.0)], Stroke::new(1.0, color));
    }
}

pub fn lines(p: &Painter, c: Pos2, color: Color32) {
    for y in [-4.0, -1.0, 2.0, 5.0] {
        p.hline(c.x - 5.5..=c.x + 5.5, c.y + y - 0.5, Stroke::new(1.3, color));
    }
}

pub fn gear(p: &Painter, c: Pos2, color: Color32) {
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        p.line_segment([c, c + vec2(a.cos(), a.sin()) * 6.5], Stroke::new(2.0, color));
    }
    p.circle_filled(c, 4.6, color);
    p.circle_filled(c, 1.8, SIDEBAR);
}

pub fn speaker(p: &Painter, c: Pos2, waves: usize, color: Color32) {
    p.rect_filled(Rect::from_center_size(c - vec2(3.5, 0.0), vec2(3.0, 4.5)), 0.0, color);
    poly(p, vec![c + vec2(-3.0, -2.0), c + vec2(1.0, -5.0), c + vec2(1.0, 5.0), c + vec2(-3.0, 2.0)], color);
    for i in 0..waves {
        let r = 3.5 + 2.6 * i as f32;
        let arc = (-4..=4).map(|a| c + vec2(0.5, 0.0) + vec2((a as f32 * 0.2).cos(), (a as f32 * 0.2).sin()) * r).collect();
        p.line(arc, Stroke::new(1.1, color));
    }
}

pub fn star(p: &Painter, c: Pos2, r: f32, color: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, color);
    for i in 0..10 {
        let a = (i as f32 * 36.0 - 90.0).to_radians();
        m.colored_vertex(c + vec2(a.cos(), a.sin()) * if i % 2 == 0 { r } else { r * 0.42 }, color);
    }
    for i in 0..10 {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
    }
    p.add(m);
}

pub fn shuffle(p: &Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(1.5, color);
    for d in [1.0, -1.0] {
        p.line(vec![c + vec2(-7.0, 3.5 * d), c + vec2(-3.5, 3.5 * d), c + vec2(2.0, -3.5 * d), c + vec2(4.0, -3.5 * d)], s);
        triangle(p, c + vec2(5.5, -3.5 * d), 2.8, color);
    }
}

pub fn repeat(p: &Painter, c: Pos2, one: bool, color: Color32) {
    let s = Stroke::new(1.5, color);
    p.line(vec![c + vec2(-6.5, 1.0), c + vec2(-6.5, -3.5), c + vec2(3.0, -3.5)], s);
    p.line(vec![c + vec2(6.5, -1.0), c + vec2(6.5, 3.5), c + vec2(-3.0, 3.5)], s);
    triangle(p, c + vec2(4.0, -3.5), 2.8, color);
    triangle(p, c + vec2(-4.0, 3.5), -2.8, color);
    if one {
        p.text(c, Align2::CENTER_CENTER, "1", bold(8.0), color);
    }
}

pub fn view_icon(p: &Painter, c: Pos2, view: rd_zentunes::library::View, color: Color32) {
    use rd_zentunes::library::View;
    let sq = |dx: f32, dy: f32, w: f32, h: f32| {
        p.rect_filled(Rect::from_center_size(c + vec2(dx, dy), vec2(w, h)), 0.5, color);
    };
    match view {
        View::List => [-4.5, -1.5, 1.5, 4.5].iter().for_each(|y| sq(0.0, *y, 13.0, 1.4)),
        View::AlbumList => {
            for y in [-3.0, 3.0] {
                sq(-4.0, y, 5.0, 4.6);
                sq(3.5, y - 1.3, 7.0, 1.3);
                sq(3.5, y + 1.3, 7.0, 1.3);
            }
        }
        View::Grid => [-3.0, 3.0].iter().for_each(|x| [-3.0, 3.0].iter().for_each(|y| sq(*x, *y, 5.0, 5.0))),
        View::CoverFlow => {
            sq(0.0, 0.0, 7.0, 8.0);
            sq(-5.5, 0.0, 1.4, 6.5);
            sq(5.5, 0.0, 1.4, 6.5);
            sq(-8.0, 0.0, 1.2, 5.0);
            sq(8.0, 0.0, 1.2, 5.0);
        }
    }
}
