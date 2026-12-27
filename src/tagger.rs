//! The tag editor: the files in a table, the tags of the chosen ones below,
//! and tools for many at once. Laid out like RD_Mtagger.
use crate::app::{App, Cmd};
use crate::chrome::item;
use crate::paint::{self, bold, cell, font, gradient, grey, accent, LINE, STRIPE, TEXT};
use eframe::egui::{self, pos2, vec2, Align, Button, Color32, Id, Key, Modifiers, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use rd_zentunes::library::{Settings, Tags, Track};
use rd_zentunes::tags::{self, Case, Field, FileInfo, Reading, Templates, Values};
use rd_zentunes::text;
use std::collections::BTreeSet;

const ROW: f32 = 19.0;

struct Row {
    id: u32,
    path: String,
    /// Its tags are only in the library so far.
    unwritten: bool,
    before: Values,
    now: Values,
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    FromName,
    Rename,
    Number,
    Replace,
}

enum Step {
    /// The tags of every row.
    Tags(Vec<Values>),
    /// Files, with the paths to give back to them.
    Names(Vec<(u32, String)>),
}

/// Why files are renamed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    New,
    Undo,
    Redo,
}

pub struct Form {
    rows: Vec<Row>,
    video: bool,
    any_tagged: bool,
    chosen: BTreeSet<usize>,
    anchor: usize,
    /// What each step has to put back.
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The field being typed in: its letters are one step together.
    typing: Option<Field>,
    known: Vec<(Field, Vec<String>)>,
    tool: Option<Tool>,
    /// The templates being typed: for new names, and for tags from names.
    template: [String; 2],
    spaces: bool,
    /// Why files were not renamed.
    problems: Vec<String>,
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
            rows: tracks.iter().map(|t| Row { id: t.id, path: t.path.clone(), unwritten: t.tagged, before: tags::values(t), now: tags::values(t) }).collect(),
            video,
            anchor: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
            known,
            tool: None,
            template: [false, true].map(|extract| templates(&app.lib.settings, extract, video).current().into()),
            // Usual in the names of videos, but "Mr. Blue Sky" is a song.
            spaces: video,
            problems: Vec::new(),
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
        self.undo.push(Step::Tags(self.rows.iter().map(|r| r.now.clone()).collect()));
        self.redo.clear();
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    fn go_back(&mut self, forward: bool, out: &mut Vec<Cmd>) {
        let values = match if forward { self.redo.pop() } else { self.undo.pop() } {
            Some(Step::Tags(v)) => v,
            // `renamed` notes the way back.
            Some(Step::Names(list)) => return out.push(Cmd::RenameFiles(list, if forward { Turn::Redo } else { Turn::Undo })),
            None => return,
        };
        let now = self.rows.iter_mut().zip(values).map(|(r, v)| std::mem::replace(&mut r.now, v)).collect();
        if forward { self.undo.push(Step::Tags(now)) } else { self.redo.push(Step::Tags(now)) }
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
                self.go_back(true, out);
            } else if hit(Modifiers::COMMAND, Key::Z) {
                self.go_back(false, out);
            } else if hit(Modifiers::COMMAND, Key::A) {
                self.chosen = (0..self.rows.len()).collect();
            }
        }
        let mut close = false;
        self.toolbar(ui, out);
        let page = match self.tool {
            Some(Tool::FromName) => Some(true),
            Some(Tool::Rename) => Some(false),
            _ => None,
        };
        if let Some(t) = self.tool.filter(|_| page.is_none()) {
            egui::Frame::NONE.fill(grey(44)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                match t {
                    Tool::Number => self.number(ui),
                    Tool::Replace => self.replace(ui),
                    Tool::FromName | Tool::Rename => {}
                }
            });
        }
        self.table(ui);
        ui.separator();
        if let Some(extract) = page {
            self.templates(ui, app, out, extract);
        } else {
            ui.horizontal_top(|ui| {
                self.picture(ui, app, out);
                ui.add_space(6.0);
                self.editor(ui);
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            if self.any_tagged && ui.button("Use the Files' Tags").on_hover_text("Forget the changes made here, and read the tags from the files and their names again").clicked() {
                out.push(Cmd::Untag(self.rows.iter().map(|r| r.id).collect()));
                close = true;
            }
            ui.label(RichText::new("Save writes the tags into the files.").size(11.0).color(grey(135)));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let dirty = self.dirty();
                let mut save = Button::new(RichText::new("   Save   ").color(Color32::WHITE));
                if dirty {
                    save = save.fill(paint::filled());
                }
                let key = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
                if (ui.add_enabled(dirty || self.any_tagged, save).on_hover_text("Ctrl+S").clicked() || key) && (dirty || self.any_tagged) {
                    let changed = self.rows.iter().map(|r| (r, tags::changes(&r.before, &r.now))).filter(|(r, t)| r.unwritten || *t != Tags::default()).map(|(r, t)| (r.id, t)).collect();
                    out.push(Cmd::Tag(changed));
                    close = true;
                }
                if ui.add_enabled(dirty, Button::new("Revert")).on_hover_text("Go back to the saved tags").clicked() {
                    self.step();
                    self.typing = None;
                    self.rows.iter_mut().for_each(|r| r.now.clone_from(&r.before));
                }
                close |= ui.button(if dirty { "Cancel" } else { "Close" }).clicked();
                ui.label(RichText::new(&self.note).size(11.5).color(accent()));
            });
        });
        close
    }

    fn toolbar(&mut self, ui: &mut Ui, out: &mut Vec<Cmd>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Tag Editor").font(bold(14.0)));
            ui.separator();
            if ui.add_enabled(!self.undo.is_empty(), Button::new("Undo")).on_hover_text("Ctrl+Z").clicked() {
                self.go_back(false, out);
            }
            if ui.add_enabled(!self.redo.is_empty(), Button::new("Redo")).on_hover_text("Ctrl+Y").clicked() {
                self.go_back(true, out);
            }
            ui.separator();
            if ui.button("Select All").clicked() {
                self.chosen = (0..self.rows.len()).collect();
                self.typing = None;
            }
            let number = if self.video { "Number Episodes" } else { "Number Tracks" };
            for (t, label, tip) in [
                (Tool::FromName, "Tags from Name", "Fill the tags from the file names, with a template"),
                (Tool::Rename, "Rename Files", "Name the files after their tags, with a template"),
                (Tool::Number, number, "Number the chosen files in the order of the table"),
                (Tool::Replace, "Replace", "Find and replace in the tags, or remove text from them"),
            ] {
                if ui.selectable_label(self.tool == Some(t), label).on_hover_text(tip).clicked() {
                    self.problems.clear();
                    self.tool = if self.tool == Some(t) { None } else { Some(t) };
                }
            }
            ui.menu_button("Case", |ui| {
                for c in Case::ALL.into_iter().filter(|c| *c != Case::Keep) {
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

    /// The templates that make tags from names, or names from tags.
    fn templates(&mut self, ui: &mut Ui, app: &App, out: &mut Vec<Cmd>, extract: bool) {
        let video = self.video;
        let mut set = templates(&app.lib.settings, extract, video).clone();
        let was = set.clone();
        let mut edit = std::mem::take(&mut self.template[extract as usize]);
        ui.label(RichText::new(if extract { "Tags from Name" } else { "Rename Files" }).font(bold(13.0)));
        ScrollArea::vertical().id_salt("templates").max_height(96.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_width(ui.available_width());
            for (i, t) in set.list.iter().enumerate() {
                ui.horizontal(|ui| {
                    let name = format!("{} {t}", if i == set.default { "★" } else { "    " });
                    if ui.selectable_label(*t == edit, name).clicked() {
                        edit.clone_from(t);
                    }
                    ui.label(RichText::new(in_words(t, extract, video)).size(11.5).color(grey(140)));
                });
            }
        });
        let at = set.list.iter().position(|t| *t == edit);
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut edit).desired_width(300.0).font(egui::TextStyle::Monospace));
            if ui.add_enabled(at.is_none() && !edit.trim().is_empty(), Button::new("Add")).on_hover_text("Keep this template in the list").clicked() {
                set.list.push(edit.clone());
            }
            if ui.add_enabled(at.is_some_and(|i| i != set.default), Button::new("Set Default")).on_hover_text("The one chosen when this opens").clicked() {
                set.default = at.unwrap_or(0);
            }
            if ui.add_enabled(at.is_some() && set.list.len() > 1, Button::new("Delete")).on_hover_text("Take this template out of the list").clicked()
                && let Some(i) = at
            {
                set.list.remove(i);
                if set.default >= i && set.default > 0 {
                    set.default -= 1;
                }
            }
            egui::ComboBox::from_id_salt("case").width(150.0).selected_text(set.case.label()).show_ui(ui, |ui| {
                for c in Case::ALL {
                    ui.selectable_value(&mut set.case, c, c.label());
                }
            });
            if extract {
                ui.checkbox(&mut self.spaces, "Dots and _ are spaces");
            }
        });
        // What each letter stands for. A click adds it.
        egui::Grid::new("key").num_columns(12).spacing(vec2(6.0, 3.0)).show(ui, |ui| {
            for (i, (token, name)) in tokens(extract, video).into_iter().enumerate() {
                if ui.add(Button::new(RichText::new(&token).monospace()).min_size(vec2(30.0, 0.0))).on_hover_text(format!("Add {name} to the template")).clicked() {
                    edit.push_str(&token);
                }
                ui.label(RichText::new(name).size(11.5).color(grey(180)));
                if i % 6 == 5 {
                    ui.end_row();
                }
            }
        });
        if extract {
            ui.label(RichText::new("[text]:%3 adds text before, %3:[text] after.   %6:-[Track] removes text.   \\ is the folder above, \\\\ skips a folder.").size(11.0).color(grey(140)));
        }
        let how = Reading { case: set.case, spaces: self.spaces };
        let names = if extract { Vec::new() } else { self.new_names(app, &edit, set.case) };
        let mut good = 0;
        ScrollArea::vertical().id_salt("preview").max_height(96.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_width(ui.available_width());
            for (n, i) in self.chosen.iter().enumerate().take(200) {
                let path = &self.rows[*i].path;
                let line = if extract {
                    match tags::extract(&edit, path, how) {
                        Err(e) => Err(e),
                        Ok(None) => Err(format!("{}: does not match", name(path))),
                        Ok(Some(v)) => Ok(v.iter().map(|(f, s)| format!("{}: {s}", f.label(video))).collect::<Vec<_>>().join("   |   ")),
                    }
                } else {
                    names[n].1.clone().map_err(|e| format!("{}: {e}", name(path)))
                };
                good += usize::from(line.is_ok());
                let text = match line {
                    Ok(t) => RichText::new(t).color(accent()),
                    Err(e) => RichText::new(e).color(paint::WARN),
                };
                ui.add(egui::Label::new(text.size(12.0)).truncate());
            }
            if self.chosen.is_empty() {
                ui.label(RichText::new("Choose files above to see what they get").size(12.0).color(grey(140)));
            }
        });
        for p in &self.problems {
            ui.add(egui::Label::new(RichText::new(p).size(12.0).color(paint::WARN)).truncate());
        }
        ui.horizontal(|ui| {
            let mut apply = false;
            if extract {
                apply = ui.add_enabled(good > 0, Button::new("Fill Tags")).on_hover_text("Puts them in the table above. Save keeps them.").clicked();
                if apply {
                    self.change(|_, r| fill(&r.now, tags::extract(&edit, &r.path, how).ok().flatten().unwrap_or_default()));
                    self.tool = None;
                }
                if video && ui.button("Automatic").on_hover_text("Finds series, season and episode without a template, as when a video is first added").clicked() {
                    self.change(|_, r| fill(&r.now, tags::automatic(&r.path)));
                    self.tool = None;
                }
            } else if ui.add_enabled(good > 0, Button::new("Rename Files")).clicked() {
                apply = true;
                let (mut list, mut problems) = (Vec::new(), Vec::new());
                for (i, new) in names {
                    let r = &self.rows[i];
                    match new {
                        Ok(n) => list.push((r.id, beside(&r.path, &n))),
                        Err(e) => problems.push(format!("{}: {e}", name(&r.path))),
                    }
                }
                self.problems = problems;
                out.push(Cmd::RenameFiles(list, Turn::New));
            }
            if apply && !set.list.contains(&edit) {
                set.list.push(edit.clone());
            }
            if ui.button("Back").clicked() {
                self.tool = None;
            }
            if !extract {
                ui.label(RichText::new("This renames the files on the drive, at once. Undo gives them their old names back.").size(11.0).color(grey(150)));
            }
        });
        self.template[extract as usize] = edit;
        if set != was {
            out.push(Cmd::Templates { extract, video, set });
        }
    }

    /// The new names of the chosen files, by their rows.
    fn new_names(&self, app: &App, template: &str, case: Case) -> Vec<(usize, Result<String, String>)> {
        let one = |(n, i): (usize, &usize)| {
            let r = &self.rows[*i];
            let file = name(&r.path);
            let stem = tags::stem(file);
            let (bitrate, seconds) = app.lib.tracks.get(&r.id).map_or((0, 0), |t| (t.bitrate, t.millis / 1000));
            let info = FileInfo { bitrate, seconds, index: n + 1, count: self.chosen.len(), stem: stem.into() };
            (*i, tags::new_name(template, case, &r.now, &info, file[stem.len()..].trim_start_matches('.'), self.video))
        };
        self.chosen.iter().enumerate().map(one).collect()
    }

    /// What became of `Cmd::RenameFiles`: the files with their old and new
    /// paths, and what went wrong with others.
    pub fn renamed(&mut self, done: &[(u32, String, String)], errors: Vec<String>, turn: Turn) {
        for (id, _, new) in done {
            if let Some(r) = self.rows.iter_mut().find(|r| r.id == *id) {
                r.path.clone_from(new);
            }
        }
        if turn != Turn::New {
            self.problems.clear();
        }
        self.problems.extend(errors);
        let back = Step::Names(done.iter().map(|d| (d.0, d.1.clone())).collect());
        if !done.is_empty() {
            match turn {
                Turn::New => {
                    self.redo.clear();
                    self.undo.push(back);
                }
                Turn::Undo => self.redo.push(back),
                Turn::Redo => self.undo.push(back),
            }
        }
        self.typing = None;
        self.note = match (done.len(), self.problems.len()) {
            (0, 0) => "The files already have these names".into(),
            (n, 0) => format!("{n} renamed"),
            (n, m) => format!("{n} renamed, {m} not"),
        };
        // The reasons are on the page for renaming.
        self.tool = if self.problems.is_empty() { None } else { Some(Tool::Rename) };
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
        let room = (ui.ctx().content_rect().height() - match self.tool {
            None => 500.0,
            Some(Tool::Number | Tool::Replace) => 580.0,
            Some(_) => 640.0,
        }).max(76.0);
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
                Some(t) if t.album.is_empty() => t.name().to_string(),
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
            // Without a name tag, the list shows the file name.
            [""] if f == Field::Title && self.chosen.len() == 1 => (String::new(), self.chosen.iter().map(|i| tags::stem(name(&self.rows[*i].path))).collect()),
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
                let tip = if f == Field::Title { "The list then shows the file name" } else { "Without this tag" };
                if ui.button("Blank").on_hover_text(tip).clicked() {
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

/// Another name in the same folder.
fn beside(path: &str, name: &str) -> String {
    path.rsplit_once('/').map_or(name.into(), |p| format!("{}/{name}", p.0))
}

fn templates(s: &Settings, extract: bool, video: bool) -> &Templates {
    match (extract, video) {
        (false, false) => &s.song_names,
        (false, true) => &s.video_names,
        (true, false) => &s.song_tags,
        (true, true) => &s.video_tags,
    }
}

/// Everything a template can have, with its meaning. Numbers first.
fn tokens(extract: bool, video: bool) -> Vec<(String, &'static str)> {
    let known = Field::ALL.into_iter().filter(|f| !(video && matches!(f, Field::AlbumArtist | Field::Composer)));
    let mut v: Vec<(String, &str)> = known.map(|f| (format!("%{}", f.var()), f.label(video))).collect();
    let more: &[(&str, &str)] = if extract { &[("%%", "Leave out"), ("\\", "Folder above")] } else { &[("%8", "Bitrate"), ("%9", "Duration"), ("%0", "File Number"), ("%F", "File Name")] };
    v.extend(more.iter().map(|(t, n)| (t.to_string(), *n)));
    v.sort_by_key(|(t, _)| match t.chars().nth(1) {
        Some('0') => 10,
        Some(c) if c.is_ascii_digit() => c as u32 - '0' as u32,
        Some(c) if c.is_ascii_alphabetic() => c as u32,
        _ => 1000,
    });
    v
}

/// A template in words: "%6 - %3" is "Track - Name".
fn in_words(template: &str, extract: bool, video: bool) -> String {
    let names = tokens(extract, video);
    let (mut out, mut rest) = (String::new(), template);
    while let Some(c) = rest.chars().next() {
        match names.iter().find(|(t, _)| rest.get(..t.len()).is_some_and(|r| r.eq_ignore_ascii_case(t))) {
            Some((t, name)) => {
                out.push_str(if t == "\\" { " / " } else { name });
                rest = &rest[t.len()..];
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

fn digits(s: &mut String) {
    s.retain(|c| c.is_ascii_digit());
    s.truncate(4);
}

fn fill(now: &Values, found: Vec<(Field, String)>) -> Values {
    let mut v = now.clone();
    for (f, s) in found.into_iter().filter(|x| !x.1.is_empty()) {
        v[f as usize] = s;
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
