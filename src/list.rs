//! The song list, the album list and the column browser.
use crate::app::{App, Cmd, Nav, Songs};
use crate::chrome::{ink, item};
use crate::paint::{self, bold, cell, font, gradient, grey, accent, LINE, STRIPE, TEXT};
use eframe::egui::{self, pos2, vec2, Align, Color32, CursorIcon, Frame, Id, Panel, Rect, ScrollArea, Sense, Stroke, Ui};
use rd_zentunes::library::{Album, Col, Track, View};
use rd_zentunes::text;

const ROW: f32 = 19.0;
const HEAD: f32 = 19.0;
/// The first column: position, or a speaker for the current song.
const NUMBER: f32 = 44.0;
const TICK: f32 = 18.0;
const ART: f32 = 150.0;

pub fn stars(p: &egui::Painter, r: Rect, rating: u8, dots: bool, color: Color32) {
    for i in 0..5 {
        let c = pos2(r.left() + 8.0 + 14.0 * f32::from(i), r.center().y);
        if i < rating {
            paint::star(p, c, 6.0, color);
        } else if dots {
            p.circle_filled(c, 1.3, color.gamma_multiply(0.6));
        }
    }
}

/// The rating for a click at `x`. Clicking the only star again removes it.
pub fn rating_at(r: Rect, x: f32, now: u8) -> u8 {
    let n = (((x - r.left() - 1.0) / 14.0).floor() as i32 + 1).clamp(0, 5) as u8;
    if n == now { n - n.min(1) } else { n }
}

pub fn add_item(ui: &mut Ui, out: &mut Vec<Cmd>) {
    item(ui, out, "Add Files to Library…", "", true, Cmd::Pick(crate::app::Pick::Files));
    item(ui, out, "Add Folder to Library…", "", true, Cmd::Pick(crate::app::Pick::Source));
}

fn value(app: &App, t: &Track, c: Col) -> String {
    let zero = |n: u32| if n == 0 { String::new() } else { n.to_string() };
    match c {
        Col::Name => t.name().to_string(),
        Col::Time => if t.millis > 0 { text::clock(t.millis) } else { String::new() },
        Col::Artist => t.artist.clone(),
        // Among music, the season would not have a column of its own.
        Col::Album if t.is_video() && !app.videos && t.disc > 0 => format!("{}, Season {}", t.album, t.disc),
        Col::Album => t.album.clone(),
        Col::Genre => t.genre.clone(),
        Col::Rating => String::new(),
        Col::Plays => zero(t.plays),
        Col::Year => zero(t.year),
        Col::Track => if t.track_total > 0 { format!("{} of {}", t.track_no, t.track_total) } else { zero(t.track_no) },
        Col::Disc => zero(t.disc),
        Col::Source => app.lib.source_name(t.source).into(),
        Col::AlbumArtist => t.album_artist.clone(),
        Col::Composer => t.composer.clone(),
        Col::BitRate => if t.bitrate > 0 { format!("{} kbps", t.bitrate) } else { String::new() },
        Col::Size => text::size(t.size),
        Col::Kind => t.kind(),
        Col::Added => text::date(t.added),
        Col::LastPlayed => text::date(t.last_played),
    }
}

impl App {
    pub fn content(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        // Empty space. What is drawn over it comes first.
        ui.interact(ui.max_rect(), Id::unique("empty space"), Sense::click()).context_menu(|ui| add_item(ui, out));
        if self.rows.is_empty() {
            return self.empty(ui, out);
        }
        if self.nav == Nav::NotFound {
            Panel::top("lost").frame(Frame::NONE.fill(Color32::from_rgb(66, 48, 26)).inner_margin(vec2(10.0, 7.0))).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("The files of these are gone, or have another name.").color(paint::WARN));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Remove All…").on_hover_text("Takes them out of the library").clicked() {
                            out.push(Cmd::AskRemove(self.rows.to_vec()));
                        }
                        if ui.button("Look Again").on_hover_text("Scans all sources for them (F5)").clicked() {
                            out.push(Cmd::Rescan(None));
                        }
                        let one = self.selected();
                        if ui.add_enabled(one.len() == 1, egui::Button::new("Locate…")).on_hover_text("Shows where the file of the selected one is now").clicked() {
                            out.push(Cmd::Pick(crate::app::Pick::Locate(one[0])));
                        }
                    });
                });
            });
        }
        match self.view() {
            View::List => {
                if self.lib.settings.browser {
                    Panel::top("browser").frame(Frame::NONE).resizable(true).default_size(150.0).size_range(70.0..=500.0).show(ui, |ui| self.browser(ui, out));
                }
                self.table(ui, None, out);
            }
            View::AlbumList => {
                let albums = self.albums.clone();
                self.table(ui, Some(&albums), out);
            }
            View::Grid if self.open_album.is_some() => {
                Panel::top("back").frame(Frame::NONE.fill(grey(46)).inner_margin(6.0)).show(ui, |ui| {
                    if ui.button("◀  All Albums").clicked() {
                        out.push(Cmd::OpenAlbum(None));
                    }
                });
                let albums = self.albums.clone();
                self.table(ui, Some(&albums), out);
            }
            View::Grid => self.grid(ui, out),
            View::CoverFlow => {
                let h = ui.available_height();
                Panel::top("flow").frame(Frame::NONE.fill(Color32::BLACK)).resizable(true).default_size(h * 0.5).size_range(180.0..=(h - 90.0).max(181.0)).show(ui, |ui| self.cover_flow(ui, out));
                self.table(ui, None, out);
            }
        }
    }

    fn empty(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let filtered = !self.search.is_empty() || self.filter.iter().any(Option::is_some);
        let (title, hint) = if filtered {
            ("Nothing matches", "Try another search.")
        } else if self.lib.sources.is_empty() {
            ("Add your music and videos", "Choose a folder or a whole drive. You can add as many as you like, and a drive that is not plugged in stays in the list, greyed out.")
        } else if self.scanning().is_some() {
            ("Looking for music and videos…", "They appear here as they are found.")
        } else {
            match self.nav {
                Nav::Playlist(_) => ("This playlist is empty", "Drag songs or videos onto its name to add them."),
                Nav::Auto(_) => ("Nothing here yet", "This list fills itself as you add and play music."),
                Nav::Source(id) if self.root(id).is_none() => ("Not connected", "Plug in or mount this drive, and its songs will be added."),
                Nav::Videos => ("No videos yet", "Videos in your sources appear here: MP4, MKV, WebM, AVI, MOV, MPEG, WMV and more."),
                Nav::Source(_) => ("No music or videos in this folder", "Files you put in it appear here by themselves. To take it off the list, right-click its name."),
                _ => ("No songs here", "MP3, AAC, ALAC, FLAC, Ogg Vorbis, WAV and AIFF files are shown."),
            }
        };
        let r = Rect::from_center_size(ui.max_rect().center(), vec2(420.0, 160.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(title).font(bold(20.0)).color(grey(200)));
                ui.add_space(6.0);
                ui.label(egui::RichText::new(hint).size(13.0).color(grey(150)));
                if self.lib.sources.is_empty() {
                    ui.add_space(12.0);
                    if ui.button(egui::RichText::new("  Add Source…  ").size(14.0)).clicked() {
                        out.push(Cmd::Pick(crate::app::Pick::Source));
                    }
                }
            });
        });
    }

    // ---- Column browser

    fn browser(&self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        let area = ui.max_rect();
        ui.allocate_rect(area, Sense::hover());
        let w = area.width() / 3.0;
        let heads = if self.videos { [("Genre", "Genres"), ("Series", "Series"), ("Season", "Seasons")] } else { [("Genre", "Genres"), ("Artist", "Artists"), ("Album", "Albums")] };
        for (i, (one, many)) in heads.into_iter().enumerate() {
            let r = Rect::from_min_size(area.min + vec2(w * i as f32, 0.0), vec2(w, area.height()));
            let head = Rect::from_min_size(r.min, vec2(w, HEAD));
            let p = ui.painter();
            gradient(p, head, 0.0, grey(68), grey(48));
            p.hline(head.x_range(), head.bottom(), Stroke::new(1.0, LINE));
            cell(p, head, many, font(11.5), TEXT, Align::Center);
            let names = &self.columns[i];
            let body = Rect::from_min_max(head.left_bottom() + vec2(0.0, 1.0), r.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(body).id_salt(("browser", i)), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().auto_shrink(false).show_rows(ui, 18.0, names.len() + 1, |ui, range| {
                    for n in range {
                        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::click());
                        let name = n.checked_sub(1).map(|n| names[n].clone());
                        let on = self.filter[i].as_deref().map(text::fold) == name.as_deref().map(text::fold);
                        if on {
                            paint::selection(ui.painter(), row);
                        }
                        let all = format!("All ({} {})", names.len(), if names.len() == 1 { one } else { many });
                        cell(ui.painter(), row.shrink2(vec2(8.0, 0.0)), name.as_deref().unwrap_or(&all), if on { bold(12.0) } else { font(12.0) }, if on { Color32::WHITE } else { TEXT }, Align::Min);
                        if resp.double_clicked() {
                            out.push(Cmd::PlayAll(self.rows.to_vec()));
                        } else if resp.clicked() {
                            out.push(Cmd::Browse(i, name));
                        }
                    }
                });
            });
            if i > 0 {
                ui.painter().vline(r.left(), r.y_range(), Stroke::new(1.0, LINE));
            }
        }
    }

    // ---- Songs

    /// The songs as a table; with `albums`, grouped and with covers beside them.
    fn table(&self, ui: &mut Ui, albums: Option<&[Album]>, out: &mut Vec<Cmd>) {
        let area = ui.available_rect_before_wrap();
        let head = Rect::from_min_size(area.min, vec2(area.width(), HEAD));
        let left = if albums.is_some() { ART } else { 0.0 };
        let width = left + NUMBER + self.shown_columns().iter().map(|c| c.1).sum::<f32>();
        // Where each album starts, and the total height.
        let mut tops = Vec::new();
        let mut height = 0.0;
        for a in albums.unwrap_or_default() {
            tops.push(height);
            height += (a.tracks.len() as f32 * ROW + 12.0).max(ART + 34.0);
        }
        if albums.is_none() {
            height = self.rows.len() as f32 * ROW;
        }
        let body = Rect::from_min_max(head.left_bottom(), area.max);
        let mut shift = 0.0;
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            let id = (albums.is_some(), self.view() == View::CoverFlow);
            let mut scroll = ScrollArea::both().id_salt(id).auto_shrink(false);
            if let Some(row) = self.scroll_to.take() {
                let y = match albums {
                    None => row as f32 * ROW,
                    Some(list) => {
                        let mut first = 0;
                        let at = list.iter().zip(&tops).find_map(|(a, top)| {
                            let here = row < first + a.tracks.len();
                            let y = top + (row.saturating_sub(first)) as f32 * ROW;
                            first += a.tracks.len();
                            here.then_some(y)
                        });
                        at.unwrap_or(0.0)
                    }
                };
                // Only move if the row is out of sight.
                let id = ui.make_persistent_id(id);
                let old = ui.data(|d| d.get_temp::<f32>(id.with("y"))).unwrap_or(0.0);
                let page = body.height() - 14.0;
                if row == 0 {
                    scroll = scroll.vertical_scroll_offset(0.0);
                } else if y < old || y + ROW > old + page {
                    scroll = scroll.vertical_scroll_offset((y - page / 2.0).max(0.0));
                }
            }
            let shown = scroll.show_viewport(ui, |ui, view| {
                ui.set_width(width.max(view.width()));
                ui.set_height(height.max(view.height()));
                let origin = ui.max_rect().min;
                let wide = width.max(view.width());
                match albums {
                    None => {
                        let first = (view.top() / ROW).floor().max(0.0) as usize;
                        let last = (view.bottom() / ROW).ceil() as usize;
                        for i in first..last {
                            let r = Rect::from_min_size(origin + vec2(0.0, i as f32 * ROW), vec2(wide, ROW));
                            match self.rows.get(i) {
                                Some(id) => self.row(ui, i, *id, r, i, out),
                                None if i % 2 == 1 => drop(ui.painter().rect_filled(r, 0.0, STRIPE)),
                                None => {}
                            }
                        }
                    }
                    Some(list) => {
                        let mut index = 0;
                        for (n, a) in list.iter().enumerate() {
                            let end = tops.get(n + 1).copied().unwrap_or(height);
                            if end >= view.top() && tops[n] <= view.bottom() {
                                self.album_block(ui, a, index, Rect::from_min_max(origin + vec2(0.0, tops[n]), origin + vec2(wide, end)), view, origin.y, out);
                            }
                            index += a.tracks.len();
                        }
                    }
                }
            });
            shift = shown.state.clamped_offset().x;
            let id = ui.make_persistent_id(id);
            ui.data_mut(|d| d.insert_temp(id.with("y"), shown.state.clamped_offset().y));
        });
        self.table_head(ui, head, left - shift, out);
    }

    fn album_block(&self, ui: &mut Ui, a: &Album, first: usize, r: Rect, view: Rect, top: f32, out: &mut Vec<Cmd>) {
        let art = Rect::from_min_size(r.min + vec2(10.0, 8.0), vec2(ART - 24.0, ART - 24.0));
        let ready = a.tracks.iter().any(|t| self.available(&self.lib.tracks[t]));
        crate::covers::cover(self, ui.painter(), art, &a.key, &a.tracks, ready);
        let line = |n: f32| Rect::from_min_size(art.left_bottom() + vec2(0.0, 3.0 + 14.0 * n), vec2(art.width(), 14.0));
        cell(ui.painter(), line(0.0), &a.title, bold(11.5), ink(false, ready), Align::Min);
        cell(ui.painter(), line(1.0), &a.artist, font(11.5), if ready { grey(165) } else { paint::OFFLINE }, Align::Min);
        cell(ui.painter(), line(if a.artist.is_empty() { 1.0 } else { 2.0 }), &a.note, font(11.5), if ready { grey(140) } else { paint::OFFLINE }, Align::Min);
        let mut resp = ui.interact(art.with_max_y(art.bottom() + 45.0).intersect(r), Id::unique(("block", first)), Sense::click());
        let mut play = false;
        if ready && ui.rect_contains_pointer(art) {
            let b = crate::covers::play_button(ui, art.center(), Id::unique(("play block", first)));
            play = b.clicked();
            resp = resp.union(b);
        }
        if play || resp.double_clicked() {
            out.push(Cmd::PlayAll(a.tracks.clone()));
        } else if resp.clicked() {
            out.push(Cmd::Select(a.tracks.clone()));
        }
        if resp.secondary_clicked() {
            out.push(Cmd::Select(a.tracks.clone()));
        }
        resp.context_menu(|ui| self.menu(ui, &a.tracks, Cmd::PlayAll(a.tracks.clone()), out));
        for (i, id) in a.tracks.iter().enumerate() {
            let row = Rect::from_min_size(r.min + vec2(ART, i as f32 * ROW), vec2(r.width() - ART, ROW));
            if row.bottom() - top >= view.top() && row.top() - top <= view.bottom() {
                self.row(ui, first + i, *id, row, i, out);
            }
        }
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, grey(58)));
    }

    fn row(&self, ui: &mut Ui, index: usize, id: u32, r: Rect, stripe: usize, out: &mut Vec<Cmd>) {
        let t = &self.lib.tracks[&id];
        let (on, ready) = (self.selection.contains(&id), self.available(t));
        let mut resp = ui.interact(r, Id::unique(("song", index)), Sense::click_and_drag());
        // A play button takes the place of the number under the mouse.
        let pointed = ui.rect_contains_pointer(r);
        let current = self.playing == Some(id);
        let button = (ready && pointed).then(|| {
            let tip = if current && self.player.is_playing() { "Pause" } else { "Play" };
            ui.interact(Rect::from_min_size(r.min, vec2(NUMBER, ROW)), Id::unique(("play song", index)), Sense::click()).on_hover_text(tip)
        });
        let p = ui.painter();
        if on {
            paint::selection(p, r);
        } else if stripe % 2 == 1 {
            p.rect_filled(r, 0.0, STRIPE);
        }
        let color = ink(on, ready);
        let number = Rect::from_min_size(r.min, vec2(NUMBER - 10.0, ROW));
        if let Some(b) = &button {
            let c = number.right_center() - vec2(6.0, 0.0);
            let tone = if on || b.hovered() { Color32::WHITE } else { accent() };
            if current && self.player.is_playing() {
                paint::pause(p, c, 6.0, tone);
            } else {
                paint::triangle(p, c, 5.5, tone);
            }
        } else if current {
            paint::speaker(p, number.right_center() - vec2(6.0, 0.0), if self.player.is_playing() { 2 } else { 0 }, if on { Color32::WHITE } else { accent() });
        } else if t.missing {
            cell(p, number, "!", bold(12.0), color, Align::Max);
        } else {
            cell(p, number, &(stripe + 1).to_string(), font(11.0), if on { color } else { grey(125) }, Align::Max);
        }
        let mut x = r.left() + NUMBER;
        let (mut tick, mut rate) = (Rect::NOTHING, Rect::NOTHING);
        for (col, w) in self.shown_columns() {
            let mut c = Rect::from_min_size(pos2(x, r.top()), vec2(*w, ROW)).shrink2(vec2(5.0, 0.0));
            x += w;
            match col {
                Col::Rating => {
                    rate = c;
                    stars(&p.with_clip_rect(c.intersect(p.clip_rect())), c, t.rating, on || pointed, color);
                    continue;
                }
                Col::Name => {
                    tick = Rect::from_center_size(c.left_center() + vec2(6.0, 0.0), vec2(11.0, 11.0));
                    p.rect_filled(tick, 2.0, grey(48));
                    p.rect_stroke(tick, 2.0, Stroke::new(1.0, grey(if ready { 135 } else { 72 })), egui::StrokeKind::Inside);
                    if !t.unchecked {
                        let s = Stroke::new(1.6, grey(if ready { 228 } else { 100 }));
                        p.line(vec![tick.min + vec2(2.5, 5.5), tick.min + vec2(4.8, 8.0), tick.min + vec2(8.7, 2.8)], s);
                    }
                    c.min.x += TICK;
                }
                _ => {}
            }
            cell(p, c, &value(self, t, *col), if current { bold(12.0) } else { font(12.0) }, color, if col.right_aligned() { Align::Max } else { Align::Min });
        }
        if let Some(b) = button {
            if b.clicked() {
                // The second click of a double click does not pause it again.
                if !b.double_clicked() {
                    out.push(if current { Cmd::PlayPause } else { Cmd::PlayAt(index) });
                }
                return;
            }
            // The button covers the row: the menu has to open from it too.
            resp = resp.union(b);
        }
        self.row_events(ui, &resp, index, t, tick, rate, on, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn row_events(&self, ui: &Ui, resp: &egui::Response, index: usize, t: &Track, tick: Rect, rate: Rect, on: bool, out: &mut Vec<Cmd>) {
        let id = t.id;
        let group = || if on { self.selected() } else { vec![id] };
        let at = resp.interact_pointer_pos().unwrap_or(pos2(-1.0, -1.0));
        if resp.clicked() && tick.expand(3.0).contains(at) {
            out.push(Cmd::Check(group(), t.unchecked));
        } else if resp.clicked() && rate.contains(at) && (on || t.rating > 0) {
            out.push(Cmd::Rate(vec![id], rating_at(rate, at.x, t.rating)));
        } else if resp.double_clicked() {
            out.push(Cmd::PlayAt(index));
        } else if resp.clicked() {
            out.push(Cmd::Click(index, ui.input(|i| i.modifiers)));
        }
        if resp.secondary_clicked() && !on {
            out.push(Cmd::Click(index, egui::Modifiers::NONE));
        }
        if resp.drag_started() {
            if !on {
                out.push(Cmd::Click(index, egui::Modifiers::NONE));
            }
            egui::DragAndDrop::set_payload(ui.ctx(), Songs(group()));
        }
        if resp.dragged() && let Some(at) = ui.ctx().pointer_latest_pos() {
            let n = group().len();
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("drag")));
            let tag = Rect::from_min_size(at + vec2(12.0, 8.0), vec2(if n == 1 { 180.0 } else { 70.0 }, 18.0));
            p.rect_filled(tag, 9.0, accent());
            let label = if n == 1 { t.name().to_string() } else { format!("{n} items") };
            cell(&p, tag.shrink2(vec2(8.0, 0.0)), &label, font(11.5), Color32::WHITE, Align::Min);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if self.manual_order() {
            if resp.dnd_hover_payload::<Songs>().is_some() {
                ui.painter().hline(resp.rect.x_range(), resp.rect.top(), Stroke::new(2.0, accent()));
            }
            if let Some(s) = resp.dnd_release_payload::<Songs>() {
                out.push(Cmd::MoveTo(s.0.clone(), index));
            }
        }
        resp.context_menu(|ui| self.menu(ui, &group(), Cmd::PlayAt(index), out));
    }

    /// The right-click menu for songs and videos, in a list or as a tile.
    pub fn menu(&self, ui: &mut Ui, ids: &[u32], play: Cmd, out: &mut Vec<Cmd>) {
        let Some(&first) = ids.first() else { return };
        let ready = ids.iter().any(|id| self.available(&self.lib.tracks[id]));
        let ids = ids.to_vec();
        if self.lib.tracks[&first].missing {
            item(ui, out, "Locate…", "", true, Cmd::Pick(crate::app::Pick::Locate(first)));
            ui.separator();
        }
        item(ui, out, "Play", "", ready, play);
        item(ui, out, "Play Next", "", ready, Cmd::PlayNext(ids.clone()));
        ui.separator();
        item(ui, out, "Get Info", "", true, Cmd::Info(first));
        item(ui, out, "Edit Tags…", "", true, Cmd::EditTags(ids.clone()));
        ui.menu_button("Picture", |ui| self.art_menu(ui, &ids, out));
        ui.menu_button("Rating", |ui| {
            for n in 0..=5u8 {
                let label = if n == 0 { "None".to_string() } else { "★".repeat(n.into()) };
                item(ui, out, &label, "", true, Cmd::Rate(ids.clone(), n));
            }
        });
        ui.menu_button("Add to Playlist", |ui| {
            item(ui, out, "New Playlist", "", true, Cmd::NewPlaylist(ids.clone()));
            if !self.lib.playlists.is_empty() {
                ui.separator();
            }
            for l in &self.lib.playlists {
                item(ui, out, &l.name, "", true, Cmd::AddTo(l.id, ids.clone()));
            }
        });
        ui.separator();
        item(ui, out, "Show in File Manager", "", ready, Cmd::Reveal(first));
        ui.separator();
        if matches!(self.nav, Nav::Playlist(_)) {
            item(ui, out, "Remove from Playlist", "", true, Cmd::RemoveFromPlaylist);
        }
        item(ui, out, "Remove from Library…", "", true, Cmd::AskRemove(ids));
        ui.separator();
        add_item(ui, out);
    }

    fn table_head(&self, ui: &Ui, r: Rect, start: f32, out: &mut Vec<Cmd>) {
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        gradient(&p, r, 0.0, grey(68), grey(48));
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, LINE));
        let sorted = if self.albums.is_empty() { self.sort_shown() } else { None };
        let mut x = r.left() + start;
        let number = Rect::from_min_size(pos2(x, r.top()), vec2(NUMBER, HEAD)).intersect(r);
        let playlist_order = ui.interact(number, Id::unique("order"), Sense::click());
        if playlist_order.clicked() && self.list_sort.is_some() {
            out.push(Cmd::Sort(None));
        }
        x += NUMBER;
        for (col, w) in self.shown_columns() {
            let h = Rect::from_min_size(pos2(x, r.top()), vec2(*w, HEAD));
            x += w;
            p.vline(h.left(), h.y_range(), Stroke::new(1.0, grey(28)));
            let seen = h.intersect(r);
            if !seen.is_positive() {
                continue;
            }
            let on = sorted.filter(|s| s.0 == *col);
            if on.is_some() {
                paint::heading(&p, h);
            }
            cell(&p, h.shrink2(vec2(6.0, 0.0)), self.col_label(*col), if on.is_some() { bold(11.5) } else { font(11.5) }, TEXT, Align::Min);
            if let Some((_, up)) = on {
                let c = h.right_center() - vec2(10.0, 0.0);
                let d = if up { 2.5 } else { -2.5 };
                let mut v = vec![c + vec2(0.0, -d), c + vec2(3.5, d), c + vec2(-3.5, d)];
                if !up {
                    v.reverse();
                }
                paint::poly(&p, v, grey(225));
            }
            let resp = ui.interact(seen, Id::unique(("head", *col)), Sense::click());
            if resp.clicked() {
                out.push(Cmd::Sort(Some(*col)));
            }
            resp.context_menu(|ui| self.column_menu(ui, out));
            let edge = Rect::from_center_size(h.right_center(), vec2(7.0, HEAD)).intersect(r);
            if edge.is_positive() {
                let grip = ui.interact(edge, Id::unique(("grip", *col)), Sense::drag()).on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
                if let (true, Some(at)) = (grip.dragged(), grip.interact_pointer_pos()) {
                    out.push(Cmd::Width(*col, at.x - h.left()));
                }
            }
        }
    }
}
