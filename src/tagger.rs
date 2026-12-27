//! The tag editor: the files in a table, the tags of the chosen ones below,
//! and tools for many at once. Laid out like RD_Mtagger.
use crate::app::{App, Cmd};
use crate::chrome::item;
use crate::paint::{self, bold, cell, font, gradient, grey, BLUE, LINE, STRIPE, TEXT};
use eframe::egui::{self, pos2, vec2, Align, Button, Color32, Id, Key, Modifiers, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use rd_zentunes::library::{Tags, Track};
use rd_zentunes::tags::{self, Case, Field, Values};
use rd_zentunes::text;
use std::collections::BTreeSet;

const ROW: f32 = 19.0;

struct Row {
    id: u32,
    path: String,
    before: Values,
    now: Values,
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    FromName,
    Number,
    Replace,
}

pub struct Form {
    rows: Vec<Row>,
    video: bool,
    any_tagged: bool,
    chosen: BTreeSet<usize>,
    anchor: usize,
    /// What the table was before each step.
    undo: Vec<Vec<Values>>,
    redo: Vec<Vec<Values>>,
    /// The field being typed in: its letters are one step together.
    typing: Option<Field>,
    known: Vec<(Field, Vec<String>)>,
    tool: Option<Tool>,
    template: String,
    spaces: bool,
    from: String,
    find: String,
    with: String,
    place: Option<Field>,
    same_case: bool,
    whole_word: bool,
    pub note: String,
}

impl Form {
    pub fn new(app: &App, ids: &[u32]) -> Option<Form> {
        let tracks: Vec<&Track> = ids.iter().filter_map(|id| app.lib.tracks.get(id)).collect();
        if tracks.is_empty() {
            return None;
        }
        let video = tracks.iter().all(|t| t.is_video());
        let known = [Field::Artist, Field::Album, Field::AlbumArtist, Field::Genre, Field::Composer].into_iter().map(|f| {
            let same = app.lib.tracks.values().filter(|t| t.is_video() == video && !t.removed);
            let mut names: Vec<String> = same.map(|t| match f {
                Field::Artist => &t.artist,
                Field::Album => &t.album,
                Field::AlbumArtist => &t.album_artist,
                Field::Genre => &t.genre,
                _ => &t.composer,
            }).filter(|v| !v.is_empty()).cloned().collect();
            names.sort_by_cached_key(|n| text::sort_key(n));
            names.dedup();
            (f, names)
        }).collect();
        Some(Form {
            any_tagged: tracks.iter().any(|t| t.tagged),
            chosen: (0..tracks.len()).collect(),
            rows: tracks.iter().map(|t| Row { id: t.id, path: t.path.clone(), before: tags::values(t), now: tags::values(t) }).collect(),
            video,
            anchor: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
            known,
            tool: None,
            template: if video { "%2 %Dx%6 - %3" } else { "%6 - %3" }.into(),
            spaces: true,
            from: "1".into(),
            find: String::new(),
            with: String::new(),
            place: Some(Field::Title),
            same_case: false,
            whole_word: false,
            note: String::new(),
        })
    }

    pub fn dirty(&self) -> bool {
        self.rows.iter().any(|r| r.before != r.now)
    }

    fn step(&mut self) {
        self.undo.push(self.rows.iter().map(|r| r.now.clone()).collect());
        self.redo.clear();
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    fn go_back(&mut self, forward: bool) {
        let Some(values) = (if forward { self.redo.pop() } else { self.undo.pop() }) else { return };
        let now = self.rows.iter_mut().zip(values).map(|(r, v)| std::mem::replace(&mut r.now, v)).collect();
        if forward { self.undo.push(now) } else { self.redo.push(now) }
        self.typing = None;
    }

    /// Changes the chosen files, as one step. Says how many changed.
    fn change(&mut self, mut f: impl FnMut(usize, &Row) -> Values) {
        let new: Vec<(usize, Values)> = self.chosen.iter().enumerate().map(|(n, i)| (*i, f(n, &self.rows[*i]))).filter(|(i, v)| *v != self.rows[*i].now).collect();
        self.note = format!("{} of {} changed", new.len(), self.chosen.len());
        if !new.is_empty() {
            self.step();
            self.typing = None;
            for (i, v) in new {
                self.rows[i].now = v;
            }
        }
    }

    fn set(&mut self, f: Field, value: &str) {
        self.change(|_, r| {
            let mut v = r.now.clone();
            v[f as usize] = value.into();
            v
        });
    }

    fn fields(&self) -> impl Iterator<Item = Field> + use<> {
        let video = self.video;
        Field::ALL.into_iter().filter(move |f| !(video && matches!(f, Field::AlbumArtist | Field::Composer)))
    }

    /// Draws the editor. True when it is done.
    pub fn show(&mut self, ui: &mut Ui, app: &App, out: &mut Vec<Cmd>) -> bool {
        if !ui.ctx().text_edit_focused() {
            let hit = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
            if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || hit(Modifiers::COMMAND, Key::Y) {
                self.go_back(true);
            } else if hit(Modifiers::COMMAND, Key::Z) {
                self.go_back(false);
            } else if hit(Modifiers::COMMAND, Key::A) {
                self.chosen = (0..self.rows.len()).collect();
            }
        }
        let mut close = false;
        self.toolbar(ui);
        if let Some(t) = self.tool {
            egui::Frame::NONE.fill(grey(44)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                match t {
                    Tool::FromName => self.from_name(ui),
                    Tool::Number => self.number(ui),
                    Tool::Replace => self.replace(ui),
                }
            });
        }
        self.table(ui);
        ui.separator();
        ui.horizontal_top(|ui| {
            self.picture(ui, app, out);
            ui.add_space(6.0);
            self.editor(ui);
        });
        ui.separator();
        ui.horizontal(|ui| {
            if self.any_tagged && ui.button("Use the Files' Tags").on_hover_text("Forget the changes made here, and read the tags from the files and their names again").clicked() {
                out.push(Cmd::Untag(self.rows.iter().map(|r| r.id).collect()));
                close = true;
            }
            ui.label(RichText::new("Saved in your library. The files are not changed.").size(11.0).color(grey(135)));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let dirty = self.dirty();
                let mut save = Button::new(RichText::new("   Save   ").color(Color32::WHITE));
                if dirty {
                    save = save.fill(Color32::from_rgb(50, 104, 176));
                }
                let key = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
                if (ui.add_enabled(dirty, save).on_hover_text("Ctrl+S").clicked() || key) && dirty {
                    let changed = self.rows.iter().map(|r| (r.id, tags::changes(&r.before, &r.now))).filter(|(_, t)| *t != Tags::default()).collect();
                    out.push(Cmd::Tag(changed));
                    close = true;
                }
                if ui.add_enabled(dirty, Button::new("Revert")).on_hover_text("Go back to the saved tags").clicked() {
                    self.step();
                    self.typing = None;
                    self.rows.iter_mut().for_each(|r| r.now.clone_from(&r.before));
                }
                close |= ui.button(if dirty { "Cancel" } else { "Close" }).clicked();
                ui.label(RichText::new(&self.note).size(11.5).color(BLUE));
            });
        });
        close
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Tag Editor").font(bold(14.0)));
            ui.separator();
            if ui.add_enabled(!self.undo.is_empty(), Button::new("Undo")).on_hover_text("Ctrl+Z").clicked() {
                self.go_back(false);
            }
            if ui.add_enabled(!self.redo.is_empty(), Button::new("Redo")).on_hover_text("Ctrl+Y").clicked() {
                self.go_back(true);
            }
            ui.separator();
            if ui.button("Select All").clicked() {
                self.chosen = (0..self.rows.len()).collect();
                self.typing = None;
            }
            let number = if self.video { "Number Episodes" } else { "Number Tracks" };
            for (t, label, tip) in [
                (Tool::FromName, "Tags from Name", "Fill the tags from the file names"),
                (Tool::Number, number, "Number the chosen files in the order of the table"),
                (Tool::Replace, "Replace", "Find and replace in the tags, or remove text from them"),
            ] {
                if ui.selectable_label(self.tool == Some(t), label).on_hover_text(tip).clicked() {
                    self.tool = if self.tool == Some(t) { None } else { Some(t) };
                }
            }
            ui.menu_button("Case", |ui| {
                for c in Case::ALL {
                    if ui.button(c.label()).clicked() {
                        self.change(|_, r| {
                            let mut v = r.now.clone();
                            Field::ALL.into_iter().filter(|f| !f.is_number()).for_each(|f| v[f as usize] = c.apply(&v[f as usize]));
                            v
                        });
                        ui.close();
                    }
                }
            });
            ui.menu_button("Swap", |ui| {
                for (a, b) in [(Field::Artist, Field::Album), (Field::Artist, Field::Title), (Field::Album, Field::Title)] {
                    if ui.button(format!("{} ↔ {}", a.label(self.video), b.label(self.video))).clicked() {
                        self.change(|_, r| {
                            let mut v = r.now.clone();
                            v.swap(a as usize, b as usize);
                            v
                        });
                        ui.close();
                    }
                }
            });
        });
    }

    // ---- Tools

    fn from_name(&mut self, ui: &mut Ui) {
        let video = self.video;
        ui.horizontal(|ui| {
            ui.label("Template");
            ui.add(egui::TextEdit::singleline(&mut self.template).desired_width(260.0).font(egui::TextStyle::Monospace));
            ui.menu_button("Examples", |ui| {
                let list: &[&str] = if video { &["%2 %Dx%6 - %3", "%2 S%DE%6 %3", "%2 - %6 - %3", "%6 - %3", "%2\\Season %D\\%6 - %3", "%3 (%4)"] } else { &["%6 - %3", "%1 - %3", "%6 - %1 - %3", "%1 - %2\\%6 - %3", "%1\\%2\\%6 - %3"] };
                for t in list {
                    if ui.button(RichText::new(*t).monospace()).clicked() {
                        self.template = t.to_string();
                        ui.close();
                    }
                }
            });
            ui.checkbox(&mut self.spaces, "Dots and _ become spaces");
            let ok = tags::extract(&self.template, "").is_ok() && !self.chosen.is_empty();
            if ui.add_enabled(ok, Button::new("Apply")).clicked() {
                let (template, spaces) = (self.template.clone(), self.spaces);
                self.change(|_, r| fill(&r.now, extract(&template, &r.path, spaces).ok().flatten().unwrap_or_default(), spaces));
            }
            if video && ui.button("Automatic").on_hover_text("Finds series, season and episode by itself, as when a video is first added").clicked() {
                self.change(|_, r| fill(&r.now, tags::automatic(&r.path), false));
            }
        });
        ui.horizontal(|ui| {
            for f in self.fields() {
                if ui.small_button(format!("%{} {}", f.var(), f.label(video))).clicked() {
                    self.template += &format!("%{}", f.var());
                }
            }
            if ui.small_button("%% skip").on_hover_text("Text to leave out").clicked() {
                self.template += "%%";
            }
            ui.label(RichText::new("\\ goes up to the folder").size(11.0).color(grey(140)));
        });
        // What the first chosen file would get.
        let Some(r) = self.chosen.first().map(|i| &self.rows[*i]) else { return };
        let line = match extract(&self.template, &r.path, self.spaces) {
            Err(e) => RichText::new(e).color(Color32::from_rgb(240, 150, 70)),
            Ok(None) => RichText::new(format!("Does not match “{}”", name(&r.path))).color(Color32::from_rgb(240, 150, 70)),
            Ok(Some(found)) => {
                let v = fill(&Default::default(), found, self.spaces);
                let list: Vec<String> = Field::ALL.into_iter().filter(|f| !v[*f as usize].is_empty()).map(|f| format!("{}: {}", f.label(video), v[f as usize])).collect();
                RichText::new(list.join("    ")).color(BLUE)
            }
        };
        ui.add(egui::Label::new(line.size(12.0)).truncate());
    }

    fn number(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(if self.video { "Episodes, from" } else { "Tracks, from" });
            ui.add(egui::TextEdit::singleline(&mut self.from).desired_width(44.0));
            digits(&mut self.from);
            if ui.add_enabled(!self.chosen.is_empty(), Button::new("Apply")).clicked() {
                let from: usize = self.from.parse().unwrap_or(1);
                self.change(|n, r| {
                    let mut v = r.now.clone();
                    v[Field::Track as usize] = (from + n).to_string();
                    v
                });
            }
            ui.label(RichText::new("In the order of the table.").size(11.0).color(grey(140)));
        });
    }

    fn replace(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label("Find");
            ui.add(egui::TextEdit::singleline(&mut self.find).desired_width(200.0));
            ui.label("and put");
            ui.add(egui::TextEdit::singleline(&mut self.with).desired_width(130.0).hint_text("nothing"));
            ui.label("in");
            let label = |p: Option<Field>| p.map_or("all fields", |f| f.label(self.video));
            let mut place = self.place;
            egui::ComboBox::from_id_salt("place").width(90.0).selected_text(label(place)).show_ui(ui, |ui| {
                for p in std::iter::once(None).chain(self.fields().filter(|f| !f.is_number()).map(Some)) {
                    ui.selectable_value(&mut place, p, label(p));
                }
            });
            self.place = place;
            ui.checkbox(&mut self.same_case, "Aa").on_hover_text("Only the same capital and small letters");
            ui.checkbox(&mut self.whole_word, "Word").on_hover_text("Only whole words");
            if ui.add_enabled(!self.find.is_empty() && !self.chosen.is_empty(), Button::new("Apply")).clicked() {
                let (find, with, same, whole) = (self.find.clone(), self.with.clone(), self.same_case, self.whole_word);
                self.change(|_, r| {
                    let mut v = r.now.clone();
                    for f in Field::ALL.into_iter().filter(|f| !f.is_number() && place.is_none_or(|p| p == *f)) {
                        if let Some(new) = tags::replace(&v[f as usize], &find, &with, same, whole) {
                            v[f as usize] = tags::tidy(&new);
                        }
                    }
                    v
                });
            }
        });
    }

    // ---- The files

    fn table(&mut self, ui: &mut Ui) {
        let full = ui.available_width();
        let video = self.video;
        let mut columns: Vec<(Option<Field>, f32)> = vec![(None, 0.0), (Some(Field::Disc), 54.0), (Some(Field::Track), 58.0), (Some(Field::Title), 200.0), (Some(Field::Artist), 110.0), (Some(Field::Album), 130.0), (Some(Field::Year), 44.0), (Some(Field::Genre), 84.0)];
        columns[0].1 = (full - columns.iter().map(|c| c.1).sum::<f32>()).max(120.0);
        let (head, _) = ui.allocate_exact_size(vec2(full, ROW), Sense::hover());
        gradient(ui.painter(), head, 0.0, grey(68), grey(48));
        let mut x = head.left();
        for (f, w) in &columns {
            let r = Rect::from_min_size(pos2(x, head.top()), vec2(*w, ROW));
            cell(ui.painter(), r.shrink2(vec2(5.0, 0.0)), f.map_or("File Name", |f| f.label(video)), bold(11.5), TEXT, Align::Min);
            ui.painter().vline(r.left(), r.y_range(), Stroke::new(1.0, LINE));
            x += w;
        }
        // Short for a few files, and never so tall that the fields do not fit.
        let room = (ui.ctx().content_rect().height() - 500.0 - if self.tool.is_some() { 80.0 } else { 0.0 }).max(76.0);
        let height = (self.rows.len() as f32 * ROW).clamp(ROW * 3.0, room);
        let mut click = None;
        ui.add_space(-ui.spacing().item_spacing.y);
        ui.push_id("files", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().auto_shrink(false).max_height(height).min_scrolled_height(height).show_rows(ui, ROW, self.rows.len(), |ui, range| {
                for i in range {
                    let row = &self.rows[i];
                    let (r, resp) = ui.allocate_exact_size(vec2(full, ROW), Sense::click());
                    let on = self.chosen.contains(&i);
                    if on {
                        paint::selection(ui.painter(), r);
                    } else if i % 2 == 1 {
                        ui.painter().rect_filled(r, 0.0, STRIPE);
                    }
                    let mut x = r.left();
                    for (f, w) in &columns {
                        let c = Rect::from_min_size(pos2(x, r.top()), vec2(*w, ROW)).shrink2(vec2(5.0, 0.0));
                        x += w;
                        let (value, new) = match f {
                            None => (name(&row.path), false),
                            Some(f) => (row.now[*f as usize].as_str(), row.now[*f as usize] != row.before[*f as usize]),
                        };
                        let ink = match (on, new) {
                            (true, false) => Color32::WHITE,
                            (true, true) => Color32::from_rgb(255, 226, 140),
                            (false, true) => Color32::from_rgb(235, 190, 90),
                            (false, false) => TEXT,
                        };
                        cell(ui.painter(), c, value, if new { bold(12.0) } else { font(12.0) }, ink, Align::Min);
                    }
                    if resp.clicked() {
                        click = Some(i);
                    }
                    resp.on_hover_text(&row.path);
                }
            });
        });
        if let Some(i) = click {
            let m = ui.input(|i| i.modifiers);
            ui.ctx().memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
            self.typing = None;
            if m.shift {
                self.chosen = (self.anchor.min(i)..=self.anchor.max(i)).collect();
            } else {
                if !m.command {
                    self.chosen.clear();
                }
                if !self.chosen.remove(&i) {
                    self.chosen.insert(i);
                }
                self.anchor = i;
            }
        }
    }

    // ---- The tags of the chosen files

    /// The picture of the album or season, which can be changed here.
    fn picture(&self, ui: &mut Ui, app: &App, out: &mut Vec<Cmd>) {
        ui.vertical(|ui| {
            ui.set_width(156.0);
            let (r, resp) = ui.allocate_exact_size(vec2(150.0, 150.0), Sense::click());
            let ids: Vec<u32> = self.chosen.iter().map(|i| self.rows[*i].id).collect();
            let keys = app.art_keys(&ids);
            ui.painter().rect_filled(r, 3.0, grey(18));
            let first = ids.first().and_then(|id| app.lib.tracks.get(id));
            match first.and_then(|t| app.cover(&t.album_key(), &[t.id])) {
                Some(t) => crate::covers::fit(ui.painter(), &t, r),
                None => cell(ui.painter(), r, "No picture", font(12.0), grey(120), Align::Center),
            }
            ui.painter().rect_stroke(r, 3.0, Stroke::new(1.0, LINE), StrokeKind::Outside);
            let what = match first {
                Some(t) if t.is_video() && !t.album.is_empty() => if t.disc > 0 { format!("{}, Season {}", t.album, t.disc) } else { t.album.clone() },
                Some(t) if t.album.is_empty() => t.title.clone(),
                Some(t) => t.album.clone(),
                None => String::new(),
            };
            let what = if keys.len() > 1 { format!("{} pictures", keys.len()) } else { what };
            ui.add(egui::Label::new(RichText::new(what).size(11.0).color(grey(160))).truncate());
            let on = !keys.is_empty();
            let what = if first.is_some_and(|t| t.is_video() && !t.album.is_empty()) { "season" } else { "album" };
            let choose = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let choose = ui.add_enabled(on, Button::new("Choose…")).on_hover_text(format!("Choose a picture for this {what}. It is saved at once."));
                if ui.add_enabled(on, Button::new("Automatic")).on_hover_text(format!("Finds the picture in the folder of this {what}. For videos without one, it is a frame of the first episode.")).clicked() {
                    out.push(Cmd::ResetArt(keys.clone()));
                }
                choose.clicked()
            }).inner;
            if app.can_take_frame() && ui.add_enabled(on, Button::new("Use the Frame Playing")).clicked() {
                out.push(Cmd::FrameArt(keys.clone()));
            }
            if choose || (on && resp.on_hover_text("Click to choose a picture").clicked()) {
                out.push(Cmd::ChooseArt(keys));
            }
        });
    }

    fn editor(&mut self, ui: &mut Ui) {
        ui.vertical(|ui| {
            let n = self.chosen.len();
            ui.label(RichText::new(match n {
                0 => "Choose files above to edit their tags".to_string(),
                1 => "Editing 1 file".to_string(),
                n => format!("Editing {n} files. Only what you change here is changed in them."),
            }).size(11.5).color(grey(150)));
            let width = ((ui.available_width() - 2.0 * 145.0) / 2.0).clamp(120.0, 330.0);
            ui.add_enabled_ui(n > 0, |ui| {
                egui::Grid::new("tag fields").num_columns(4).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                    let order = [Field::Title, Field::Album, Field::Disc, Field::Track, Field::Artist, Field::AlbumArtist, Field::Genre, Field::Composer, Field::Year];
                    let shown: Vec<Field> = order.into_iter().filter(|f| self.fields().any(|x| x == *f)).collect();
                    for (i, f) in shown.into_iter().enumerate() {
                        ui.label(RichText::new(f.label(self.video)).color(grey(180)));
                        self.field(ui, f, width);
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            });
        });
    }

    fn field(&mut self, ui: &mut Ui, f: Field, width: f32) {
        let mut values: Vec<&str> = self.chosen.iter().map(|i| self.rows[*i].now[f as usize].as_str()).collect();
        values.sort_unstable();
        values.dedup();
        let (mut text, hint) = match values[..] {
            [one] => (one.to_string(), String::new()),
            [] => Default::default(),
            _ => (String::new(), format!("keep existing: {} values", values.len())),
        };
        let mut offered: Vec<String> = values.iter().filter(|v| !v.is_empty()).map(|v| v.to_string()).collect();
        let changed = self.chosen.iter().any(|i| self.rows[*i].now[f as usize] != self.rows[*i].before[f as usize]);
        ui.horizontal(|ui| {
            let mut edit = egui::TextEdit::singleline(&mut text).id(Id::unique(("tag", f.var()))).hint_text(hint).desired_width(width);
            if changed {
                edit = edit.text_color(Color32::from_rgb(235, 190, 90));
            }
            let resp = ui.add(edit);
            if resp.lost_focus() {
                self.typing = None;
            }
            if resp.changed() {
                if f.is_number() {
                    digits(&mut text);
                }
                if self.typing != Some(f) {
                    self.step();
                    self.typing = Some(f);
                }
                for i in &self.chosen {
                    self.rows[*i].now[f as usize].clone_from(&text);
                }
                self.note.clear();
            }
            ui.menu_button("▾", |ui| {
                if ui.button("Keep existing").on_hover_text("Go back to the saved tag of each file").clicked() {
                    self.change(|_, r| {
                        let mut v = r.now.clone();
                        v[f as usize].clone_from(&r.before[f as usize]);
                        v
                    });
                    ui.close();
                }
                if f != Field::Title && ui.button("Blank").clicked() {
                    self.set(f, "");
                    ui.close();
                }
                ui.separator();
                // First those of the chosen files, then the rest of the library.
                if let Some((_, all)) = self.known.iter().find(|k| k.0 == f) {
                    offered.extend(all.iter().filter(|v| !offered.contains(v)).cloned().collect::<Vec<_>>());
                }
                ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for v in offered.into_iter().take(500) {
                        if ui.button(&v).clicked() {
                            self.set(f, &v);
                            ui.close();
                        }
                    }
                });
            });
        });
    }
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or("")
}

/// With `spaces`, "%2 S%DE%6 %3" fits "Robots.S01E02.The.Move.mkv".
fn extract(template: &str, path: &str, spaces: bool) -> Result<Option<Vec<(Field, String)>>, String> {
    if !spaces {
        return tags::extract(template, path);
    }
    let (stem, end) = path.rsplit_once('.').unwrap_or((path, ""));
    let plain = |s: &str| s.replace(['.', '_'], " ");
    tags::extract(&plain(template), &format!("{}.{end}", plain(stem)))
}

fn digits(s: &mut String) {
    s.retain(|c| c.is_ascii_digit());
    s.truncate(4);
}

#[cfg(test)]
#[test]
fn dots_fit_spaces() {
    let found = extract("%2 S%DE%6 %3", "A/Mr.Robot.S01E02.The_Move.mkv", true).unwrap().unwrap();
    let found: Vec<&str> = found.iter().map(|f| f.1.as_str()).collect();
    assert_eq!(found, ["Mr Robot", "1", "2", "The Move"]);
    assert_eq!(extract("%2 S%DE%6 %3", "A/Mr.Robot.S01E02.The_Move.mkv", false), Ok(None));
}

fn fill(now: &Values, found: Vec<(Field, String)>, spaces: bool) -> Values {
    let mut v = now.clone();
    for (f, s) in found {
        let s = if spaces && !f.is_number() { tags::tidy(&s.replace(['.', '_'], " ")) } else { s };
        if !s.is_empty() {
            v[f as usize] = s;
        }
    }
    v
}

impl App {
    /// The albums or seasons that these belong to.
    pub fn art_keys(&self, ids: &[u32]) -> Vec<String> {
        let mut keys: Vec<String> = ids.iter().filter_map(|id| self.lib.tracks.get(id)).map(Track::album_key).collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    pub fn art_menu(&self, ui: &mut Ui, ids: &[u32], out: &mut Vec<Cmd>) {
        let keys = self.art_keys(ids);
        let Some(t) = ids.first().and_then(|id| self.lib.tracks.get(id)) else { return };
        let what = match (t.is_video(), t.album.is_empty()) {
            (true, false) => if t.disc > 0 { "Season" } else { "Series" },
            (false, false) => "Album",
            _ => "",
        };
        let label = format!("Choose {what} Picture…").replace("  ", " ");
        item(ui, out, &label, "", true, Cmd::ChooseArt(keys.clone()));
        if self.can_take_frame() {
            item(ui, out, "Use the Frame Playing Now", "", true, Cmd::FrameArt(keys.clone()));
        }
        item(ui, out, "Automatic Picture", "", what == "Season" || keys.iter().any(|k| self.has_own_art(k)), Cmd::ResetArt(keys));
    }

    pub fn can_take_frame(&self) -> bool {
        self.player.screen().is_some() && self.playing.is_some()
    }
}
