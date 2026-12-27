//! The equalizer's window: one curve that is drawn, heard and dragged.
use crate::app::{App, Cmd, Pick};
use crate::paint::{self, bold, font, gradient, grey, accent};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, Shape, Stroke, StrokeKind, Ui};
use rd_zentunes::eq::{self, Eq, PRESETS, RANGE};

const BARS: usize = 96;
const PLOT: egui::Vec2 = vec2(676.0, 270.0);

/// Three sliders at different heights.
pub fn icon(p: &egui::Painter, c: egui::Pos2, color: Color32) {
    for (x, y) in [(-6.0, 2.5), (0.0, -3.5), (6.0, 0.5)] {
        p.vline(c.x + x, c.y - 7.5..=c.y + 7.5, Stroke::new(1.6, color));
        p.rect_filled(Rect::from_center_size(c + vec2(x, y), vec2(5.4, 4.0)), 1.0, color);
    }
}

fn hertz(f: f32) -> String {
    if f >= 1000.0 { format!("{}k", (f / 100.0).round() / 10.0) } else { format!("{f}") }
}

impl App {
    pub fn equalizer(&mut self, out: &mut Vec<Cmd>) {
        if !self.show_eq {
            return;
        }
        let mut open = true;
        let mut eq = self.lib.settings.eq.clone();
        let ctx = self.ctx.clone();
        egui::Window::new("Equalizer").id(Id::unique("equalizer")).open(&mut open).collapsible(false).resizable(false).default_pos(pos2(250.0, 80.0)).show(&ctx, |ui| {
            self.eq_controls(ui, &mut eq, out);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                self.preamp(ui, &mut eq);
                self.plot(ui, &mut eq);
            });
            ui.label(egui::RichText::new("Drag a knob, or hold Shift and draw the whole curve. Double-click a knob to set it to 0.").size(11.0).color(grey(140)));
        });
        if eq != self.lib.settings.eq {
            out.push(Cmd::Eq(eq));
        }
        self.show_eq = open;
    }

    fn eq_controls(&self, ui: &mut Ui, eq: &mut Eq, out: &mut Vec<Cmd>) {
        ui.horizontal(|ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
            let on = ui.ctx().animate_bool(Id::unique("eq on"), eq.on);
            let p = ui.painter();
            p.rect_filled(r, 10.0, grey(58).lerp_to_gamma(paint::filled(), on));
            p.circle_filled(pos2(egui::lerp(r.left() + 10.0..=r.right() - 10.0, on), r.center().y), 7.5, grey(235));
            if resp.on_hover_text("Turn the equalizer on or off").clicked() {
                eq.on ^= true;
            }
            ui.label(if eq.on { "On " } else { "Off" });
            ui.add_space(8.0);
            let name = if eq.preset.is_empty() { "Custom" } else { eq.preset.as_str() }.to_string();
            egui::ComboBox::from_id_salt("presets").selected_text(name).width(130.0).height(420.0).show_ui(ui, |ui| {
                let own: Vec<String> = eq.own.iter().map(|p| p.name.clone()).collect();
                for n in &own {
                    if ui.selectable_label(eq.preset == *n, n).clicked() {
                        eq.choose(n);
                        eq.on = true;
                    }
                }
                if !own.is_empty() {
                    ui.separator();
                }
                for (n, _) in PRESETS {
                    if ui.selectable_label(eq.preset == n, n).clicked() {
                        eq.choose(n);
                        eq.on = true;
                    }
                }
            });
            if ui.button("Save…").on_hover_text("Keep this curve as a preset of your own, in the list or in a file").clicked() {
                out.push(Cmd::SavePreset);
            }
            if ui.button("Load…").on_hover_text("Add a preset from a file, and use it").clicked() {
                out.push(Cmd::Pick(Pick::LoadPreset));
            }
            if eq.own.iter().any(|p| p.name == eq.preset) && ui.button("Delete").on_hover_text("Delete this preset. The curve stays.").clicked() {
                eq.own.retain(|p| p.name != eq.preset);
                eq.preset.clear();
            }
            if ui.button("Reset").clicked() {
                eq.choose("Flat");
                eq.preamp = 0.0;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (n, label, tip) in [(31, "31 bands", "A third of an octave each"), (10, "10 bands", "An octave each")] {
                    if ui.selectable_label(eq.bands.len() == n, label).on_hover_text(tip).clicked() && eq.bands.len() != n {
                        eq.set_count(n);
                    }
                }
            });
        });
    }

    fn preamp(&self, ui: &mut Ui, eq: &mut Eq) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let (r, resp) = ui.allocate_exact_size(vec2(58.0, PLOT.y - 24.0), Sense::click_and_drag());
            let resp = resp.on_hover_text("Volume before the equalizer");
            let track = Rect::from_center_size(pos2(r.center().x, r.center().y + 6.0), vec2(5.0, r.height() - 60.0));
            let y = |db: f32| egui::remap(db, -RANGE..=RANGE, track.bottom()..=track.top());
            if resp.double_clicked() {
                eq.preamp = 0.0;
            } else if let (true, Some(at)) = (resp.dragged(), resp.interact_pointer_pos()) {
                let db = egui::remap_clamp(at.y, track.top()..=track.bottom(), RANGE..=-RANGE);
                eq.preamp = if db.abs() < 0.4 { 0.0 } else { (db * 10.0).round() / 10.0 };
            }
            let p = ui.painter();
            p.rect_filled(r, 5.0, grey(26));
            p.text(r.center_top() + vec2(0.0, 13.0), Align2::CENTER_CENTER, "Preamp", font(11.5), grey(190));
            gradient(p, track, 2.5, grey(12), grey(40));
            p.hline(r.center().x - 11.0..=r.center().x + 11.0, y(0.0), Stroke::new(1.0, grey(80)));
            knob(p, pos2(r.center().x, y(eq.preamp)), eq.on, resp.hovered() || resp.dragged());
            // What is taken away to keep the sound clean: by "Auto", and now.
            let pre = eq::design(eq, 44100.0).pre;
            let limited = self.eq.limited();
            let (note, color) = if eq.on && limited > 0.3 { (format!("−{limited:.1} limit"), Color32::from_rgb(240, 150, 70)) } else { (format!("{pre:+.1} dB"), grey(165)) };
            p.text(r.center_bottom() - vec2(0.0, 11.0), Align2::CENTER_CENTER, note, font(11.0), color);
            ui.checkbox(&mut eq.auto, "Auto").on_hover_text("Lowers the volume just enough that raised bands cannot distort");
        });
    }

    fn plot(&self, ui: &mut Ui, eq: &mut Eq) {
        let (r, resp) = ui.allocate_exact_size(PLOT, Sense::click_and_drag());
        let p = ui.painter().with_clip_rect(r);
        gradient(&p, r, 5.0, Color32::from_rgb(20, 23, 29), Color32::from_rgb(28, 32, 40));
        let area = Rect::from_min_max(r.min + vec2(34.0, 24.0), r.max - vec2(16.0, 24.0));
        let x = |f: f32| egui::remap((f / 20.0).ln() / 1000f32.ln(), 0.0..=1.0, area.x_range());
        let y = |db: f32| egui::remap(db, -RANGE..=RANGE, area.bottom()..=area.top());

        // What is playing now.
        let id = Id::unique("spectrum");
        let mut bars: Vec<f32> = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| vec![0.0; BARS]);
        let fall = ui.input(|i| i.stable_dt).min(0.1) * 1.1;
        for (b, new) in bars.iter_mut().zip(self.eq.spectrum(BARS)) {
            *b = if new > *b { *b + (new - *b) * 0.6 } else { (*b - fall).max(new) };
        }
        let step = area.width() / BARS as f32;
        for (i, b) in bars.iter().enumerate().filter(|(_, b)| **b > 0.005) {
            let left = area.left() + step * i as f32;
            let bar = Rect::from_min_max(pos2(left + 0.7, area.bottom() - area.height() * b), pos2(left + step - 0.7, area.bottom()));
            gradient(&p, bar, 0.0, accent().lerp_to_gamma(Color32::BLACK, 0.45), accent().lerp_to_gamma(Color32::BLACK, 0.75));
        }
        if bars.iter().any(|b| *b > 0.0) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
        ui.data_mut(|d| d.insert_temp(id, bars));

        for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
            p.hline(area.x_range(), y(db), Stroke::new(1.0, Color32::from_white_alpha(if db == 0.0 { 46 } else { 16 })));
            p.text(pos2(area.left() - 8.0, y(db)), Align2::RIGHT_CENTER, format!("{db:+}").replace("+0", "0"), font(10.5), grey(130));
        }

        let centers = eq::centers(eq.bands.len());
        let nearest = |at: f32| (0..centers.len()).min_by(|a, b| (x(centers[*a]) - at).abs().total_cmp(&(x(centers[*b]) - at).abs())).unwrap_or(0);
        let held = Id::unique("eq band");
        let hover = resp.hover_pos().map(|h| nearest(h.x));
        let mut active = None;
        if let (true, Some(at)) = (resp.is_pointer_button_down_on() || resp.dragged(), resp.interact_pointer_pos()) {
            // The band the drag began on, or every band passed while drawing.
            let first = ui.data(|d| d.get_temp::<usize>(held));
            let draw = ui.input(|i| i.modifiers.shift);
            let now = nearest(at.x);
            let band = if draw { now } else { first.unwrap_or(now).min(centers.len() - 1) };
            let db = egui::remap_clamp(at.y, area.top()..=area.bottom(), RANGE..=-RANGE);
            // A plain click only grabs the knob, so double-clicks do not move it.
            if resp.dragged() {
                let from = first.filter(|_| draw).unwrap_or(band);
                for b in from.min(band)..=from.max(band) {
                    eq.set(b, db);
                }
                eq.on = true;
            }
            ui.data_mut(|d| d.insert_temp(held, band));
            active = Some(band);
        } else {
            ui.data_mut(|d| d.remove::<usize>(held));
        }
        if let (true, Some(b)) = (resp.double_clicked(), hover) {
            eq.set(b, 0.0);
        }
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if let (true, Some(b)) = (resp.hovered() && wheel != 0.0, hover) {
            eq.set(b, eq.bands[b] + wheel / 40.0);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }

        // The curve shown is the one the filters really make.
        let shown = Eq { on: true, auto: false, preamp: 0.0, ..eq.clone() };
        let line: Vec<egui::Pos2> = eq::design(&shown, 48000.0).curve(240).into_iter().map(|(f, db)| pos2(x(f), y((db as f32).clamp(-RANGE - 2.0, RANGE + 2.0)))).collect();
        let color = if eq.on { accent() } else { grey(110) };
        let zero = y(0.0);
        let mut fill = egui::Mesh::default();
        for (i, v) in line.iter().enumerate() {
            fill.colored_vertex(*v, color.gamma_multiply(0.34));
            fill.colored_vertex(pos2(v.x, zero), color.gamma_multiply(0.04));
            if i > 0 {
                let n = 2 * i as u32;
                fill.add_triangle(n - 2, n - 1, n);
                fill.add_triangle(n - 1, n, n + 1);
            }
        }
        p.add(Shape::mesh(fill));
        p.add(Shape::line(line, Stroke::new(2.2, color)));

        let many = centers.len() > 10;
        for (i, f) in centers.iter().enumerate() {
            let c = pos2(x(*f), y(eq.bands[i]));
            let hot = active == Some(i) || (active.is_none() && hover == Some(i));
            p.vline(c.x, area.y_range(), Stroke::new(1.0, Color32::from_white_alpha(if hot { 40 } else { 12 })));
            if many {
                p.circle_filled(c, if hot { 6.0 } else { 4.2 }, if eq.on { grey(236) } else { grey(150) });
                p.circle_stroke(c, if hot { 6.0 } else { 4.2 }, Stroke::new(1.2, grey(20)));
            } else {
                knob(&p, c, eq.on, hot);
            }
            if !many || i % 3 == 2 || hot {
                if hot && many {
                    p.rect_filled(Rect::from_center_size(pos2(c.x, area.bottom() + 12.0), vec2(38.0, 14.0)), 2.0, Color32::from_rgb(28, 32, 40));
                }
                p.text(pos2(c.x, area.bottom() + 12.0), Align2::CENTER_CENTER, hertz(*f), if hot { bold(11.0) } else { font(10.5) }, grey(if hot { 240 } else { 150 }));
            }
            if hot {
                p.text(pos2(c.x.clamp(area.left() + 16.0, area.right() - 16.0), area.top() - 12.0), Align2::CENTER_CENTER, format!("{:+.1} dB", eq.bands[i]), bold(11.5), color);
            }
        }
        p.rect_stroke(r, 5.0, Stroke::new(1.0, grey(12)), StrokeKind::Inside);
    }
}

fn knob(p: &egui::Painter, c: egui::Pos2, on: bool, hot: bool) {
    let r = Rect::from_center_size(c, vec2(22.0, 13.0));
    let k = if hot { 25 } else { 0 };
    gradient(p, r, 4.0, grey(if on { 230 } else { 150 } + k), grey(if on { 150 } else { 95 } + k));
    p.rect_stroke(r, 4.0, Stroke::new(1.0, grey(14)), StrokeKind::Outside);
    p.hline(r.left() + 4.0..=r.right() - 4.0, c.y, Stroke::new(1.6, if on { paint::accent().lerp_to_gamma(Color32::BLACK, 0.35) } else { grey(60) }));
}
