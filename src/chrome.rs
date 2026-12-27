//! Everything around the songs: menus, toolbar, sidebar, status bar, dialogs.
use crate::app::{App, Cmd, Dialog, Nav, Pick, Songs};
use crate::paint::{self, bold, cell, etched, font, gradient, grey, LINE, OFFLINE, SIDEBAR, TEXT};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CursorIcon, Frame, Id, Panel, Rect, Sense, Stroke, StrokeKind, Ui};
use rd_zentunes::eq::PRESETS;
use rd_zentunes::library::{Auto, Col, Repeat, View};
use rd_zentunes::text;

const VIEWS: [(View, &str); 4] = [(View::List, "as List"), (View::AlbumList, "as Album List"), (View::Grid, "as Grid"), (View::CoverFlow, "as Cover Flow")];
/// Colours to choose from, the usual one first.
const ACCENTS: [([u8; 3], &str); 9] = [
    (rd_zentunes::library::ACCENT, "Blue"), ([60, 190, 200], "Teal"), ([90, 195, 105], "Green"), ([225, 190, 60], "Yellow"), ([240, 145, 60], "Orange"),
    ([235, 90, 85], "Red"), ([240, 115, 170], "Pink"), ([165, 125, 240], "Purple"), ([165, 172, 182], "Grey"),
];
const HEADER: Color32 = Color32::from_rgb(140, 150, 168);

pub fn item(ui: &mut Ui, out: &mut Vec<Cmd>, label: &str, key: &str, enabled: bool, cmd: Cmd) {
    if ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(key)).clicked() {
        out.push(cmd);
        ui.close();
    }
}

fn tick(ui: &mut Ui, out: &mut Vec<Cmd>, on: bool, label: &str, key: &str, cmd: Cmd) {
    let label = format!("{} {label}", if on { "✔" } else { "    " });
    item(ui, out, &label, key, true, cmd);
}

impl App {
    pub fn draw(&mut self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        if self.watching && self.fullscreen {
            egui::CentralPanel::default().frame(Frame::NONE.fill(Color32::BLACK)).show(ui, |ui| self.stage(ui, out));
            return;
        }
        Panel::top("menu").frame(Frame::NONE.fill(grey(36)).inner_margin(vec2(4.0, 1.0))).show(ui, |ui| self.menus(ui, out));
        Panel::top("toolbar").frame(Frame::NONE).exact_size(62.0).show(ui, |ui| self.toolbar(ui, out));
        Panel::bottom("status").frame(Frame::NONE).exact_size(26.0).show(ui, |ui| self.status(ui, out));
        Panel::left("sidebar").frame(Frame::NONE.fill(SIDEBAR)).resizable(true).default_size(200.0).size_range(140.0..=360.0).show(ui, |ui| self.sidebar(ui, out));
        egui::CentralPanel::default().frame(Frame::NONE.fill(paint::BACK)).show(ui, |ui| if self.watching { self.stage(ui, out) } else { self.content(ui, out) });
    }

    fn menus(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let s = &self.lib.settings;
        let picked = self.selected();
        let one = picked.first().copied();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                item(ui, out, "Add Source…", "Ctrl+O", true, Cmd::Pick(Pick::Source));
                item(ui, out, "Add Files…", "", true, Cmd::Pick(Pick::Files));
                item(ui, out, "Rescan All Sources", "F5", !self.lib.sources.is_empty(), Cmd::Rescan(None));
                ui.separator();
                item(ui, out, "New Playlist", "Ctrl+N", true, Cmd::NewPlaylist(Vec::new()));
                item(ui, out, "New Playlist from Selection", "", one.is_some(), Cmd::NewPlaylist(picked.clone()));
                item(ui, out, "Import Playlist…", "", true, Cmd::Pick(Pick::M3u));
                let list = if let Nav::Playlist(id) = self.nav { Some(id) } else { None };
                item(ui, out, "Export Playlist…", "", list.is_some(), Cmd::Pick(Pick::Export(list.unwrap_or(0))));
                ui.separator();
                item(ui, out, "Import Library XML…", "", !self.lib.tracks.is_empty(), Cmd::Pick(Pick::Xml));
                ui.separator();
                item(ui, out, "Get Info", "Ctrl+I", one.is_some(), Cmd::Info(one.unwrap_or(0)));
                item(ui, out, "Edit Tags…", "Ctrl+T", one.is_some(), Cmd::EditTags(picked.clone()));
                item(ui, out, "Show in File Manager", "Ctrl+R", one.is_some(), Cmd::Reveal(one.unwrap_or(0)));
                ui.separator();
                item(ui, out, "Exit", "Ctrl+Q", true, Cmd::Quit);
            });
            ui.menu_button("Edit", |ui| {
                item(ui, out, "Select All", "Ctrl+A", true, Cmd::SelectAll);
                item(ui, out, "Select None", "", one.is_some(), Cmd::Select(Vec::new()));
                ui.separator();
                item(ui, out, "Remove from Playlist", "Delete", one.is_some() && matches!(self.nav, Nav::Playlist(_)), Cmd::RemoveFromPlaylist);
                item(ui, out, "Remove from Library…", if matches!(self.nav, Nav::Playlist(_)) { "" } else { "Delete" }, one.is_some() && self.nav != Nav::Removed, Cmd::AskRemove(picked.clone()));
                ui.separator();
                item(ui, out, "Preferences…", "Ctrl+,", true, Cmd::Preferences);
            });
            ui.menu_button("View", |ui| {
                for (v, label) in VIEWS {
                    tick(ui, out, self.view() == v, label, "", Cmd::View(v));
                }
                ui.separator();
                tick(ui, out, s.browser, "Column Browser", "Ctrl+B", Cmd::ToggleBrowser);
                tick(ui, out, s.artwork, "Artwork", "Ctrl+G", Cmd::ToggleArtwork);
                tick(ui, out, self.show_eq, "Equalizer", "Ctrl+E", Cmd::ToggleEq);
                ui.separator();
                let video = self.player.screen().is_some();
                item(ui, out, "Show Video", "", video && !self.watching, Cmd::Watch(true));
                item(ui, out, "Full Screen Video", "F", video, Cmd::Fullscreen(true));
                ui.separator();
                ui.menu_button("Columns", |ui| self.column_menu(ui, out));
            });
            ui.menu_button("Controls", |ui| {
                item(ui, out, if self.player.is_playing() { "Pause" } else { "Play" }, "Space", true, Cmd::PlayPause);
                item(ui, out, "Next", "Ctrl+Right", self.playing.is_some(), Cmd::Next);
                item(ui, out, "Previous", "Ctrl+Left", self.playing.is_some(), Cmd::Previous);
                item(ui, out, "Go to Current Song", "Ctrl+L", self.playing.is_some(), Cmd::ShowCurrent);
                ui.separator();
                tick(ui, out, s.shuffle, "Shuffle", "", Cmd::Shuffle);
                let repeat = match s.repeat {
                    Repeat::Off => "Repeat: Off",
                    Repeat::All => "Repeat: All",
                    Repeat::One => "Repeat: One",
                };
                tick(ui, out, s.repeat != Repeat::Off, repeat, "", Cmd::Repeat);
                ui.separator();
                item(ui, out, "Volume Up", "Ctrl+Up", true, Cmd::Volume(s.volume + 0.05));
                item(ui, out, "Volume Down", "Ctrl+Down", true, Cmd::Volume(s.volume - 0.05));
            });
            ui.menu_button("Help", |ui| item(ui, out, "About rd_zentunes", "", true, Cmd::About));
        });
    }

    pub fn column_menu(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        for c in Col::ALL.into_iter().filter(|c| *c != Col::Name) {
            tick(ui, out, self.shown_columns().iter().any(|x| x.0 == c), self.col_label(c), "", Cmd::ToggleCol(c));
        }
    }

    // ---- Toolbar

    fn toolbar(&mut self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        gradient(&p, r, 0.0, grey(76), grey(48));
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, grey(12)));
        let y = r.center().y;
        for (dx, size, tip, cmd) in [(30.0, 14.0, "Previous", Cmd::Previous), (67.0, 18.0, "Play or pause", Cmd::PlayPause), (104.0, 14.0, "Next", Cmd::Next)] {
            let c = pos2(r.left() + dx, y);
            let b = Rect::from_center_size(c, egui::Vec2::splat(size * 2.0));
            let resp = ui.interact(b, Id::unique(tip), Sense::click()).on_hover_text(tip);
            let down = resp.is_pointer_button_down_on();
            p.circle_filled(c + vec2(0.0, 1.0), size, Color32::from_white_alpha(28));
            gradient(&p, b, size, if down { grey(56) } else { grey(116) }, if down { grey(80) } else { grey(70) });
            p.circle_stroke(c, size, Stroke::new(1.0, grey(20)));
            let ink = grey(if resp.hovered() { 255 } else { 215 });
            match cmd {
                Cmd::PlayPause if self.player.is_playing() => [-3.6, 3.6].iter().for_each(|x| {
                    p.rect_filled(Rect::from_center_size(c + vec2(*x, 0.0), vec2(4.2, 14.0)), 0.5, ink);
                }),
                Cmd::PlayPause => paint::triangle(&p, c + vec2(1.5, 0.0), 8.0, ink),
                _ => {
                    let s = if matches!(cmd, Cmd::Next) { 4.5 } else { -4.5 };
                    paint::triangle(&p, c + vec2(-s * 0.8, 0.0), s, ink);
                    paint::triangle(&p, c + vec2(s * 0.9, 0.0), s, ink);
                }
            }
            if resp.clicked() {
                out.push(cmd);
            }
        }
        self.volume(ui, Rect::from_center_size(pos2(r.left() + 188.0, y), vec2(76.0, 20.0)), out);

        let b = Rect::from_center_size(pos2(r.left() + 270.0, y), vec2(32.0, 24.0));
        let eq = ui.interact(b, Id::unique("equalizer button"), Sense::click()).on_hover_text("Equalizer (Ctrl+E)");
        let (up, low) = if self.show_eq { (30, 46) } else if eq.hovered() { (118, 86) } else { (98, 68) };
        gradient(&p, b, 4.0, grey(up), grey(low));
        p.rect_stroke(b, 4.0, Stroke::new(1.0, grey(20)), StrokeKind::Middle);
        crate::mixer::icon(&p, b.center(), if self.lib.settings.eq.on { paint::accent() } else { grey(215) });
        if eq.clicked() {
            out.push(Cmd::ToggleEq);
        }

        let right = r.right() - 14.0;
        let search = Rect::from_min_max(pos2(right - 170.0, y - 11.0), pos2(right, y + 11.0));
        let views = Rect::from_min_max(pos2(search.left() - 16.0 - 4.0 * 28.0, y - 11.0), pos2(search.left() - 16.0, y + 11.0));
        let (from, to) = (r.left() + 304.0, views.left() - 24.0);
        let width = (r.width() * 0.44).min(to - from);
        let mid = r.center().x.clamp(from + width / 2.0, to - width / 2.0);
        self.display(ui, Rect::from_center_size(pos2(mid, y), vec2(width, 50.0)), out);

        gradient(&p, views, 4.0, grey(98), grey(68));
        for (i, (v, label)) in VIEWS.into_iter().enumerate() {
            let b = Rect::from_min_size(views.min + vec2(28.0 * i as f32, 0.0), vec2(28.0, 22.0));
            let on = self.view() == v;
            if on {
                gradient(&p, b.shrink(0.5), 3.0, grey(30), grey(46));
            }
            paint::view_icon(&p, b.center(), v, if on { paint::accent() } else { grey(210) });
            if i > 0 {
                p.vline(b.left(), b.y_range(), Stroke::new(1.0, grey(34)));
            }
            if ui.interact(b, Id::unique(label), Sense::click()).on_hover_text(format!("View {label}")).clicked() {
                out.push(Cmd::View(v));
            }
        }
        p.rect_stroke(views, 4.0, Stroke::new(1.0, grey(20)), StrokeKind::Middle);

        p.rect_filled(search, 11.0, grey(26));
        p.rect_stroke(search, 11.0, Stroke::new(1.0, grey(100)), StrokeKind::Middle);
        let lens = search.left_center() + vec2(12.0, -1.0);
        p.circle_stroke(lens, 4.0, Stroke::new(1.5, grey(160)));
        p.line_segment([lens + vec2(3.0, 3.0), lens + vec2(6.0, 6.0)], Stroke::new(1.8, grey(160)));
        let inner = Rect::from_min_max(search.min + vec2(23.0, 3.0), search.max - vec2(22.0, 2.0));
        let before = self.search.clone();
        let edit = ui.put(inner, egui::TextEdit::singleline(&mut self.search).id(Id::unique("search")).hint_text("Search").frame(Frame::NONE).margin(vec2(0.0, 1.0)));
        if std::mem::take(&mut self.focus_search) {
            edit.request_focus();
        }
        if !self.search.is_empty() {
            let c = search.right_center() - vec2(12.0, 0.0);
            p.circle_filled(c, 6.5, grey(110));
            for d in [1.0, -1.0] {
                p.line_segment([c + vec2(-2.4, -2.4 * d), c + vec2(2.4, 2.4 * d)], Stroke::new(1.5, Color32::WHITE));
            }
            if ui.interact(Rect::from_center_size(c, vec2(16.0, 16.0)), Id::unique("clear"), Sense::click()).clicked() || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                self.search.clear();
            }
        }
        if self.search != before {
            self.searched();
        }
    }

    fn volume(&self, ui: &Ui, r: Rect, out: &mut Vec<Cmd>) {
        let p = ui.painter();
        let v = self.lib.settings.volume;
        paint::speaker(p, r.left_center() - vec2(10.0, 0.0), 0, grey(190));
        paint::speaker(p, r.right_center() + vec2(13.0, 0.0), 2, grey(190));
        let bar = Rect::from_center_size(r.center(), vec2(r.width(), 5.0));
        gradient(p, bar, 2.5, grey(18), grey(36));
        p.rect_filled(Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * v, bar.bottom())), 2.5, grey(150));
        let knob = pos2(bar.left() + bar.width() * v, r.center().y);
        gradient(p, Rect::from_center_size(knob, vec2(12.0, 12.0)), 6.0, grey(225), grey(150));
        p.circle_stroke(knob, 6.0, Stroke::new(1.0, grey(20)));
        let resp = ui.interact(r.expand2(vec2(6.0, 0.0)), Id::unique("volume"), Sense::click_and_drag()).on_hover_text(format!("Volume {:.0}%", v * 100.0));
        if let (true, Some(at)) = (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on(), resp.interact_pointer_pos()) {
            out.push(Cmd::Volume((at.x - bar.left()) / bar.width()));
        }
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if resp.hovered() && wheel != 0.0 {
            out.push(Cmd::Volume(v + wheel / 400.0));
        }
    }

    /// The display in the middle: what is playing, and how far along it is.
    fn display(&self, ui: &Ui, r: Rect, out: &mut Vec<Cmd>) {
        let p = ui.painter().with_clip_rect(r.expand(2.0));
        p.rect_stroke(r.translate(vec2(0.0, 1.0)), 5.0, Stroke::new(1.0, Color32::from_white_alpha(28)), StrokeKind::Middle);
        gradient(&p, r, 5.0, Color32::from_rgb(22, 26, 22), Color32::from_rgb(36, 42, 35));
        p.rect_stroke(r, 5.0, Stroke::new(1.0, grey(14)), StrokeKind::Middle);
        let ink = Color32::from_rgb(206, 222, 190);
        let line = |y: f32, side: f32| Rect::from_min_max(pos2(r.left() + side, r.top() + y), pos2(r.right() - side, r.top() + y + 15.0));
        let Some(t) = self.playing.and_then(|id| self.lib.tracks.get(&id)) else {
            if let Some(s) = self.scanning() {
                cell(&p, line(9.0, 10.0), "Updating your library", bold(12.5), ink, Align::Center);
                cell(&p, line(25.0, 10.0), &s, font(11.5), ink, Align::Center);
            } else {
                paint::note(&p, r.center() + vec2(0.0, 1.0), 17.0, Color32::from_rgb(82, 92, 76));
            }
            return;
        };
        cell(&p, line(3.0, 26.0), t.name(), bold(12.5), ink, Align::Center);
        cell(&p, line(18.0, 26.0), &t.about(), font(11.5), ink, Align::Center);

        let bar = Rect::from_min_max(pos2(r.left() + 52.0, r.bottom() - 13.5), pos2(r.right() - 52.0, r.bottom() - 6.5));
        let (part, shown) = self.scrubber(ui, bar.expand(4.0), bar, "scrub", t.millis, out);
        p.rect_stroke(bar, 1.0, Stroke::new(1.0, ink), StrokeKind::Middle);
        p.rect_filled(Rect::from_min_max(bar.min + vec2(1.5, 1.5), pos2(bar.left() + 1.5 + (bar.width() - 3.0) * part, bar.bottom() - 1.5)), 0.0, Color32::from_rgb(112, 130, 98));
        let k = pos2(bar.left() + bar.width() * part, bar.center().y);
        paint::poly(&p, vec![k + vec2(0.0, -4.5), k + vec2(4.5, 0.0), k + vec2(0.0, 4.5), k + vec2(-4.5, 0.0)], ink);
        p.text(bar.left_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, text::clock(shown), font(11.0), ink);
        p.text(bar.right_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, format!("-{}", text::clock(t.millis.saturating_sub(shown))), font(11.0), ink);

        let go = Rect::from_center_size(r.right_top() + vec2(-14.0, 14.0), vec2(16.0, 16.0));
        p.circle_filled(go.center(), 6.5, Color32::from_rgb(112, 130, 98));
        paint::triangle(&p, go.center() + vec2(0.5, 0.0), 3.2, Color32::from_rgb(22, 26, 22));
        if ui.interact(go, Id::unique("go"), Sense::click()).on_hover_text("Show it in the list").clicked() {
            out.push(Cmd::ShowCurrent);
        }
    }

    pub fn scanning(&self) -> Option<String> {
        let (id, s) = self.scans.iter().min_by_key(|s| s.0)?;
        Some(format!("Looking through {} — {} files so far", self.lib.source_name(*id), text::thousands(s.files)))
    }

    // ---- Sidebar

    fn sidebar(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        if self.lib.settings.artwork {
            let side = ui.available_width();
            Panel::bottom("artwork").frame(Frame::NONE).exact_size(side + 20.0).show_separator_line(false).show(ui, |ui| self.artwork(ui, out));
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            header(ui, "LIBRARY");
            self.entry(ui, Nav::All, "Music", out);
            self.entry(ui, Nav::Videos, "Videos", out);
            if self.nav == Nav::Removed || self.lib.tracks.values().any(|t| t.removed && !t.missing) {
                self.entry(ui, Nav::Removed, "Removed", out);
            }
            let lost = self.lib.tracks.values().filter(|t| t.missing && !t.removed).count();
            if self.nav == Nav::NotFound || lost > 0 {
                self.entry(ui, Nav::NotFound, &format!("Not Found ({lost})"), out);
            }
            if header(ui, "SOURCES").on_hover_text("Folders and drives with your music and videos").clicked() {
                out.push(Cmd::Pick(Pick::Source));
            }
            for s in &self.lib.sources {
                // Two with the same name are told apart by the folder they are in.
                let twin = self.lib.sources.iter().any(|o| o.id != s.id && o.name == s.name);
                let parent = s.root.parent().and_then(|p| p.file_name()).filter(|_| twin);
                let name = parent.map_or(s.name.clone(), |p| format!("{} ({})", s.name, p.to_string_lossy()));
                self.entry(ui, Nav::Source(s.id), &name, out);
            }
            let (r, add) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
            let ink = if add.hovered() { TEXT } else { HEADER };
            ui.painter().text(r.left_center() + vec2(18.0, 0.0), Align2::LEFT_CENTER, "+", bold(13.0), ink);
            ui.painter().text(r.left_center() + vec2(34.0, 0.0), Align2::LEFT_CENTER, "Add Source…", font(12.0), ink);
            if add.on_hover_text("Choose a folder or drive. You can also drop one on this window.").clicked() {
                out.push(Cmd::Pick(Pick::Source));
            }
            header(ui, "PLAYLISTS");
            for a in Auto::ALL {
                self.entry(ui, Nav::Auto(a), a.name(), out);
            }
            for l in &self.lib.playlists {
                self.entry(ui, Nav::Playlist(l.id), &l.name, out);
            }
            // The empty space below takes songs too, for a new playlist.
            let rest = ui.available_size().max(vec2(0.0, 30.0));
            let (r, space) = ui.allocate_exact_size(rest, Sense::hover());
            if space.dnd_hover_payload::<Songs>().is_some() {
                cell(ui.painter(), Rect::from_min_size(r.min + vec2(18.0, 0.0), vec2(r.width() - 20.0, 22.0)), "New playlist", font(12.0), paint::accent(), Align::Min);
            }
            if let Some(s) = space.dnd_release_payload::<Songs>() {
                out.push(Cmd::NewPlaylist(s.0.clone()));
            }
        });
    }

    fn entry(&self, ui: &mut Ui, nav: Nav, name: &str, out: &mut Vec<Cmd>) {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
        let p = ui.painter();
        let on = self.nav == nav;
        let connected = if let Nav::Source(id) = nav { self.root(id).is_some() } else { true };
        if on {
            paint::selection(p, r);
        }
        let accepts = if let Nav::Playlist(id) = nav { Some(id) } else { None };
        if accepts.is_some() && resp.dnd_hover_payload::<Songs>().is_some() {
            p.rect_stroke(r.shrink(1.0), 4.0, Stroke::new(2.0, paint::accent()), StrokeKind::Inside);
        }
        if let (Some(id), Some(s)) = (accepts, resp.dnd_release_payload::<Songs>()) {
            out.push(Cmd::AddTo(id, s.0.clone()));
        }
        let ink = match (on, connected) {
            (true, true) => Color32::WHITE,
            (true, false) => grey(165),
            (false, true) => TEXT,
            (false, false) => grey(104),
        };
        let ink = if nav == Nav::NotFound && !on { paint::WARN } else { ink };
        let icon = r.left_center() + vec2(22.0, 0.0);
        let tone = if on || !connected { ink } else { grey(168) };
        match nav {
            Nav::All => paint::note(p, icon, 9.0, tone),
            Nav::Videos => paint::film(p, icon, 13.0, tone),
            Nav::NotFound => {
                let tone = ink;
                p.circle_stroke(icon, 5.5, Stroke::new(1.4, tone));
                p.text(icon, Align2::CENTER_CENTER, "?", bold(9.0), tone);
            }
            Nav::Removed => {
                p.circle_stroke(icon, 5.5, Stroke::new(1.4, tone));
                p.hline(icon.x - 2.8..=icon.x + 2.8, icon.y, Stroke::new(1.4, tone));
            }
            Nav::Source(_) => paint::drive(p, icon, tone, connected),
            Nav::Auto(_) => paint::gear(p, icon, tone),
            Nav::Playlist(_) => paint::lines(p, icon, tone),
        }
        let busy = matches!(nav, Nav::Source(id) if self.scans.contains_key(&id));
        let end = if busy { 26.0 } else { 6.0 };
        cell(p, Rect::from_min_max(r.min + vec2(36.0, 0.0), r.max - vec2(end, 0.0)), name, if on { bold(12.0) } else { font(12.0) }, ink, Align::Min);
        if busy {
            egui::Spinner::new().size(12.0).paint_at(ui, Rect::from_center_size(r.right_center() - vec2(14.0, 0.0), vec2(12.0, 12.0)));
        }
        if resp.clicked() {
            out.push(Cmd::Go(nav));
        }
        if resp.double_clicked() && !matches!(nav, Nav::Source(_)) {
            out.push(Cmd::PlayPause);
        }
        match nav {
            Nav::Source(id) => {
                let Some(s) = self.lib.source(id) else { return };
                let state = if connected { "Connected" } else { "Not connected. It comes back by itself when you plug it in or mount it." };
                let resp = resp.on_hover_text(format!("{}\n{}{state}", s.root.display(), if s.only.is_some() { "Only the files you added, not the whole folder. " } else { "" }));
                resp.context_menu(|ui| {
                    item(ui, out, "Rescan", "", connected && !busy, Cmd::Rescan(Some(id)));
                    item(ui, out, "Rename…", "", true, Cmd::Rename(nav));
                    item(ui, out, "Change Folder…", "", true, Cmd::Pick(Pick::Relocate(id)));
                    ui.separator();
                    item(ui, out, "Remove Source…", "", true, Cmd::AskRemoveSource(id));
                });
            }
            Nav::Playlist(id) => {
                resp.context_menu(|ui| {
                    item(ui, out, "Rename…", "", true, Cmd::Rename(nav));
                    item(ui, out, "Export…", "", true, Cmd::Pick(Pick::Export(id)));
                    ui.separator();
                    item(ui, out, "Delete…", "", true, Cmd::AskDeletePlaylist(id));
                });
            }
            Nav::All | Nav::Videos => drop(resp.context_menu(|ui| crate::list::add_item(ui, out))),
            _ => {}
        }
    }

    fn artwork(&self, ui: &Ui, out: &mut Vec<Cmd>) {
        let r = ui.max_rect();
        let p = ui.painter();
        let title = Rect::from_min_size(r.min, vec2(r.width(), 20.0));
        gradient(p, title, 0.0, grey(64), grey(46));
        p.hline(r.x_range(), r.top(), Stroke::new(1.0, LINE));
        let shown = self.playing.or_else(|| self.selected().first().copied()).and_then(|id| self.lib.tracks.get(&id));
        cell(p, title, if self.playing.is_some() { "Now Playing" } else { "Selected Item" }, font(11.5), grey(195), Align::Center);
        let area = Rect::from_min_max(title.left_bottom(), r.max);
        p.rect_filled(area, 0.0, grey(24));
        if self.player.screen().is_some() && !self.watching {
            return self.small_stage(ui, area, out);
        }
        match shown.and_then(|t| self.cover(&t.album_key(), &[t.id])) {
            Some(t) => crate::covers::fit(p, &t, area),
            None => cell(p, area, if shown.is_some() { "No artwork" } else { "Nothing selected" }, font(12.0), grey(120), Align::Center),
        }
        if self.playing.is_some() && ui.interact(area, Id::unique("art"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            out.push(Cmd::ShowCurrent);
        }
    }

    // ---- Status bar

    fn status(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        gradient(&p, r, 0.0, grey(64), grey(42));
        p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, grey(12)));
        let s = &self.lib.settings;
        let on = |b: bool| if b { paint::accent() } else { grey(205) };
        for (i, (tip, cmd)) in [("New playlist", Cmd::NewPlaylist(Vec::new())), ("Shuffle", Cmd::Shuffle), ("Repeat", Cmd::Repeat), ("Show or hide artwork", Cmd::ToggleArtwork)].into_iter().enumerate() {
            let b = Rect::from_center_size(pos2(r.left() + 24.0 + 34.0 * i as f32, r.center().y), vec2(30.0, 18.0));
            let resp = ui.interact(b, Id::unique(("status", i)), Sense::click()).on_hover_text(tip);
            gradient(&p, b, 4.0, grey(98), grey(if resp.is_pointer_button_down_on() { 40 } else { 66 }));
            p.rect_stroke(b, 4.0, Stroke::new(1.0, grey(20)), StrokeKind::Middle);
            let c = b.center();
            match cmd {
                Cmd::Shuffle => paint::shuffle(&p, c, on(s.shuffle)),
                Cmd::Repeat => paint::repeat(&p, c, s.repeat == Repeat::One, on(s.repeat != Repeat::Off)),
                Cmd::ToggleArtwork => {
                    p.rect_stroke(Rect::from_center_size(c, vec2(11.0, 11.0)), 1.0, Stroke::new(1.4, on(s.artwork)), StrokeKind::Middle);
                    paint::note(&p, c, 5.0, on(s.artwork));
                }
                _ => {
                    p.hline(c.x - 4.5..=c.x + 4.5, c.y, Stroke::new(1.8, grey(205)));
                    p.vline(c.x, c.y - 4.5..=c.y + 4.5, Stroke::new(1.8, grey(205)));
                }
            }
            if resp.clicked() {
                out.push(cmd);
            }
        }
        let gone: Vec<&str> = self.lib.sources.iter().filter(|s| self.root(s.id).is_none()).map(|s| s.name.as_str()).collect();
        let side = match (self.scanning(), gone.as_slice()) {
            (Some(s), _) if self.playing.is_some() => s,
            (_, []) => String::new(),
            (_, [one]) => format!("{one} is not connected"),
            (_, many) => format!("{} sources are not connected", many.len()),
        };
        cell(&p, Rect::from_min_max(pos2(r.center().x + 160.0, r.top()), r.max - vec2(12.0, 0.0)), &side, font(11.5), grey(165), Align::Max);
        etched(&p, r.center(), Align2::CENTER_CENTER, &self.summary, font(12.0), grey(220));
    }

    /// The little window with a progress bar, above everything else.
    pub fn draw_progress(&self) {
        let Some((text, part)) = self.progress() else { return };
        let frame = Frame::popup(&self.ctx.global_style()).inner_margin(14.0);
        egui::Area::new(Id::unique("progress")).order(egui::Order::Tooltip).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -44.0)).interactable(false).show(&self.ctx, |ui| {
            frame.show(ui, |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(260.0, 30.0), Sense::hover());
                let p = ui.painter();
                cell(p, Rect::from_min_size(r.min, vec2(r.width(), 16.0)), &text, font(12.5), Color32::WHITE, Align::Center);
                let bar = Rect::from_min_max(pos2(r.left(), r.bottom() - 7.0), r.max);
                gradient(p, bar, 3.5, grey(10), grey(48));
                // A narrower one would not be round.
                let w = (bar.width() * part.clamp(0.0, 1.0)).max(bar.height());
                p.rect_filled(Rect::from_min_size(bar.min, vec2(w, bar.height())), 3.5, paint::accent());
            });
        });
    }

    // ---- Dialogs

    pub fn draw_dialog(&mut self, out: &mut Vec<Cmd>) {
        let Some(mut d) = self.dialog.take() else { return };
        let mut close = false;
        let modal = egui::Modal::new(Id::unique("dialog")).frame(Frame::popup(&self.ctx.global_style()).inner_margin(16.0)).show(&self.ctx.clone(), |ui| {
            let wide = matches!(d, Dialog::Tags(_));
            ui.set_width(if wide { (self.ctx.content_rect().width() - 80.0).clamp(400.0, 1060.0) } else { 400.0 });
            ui.spacing_mut().item_spacing.y = 8.0;
            let title = |ui: &mut Ui, t: &str| ui.label(egui::RichText::new(t).font(bold(14.0)));
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            match &mut d {
                Dialog::Message(t, m) => {
                    title(ui, t);
                    ui.label(m.as_str());
                    ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| close = ui.button("   OK   ").clicked() || enter);
                }
                Dialog::Confirm(t, m, verb, cmd) => {
                    title(ui, t);
                    ui.label(m.as_str());
                    ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| {
                        if ui.button(*verb).clicked() {
                            out.push(cmd.clone());
                            close = true;
                        }
                        close |= ui.button("Cancel").clicked();
                    });
                }
                Dialog::Rename(nav, name) => {
                    title(ui, "Name");
                    let edit = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    if !edit.has_focus() && !edit.lost_focus() {
                        edit.request_focus();
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| {
                        if ui.button("   OK   ").clicked() || enter {
                            self.rename(*nav, name.trim());
                            close = true;
                        }
                        close |= ui.button("Cancel").clicked();
                    });
                }
                Dialog::Info(id) => {
                    close = self.info(ui, *id, out);
                }
                Dialog::Tags(form) => close = form.show(ui, self, out),
                Dialog::SavePreset(name) => {
                    title(ui, "Save this curve as a preset");
                    let edit = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    if !edit.has_focus() && !edit.lost_focus() {
                        edit.request_focus();
                    }
                    let built_in = PRESETS.iter().any(|p| p.0.eq_ignore_ascii_case(name.trim()));
                    if built_in {
                        ui.label("That is a built-in preset. Choose another name to add yours to the list.");
                    }
                    let file = !name.trim().is_empty() && ui.button("Save to a File…").on_hover_text("To keep it elsewhere or use it on another computer").clicked();
                    if file {
                        self.preset_name = name.trim().into();
                        out.push(Cmd::Pick(Pick::StorePreset));
                        close = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| {
                        let ok = !built_in && !name.trim().is_empty();
                        if (ui.add_enabled(ok, egui::Button::new("   Save   ")).clicked() || enter) && ok {
                            let mut eq = self.lib.settings.eq.clone();
                            eq.keep(eq.now(name.trim()));
                            out.push(Cmd::Eq(eq));
                            close = true;
                        }
                        close |= ui.button("Cancel").clicked();
                    });
                }
                Dialog::Preferences => {
                    title(ui, "Preferences");
                    ui.label("Colour of selections, buttons that are on, and everything else that stands out");
                    let mut now = self.lib.settings.accent;
                    ui.horizontal(|ui| {
                        for (c, name) in ACCENTS {
                            let (r, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 11.0, Color32::from_rgb(c[0], c[1], c[2]));
                            if c == now || resp.hovered() {
                                ui.painter().circle_stroke(r.center(), 14.0, Stroke::new(2.0, if c == now { Color32::WHITE } else { grey(120) }));
                            }
                            if resp.on_hover_text(name).clicked() {
                                now = c;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Any other colour");
                        ui.spacing_mut().interact_size = vec2(60.0, 22.0);
                        ui.color_edit_button_srgb(&mut now);
                    });
                    if now != self.lib.settings.accent {
                        out.push(Cmd::Accent(now));
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| close = ui.button("   OK   ").clicked() || enter);
                }
                Dialog::About => {
                    title(ui, &format!("rd_zentunes {}", env!("CARGO_PKG_VERSION")));
                    ui.label("Your music and videos, from all your drives. No store, no accounts, and it never connects to the Internet.");
                    ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| close = ui.button("   OK   ").clicked() || enter);
                }
            }
        });
        // A command may already have opened the next dialog.
        // Esc or a click beside it must not lose unsaved tags.
        let unsaved = matches!(&d, Dialog::Tags(f) if f.dirty());
        if unsaved && !close && modal.should_close() && let Dialog::Tags(f) = &mut d {
            f.note = "Choose Save or Cancel first".into();
        }
        if !close && (unsaved || !modal.should_close()) {
            self.dialog = Some(d);
        }
    }

    fn info(&self, ui: &mut Ui, id: u32, out: &mut Vec<Cmd>) -> bool {
        let Some(t) = self.lib.tracks.get(&id) else { return true };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
            crate::covers::cover(self, ui.painter(), r, &t.album_key(), &[id], self.available(t));
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(t.name()).font(bold(15.0)));
                ui.label(&t.artist);
                ui.label(&t.album);
                let (r, stars) = ui.allocate_exact_size(vec2(80.0, 18.0), Sense::click());
                crate::list::stars(ui.painter(), r, t.rating, true, paint::accent());
                if let (true, Some(at)) = (stars.clicked(), stars.interact_pointer_pos()) {
                    out.push(Cmd::Rate(vec![id], crate::list::rating_at(r, at.x, t.rating)));
                }
            });
        });
        ui.separator();
        let zero = |n: u32| if n == 0 { String::new() } else { n.to_string() };
        let track = if t.track_total > 0 { format!("{} of {}", t.track_no, t.track_total) } else { zero(t.track_no) };
        let state = if t.missing { " (file not found)" } else if self.available(t) { "" } else { " (not connected)" };
        let video = t.is_video();
        let label = |song: &'static str, other: &'static str| if video { other } else { song };
        egui::Grid::new("info").num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
            for (k, v) in [
                ("Album Artist", t.album_artist.clone()),
                ("Composer", t.composer.clone()),
                ("Genre", t.genre.clone()),
                ("Year", zero(t.year)),
                (label("Track", "Episode"), track),
                (label("Disc", "Season"), zero(t.disc)),
                ("Time", text::clock(t.millis)),
                ("Kind", if video { t.kind() } else { format!("{}, {} kbps, {:.1} kHz", t.kind(), t.bitrate, f64::from(t.sample_rate) / 1000.0) }),
                ("Size", text::size(t.size)),
                ("Plays", t.plays.to_string()),
                ("Last Played", text::date(t.last_played)),
                ("Date Added", text::date(t.added)),
                ("Source", format!("{}{state}", self.lib.source_name(t.source))),
                ("File", t.path.clone()),
            ] {
                if !v.is_empty() {
                    ui.label(egui::RichText::new(k).color(grey(150)));
                    ui.add(egui::Label::new(v).wrap().selectable(true));
                    ui.end_row();
                }
            }
        });
        let mut close = false;
        ui.with_layout(egui::Layout::right_to_left(Align::Min), |ui| {
            close = ui.button("   OK   ").clicked();
            if ui.button("Edit Tags…").clicked() {
                out.push(Cmd::EditTags(vec![id]));
                close = true;
            }
            if ui.add_enabled(self.available(t), egui::Button::new("Show in File Manager")).clicked() {
                out.push(Cmd::Reveal(id));
            }
        });
        close
    }
}

fn header(ui: &mut Ui, label: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    etched(ui.painter(), r.left_center() + vec2(10.0, 3.0), Align2::LEFT_CENTER, label, bold(11.0), HEADER);
    resp
}

/// Text for songs that cannot be played now.
pub fn ink(selected: bool, available: bool) -> Color32 {
    match (selected, available) {
        (true, true) => Color32::WHITE,
        (true, false) => grey(160),
        (false, true) => TEXT,
        (false, false) => OFFLINE,
    }
}
