//! The Edit Tags window, for one song or video, or many at once.
use crate::app::{App, Cmd};
use crate::paint::{bold, grey, BLUE};
use eframe::egui::{self, vec2, Color32, Ui};
use rd_zentunes::library::{Tags, Track};
use rd_zentunes::text::fold;

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Title,
    Artist,
    AlbumArtist,
    Album,
    Disc,
    Track,
    Genre,
    Composer,
    Year,
}

const FIELDS: [Field; 9] = [Field::Title, Field::Artist, Field::AlbumArtist, Field::Album, Field::Disc, Field::Track, Field::Genre, Field::Composer, Field::Year];

impl Field {
    fn label(self, video: bool) -> &'static str {
        match self {
            Field::Title => "Name",
            Field::Artist => "Artist",
            Field::AlbumArtist => "Album Artist",
            Field::Album => if video { "Series" } else { "Album" },
            Field::Disc => if video { "Season" } else { "Disc" },
            Field::Track => if video { "Episode" } else { "Track" },
            Field::Genre => "Genre",
            Field::Composer => "Composer",
            Field::Year => "Year",
        }
    }
    fn of(self, t: &Track) -> String {
        let n = |n: u32| if n == 0 { String::new() } else { n.to_string() };
        match self {
            Field::Title => t.title.clone(),
            Field::Artist => t.artist.clone(),
            Field::AlbumArtist => t.album_artist.clone(),
            Field::Album => t.album.clone(),
            Field::Disc => n(t.disc),
            Field::Track => n(t.track_no),
            Field::Genre => t.genre.clone(),
            Field::Composer => t.composer.clone(),
            Field::Year => n(t.year),
        }
    }
    fn is_number(self) -> bool {
        matches!(self, Field::Disc | Field::Track | Field::Year)
    }
}

struct Entry {
    field: Field,
    text: String,
    /// What it was, if all chosen items agree.
    was: Option<String>,
}

pub struct Form {
    ids: Vec<u32>,
    video: bool,
    any_tagged: bool,
    heading: String,
    entries: Vec<Entry>,
    /// Names in the library, offered while typing.
    known: [Vec<String>; 3],
    number: bool,
    from: String,
}

impl Form {
    pub fn new(app: &App, ids: Vec<u32>) -> Option<Form> {
        let tracks: Vec<&Track> = ids.iter().filter_map(|id| app.lib.tracks.get(id)).collect();
        let first = *tracks.first()?;
        let video = tracks.iter().all(|t| t.is_video());
        let entries = FIELDS.into_iter().filter(|f| !(video && matches!(f, Field::AlbumArtist | Field::Composer))).map(|field| {
            let value = field.of(first);
            let was = tracks.iter().all(|t| field.of(t) == value).then_some(value);
            Entry { field, text: was.clone().unwrap_or_default(), was }
        }).collect();
        let known = [Field::Album, Field::Artist, Field::Genre].map(|f| {
            let mut names: Vec<String> = app.lib.tracks.values().filter(|t| t.is_video() == video).map(|t| f.of(t)).filter(|v| !v.is_empty()).collect();
            names.sort_unstable();
            names.dedup();
            names
        });
        let heading = if let [t] = tracks[..] { t.file_name().to_string() } else { format!("{} {}", tracks.len(), if video { "videos" } else { "items" }) };
        Some(Form { any_tagged: tracks.iter().any(|t| t.tagged), ids, video, heading, entries, known, number: false, from: "1".into() })
    }

    /// Only what was changed.
    fn tags(&self) -> Tags {
        let mut tags = Tags::default();
        for e in self.entries.iter().filter(|e| e.was.as_ref().map_or(!e.text.is_empty(), |w| *w != e.text)) {
            let text = Some(e.text.trim().to_string());
            let number = Some(e.text.trim().parse().unwrap_or(0));
            match e.field {
                Field::Title => tags.title = text.filter(|t| !t.is_empty()),
                Field::Artist => tags.artist = text,
                Field::AlbumArtist => tags.album_artist = text,
                Field::Album => tags.album = text,
                Field::Disc => tags.disc = number,
                Field::Track => tags.track = number,
                Field::Genre => tags.genre = text,
                Field::Composer => tags.composer = text,
                Field::Year => tags.year = number,
            }
        }
        if self.number {
            tags.number_from = Some(self.from.trim().parse().unwrap_or(1));
        }
        tags
    }

    /// Draws the form. True when it is done.
    pub fn show(&mut self, ui: &mut Ui, out: &mut Vec<Cmd>) -> bool {
        ui.label(egui::RichText::new("Edit Tags").font(bold(14.0)));
        ui.label(egui::RichText::new(&self.heading).color(grey(160)));
        let many = self.ids.len() > 1;
        let start = ui.data(|d| d.get_temp::<bool>(egui::Id::unique("tags open"))).is_none();
        egui::Grid::new("tags").num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
            for e in &mut self.entries {
                let numbered = many && e.field == Field::Track && self.number;
                ui.label(egui::RichText::new(e.field.label(self.video)).color(grey(170)));
                ui.vertical(|ui| {
                    let width = if e.field.is_number() { 70.0 } else { 290.0 };
                    let hint = if e.was.is_none() { "Mixed" } else { "" };
                    let edit = ui.add_enabled(!numbered, egui::TextEdit::singleline(&mut e.text).desired_width(width).hint_text(hint));
                    let main = if many { Field::Album } else { Field::Title };
                    if start && e.field == main {
                        edit.request_focus();
                    }
                    if e.field.is_number() {
                        e.text.retain(|c| c.is_ascii_digit());
                        e.text.truncate(4);
                    }
                    let known = match e.field {
                        Field::Album => &self.known[0],
                        Field::Artist | Field::AlbumArtist => &self.known[1],
                        Field::Genre => &self.known[2],
                        _ => return,
                    };
                    // Offered while typing: pressing Down takes the first.
                    let typed = fold(&e.text);
                    if edit.has_focus() && e.was.as_deref() != Some(e.text.as_str()) && !typed.is_empty() {
                        let mut hits = known.iter().filter(|k| **k != e.text && fold(k).contains(&typed)).take(3).peekable();
                        if hits.peek().is_some() {
                            let take = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
                            let names: Vec<String> = hits.cloned().collect();
                            ui.label(egui::RichText::new(format!("↓  {}", names.join("   "))).size(11.0).color(BLUE));
                            if take {
                                e.text.clone_from(&names[0]);
                            }
                        }
                    }
                });
                ui.end_row();
            }
        });
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("tags open"), true));
        if many {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.number, if self.video { "Number the episodes in the order shown, from" } else { "Number the tracks in the order shown, from" });
                ui.add_enabled(self.number, egui::TextEdit::singleline(&mut self.from).desired_width(40.0));
                self.from.retain(|c| c.is_ascii_digit());
                self.from.truncate(4);
            });
        }
        ui.label(egui::RichText::new("Saved in your library. The files themselves are not changed.").size(11.0).color(grey(135)));
        let mut close = false;
        ui.horizontal(|ui| {
            if self.any_tagged && ui.button("Use the File's Tags").on_hover_text("Forget the changes made here, and read the tags from the file and its name again").clicked() {
                out.push(Cmd::Untag(self.ids.clone()));
                close = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let save = ui.add(egui::Button::new(egui::RichText::new("   Save   ").color(Color32::WHITE)).fill(Color32::from_rgb(50, 104, 176)));
                if save.clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let tags = self.tags();
                    if tags != Tags::default() {
                        out.push(Cmd::Tag(self.ids.clone(), tags));
                    }
                    close = true;
                }
                close |= ui.button("Cancel").clicked();
            });
        });
        close
    }
}
