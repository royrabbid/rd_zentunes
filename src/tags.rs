//! What the tag editor does to tags: templates, letter case, find and replace.
//! It works as in rd_Media_Tagger. `filetags` writes the result into the files.
use crate::library::{Tags, Track};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    Composer,
    Year,
    Disc,
    Track,
}

use Field::*;

/// Says in a video that its tags come from this app, so they count more than
/// the name of the file.
pub const MARK: &str = "RD_ZENTUNES";

/// The text of each field, in the order of `Field::ALL`.
pub type Values = [String; 9];

impl Field {
    pub const ALL: [Field; 9] = [Title, Artist, Album, AlbumArtist, Genre, Composer, Year, Disc, Track];

    pub fn label(self, video: bool) -> &'static str {
        match self {
            Title => "Name",
            Artist => "Artist",
            Album => if video { "Series" } else { "Album" },
            AlbumArtist => "Album Artist",
            Genre => "Genre",
            Composer => "Composer",
            Year => "Year",
            Disc => if video { "Season" } else { "Disc" },
            Track => if video { "Episode" } else { "Track" },
        }
    }
    pub fn is_number(self) -> bool {
        matches!(self, Year | Disc | Track)
    }
    /// The letter after "%" in a template, the same as in rd_Media_Tagger.
    pub fn var(self) -> char {
        match self {
            Artist => '1',
            Album => '2',
            Title => '3',
            Year => '4',
            Genre => '5',
            Track => '6',
            Composer => '7',
            AlbumArtist => 'A',
            Disc => 'D',
        }
    }
}

pub fn values(t: &crate::library::Track) -> Values {
    let n = |n: u32| if n == 0 { String::new() } else { n.to_string() };
    [t.title.clone(), t.artist.clone(), t.album.clone(), t.album_artist.clone(), t.genre.clone(), t.composer.clone(), n(t.year), n(t.disc), n(t.track_no)]
}

/// Only the fields that differ.
pub fn changes(before: &Values, now: &Values) -> Tags {
    let text = |f: Field| (before[f as usize] != now[f as usize]).then(|| now[f as usize].trim().to_string());
    let number = |f: Field| text(f).map(|v| v.parse().unwrap_or(0));
    Tags {
        title: text(Title),
        artist: text(Artist),
        album: text(Album),
        album_artist: text(AlbumArtist),
        genre: text(Genre),
        composer: text(Composer),
        year: number(Year),
        disc: number(Disc),
        track: number(Field::Track),
    }
}

/// The tags in a video's name, as they are found when it is first added.
pub fn automatic(path: &str) -> Vec<(Field, String)> {
    let mut t = Track { path: path.into(), ..Default::default() };
    t.guess_series();
    let v = values(&t);
    [Title, Album, Year, Disc, Field::Track].into_iter().map(|f| (f, v[f as usize].clone())).filter(|x| !x.1.is_empty()).collect()
}

// ---- Templates

/// A list of templates, one of them the usual one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Templates {
    pub list: Vec<String>,
    pub default: usize,
    pub case: Case,
}

impl Templates {
    pub fn new(list: &[&str]) -> Self {
        Templates { list: list.iter().map(|s| s.to_string()).collect(), default: 0, case: Case::Keep }
    }
    pub fn current(&self) -> &str {
        self.list.get(self.default).map_or("", String::as_str)
    }
}

/// What a file name can have besides the tags.
#[derive(Clone, Debug, Default)]
pub struct FileInfo {
    pub bitrate: u32,
    pub seconds: u64,
    /// Its place among the chosen files, from 1, and how many they are.
    pub index: usize,
    pub count: usize,
    pub stem: String,
}

/// Fills in a template. Also returns the names of the tags that are empty.
pub fn format(template: &str, values: &Values, info: &FileInfo, video: bool) -> (String, Vec<&'static str>) {
    let (mut out, mut missing) = (String::new(), Vec::new());
    let mut it = template.chars().peekable();
    while let Some(c) = it.next() {
        let Some(&v) = it.peek().filter(|_| c == '%') else {
            out.push(c);
            continue;
        };
        it.next();
        let (name, value) = match v.to_ascii_uppercase() {
            '%' => {
                out.push('%');
                continue;
            }
            '0' => ("File Number", format!("{:0width$}", info.index, width = info.count.max(10).to_string().len())),
            '8' => ("Bitrate", if info.bitrate > 0 { info.bitrate.to_string() } else { String::new() }),
            '9' => ("Duration", if info.seconds > 0 { crate::text::clock(info.seconds * 1000) } else { String::new() }),
            'F' => ("File Name", info.stem.clone()),
            u => match Field::ALL.into_iter().find(|f| f.var() == u) {
                Some(f) => {
                    let value = values[f as usize].trim();
                    (f.label(video), if f == Field::Track && !value.is_empty() { format!("{value:0>2}") } else { value.into() })
                }
                None => {
                    out.extend(['%', v]);
                    continue;
                }
            },
        };
        if value.is_empty() && !missing.contains(&name) {
            missing.push(name);
        }
        out.push_str(&value);
    }
    (out, missing)
}

/// The new name of a file, with its old ending, or why it cannot have one.
pub fn new_name(template: &str, case: Case, values: &Values, info: &FileInfo, end: &str, video: bool) -> Result<String, String> {
    let (name, missing) = format(template, values, info, video);
    let name = sanitize(&case.apply(&name));
    if !missing.is_empty() {
        Err(format!("no {}", missing.join(", ")))
    } else if name.is_empty() {
        Err("the name would be empty".into())
    } else {
        Ok(if end.is_empty() { name } else { format!("{name}.{end}") })
    }
}

/// Makes a text safe as a file name on Linux, and on the Windows file systems
/// that external drives often have.
pub fn sanitize(name: &str) -> String {
    let safe = |c: char| match c {
        '/' | '\\' | ':' | '|' => '-',
        '"' => '\'',
        '<' => '(',
        '>' => ')',
        '*' | '?' => '_',
        c if c.is_control() => ' ',
        c => c,
    };
    let mut s = name.chars().map(safe).collect::<String>().trim().trim_end_matches(['.', ' ']).to_string();
    // A name with a dot in front would be hidden, also from the library.
    s = s.trim_start_matches(['.', ' ']).to_string();
    // The usual limit is 255 bytes, with the ending.
    while s.len() > 240 {
        s.pop();
    }
    let device = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let numbered = device.len() == 4 && (device.starts_with("COM") || device.starts_with("LPT")) && device.ends_with(|c: char| ('1'..='9').contains(&c));
    if numbered || matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        s.insert(0, '_');
    }
    s
}

/// A tag in a template that reads names, and what happens to its text.
#[derive(Clone, Debug, Default, PartialEq)]
struct Var {
    /// None is "%%": text to leave out.
    field: Option<Field>,
    prefix: String,
    suffix: String,
    remove: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum Token {
    Literal(String),
    Var(Var),
}

fn tokenize(segment: &str) -> Result<Vec<Token>, String> {
    fn bracket(s: &str) -> Option<(&str, &str)> {
        s.strip_prefix('[')?.split_once(']')
    }
    let (mut out, mut literal, mut rest) = (Vec::new(), String::new(), segment);
    while let Some(c) = rest.chars().next() {
        let mut var = Var::default();
        // "[text]:%3" puts text before the tag.
        if let Some((text, after)) = bracket(rest)
            && after.starts_with(":%")
        {
            var.prefix = text.into();
            rest = &after[1..];
        }
        if !rest.starts_with('%') {
            literal.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let v = rest[1..].chars().next().ok_or("The template ends with a lone %")?;
        var.field = Field::ALL.into_iter().find(|f| f.var() == v.to_ascii_uppercase());
        if var.field.is_none() && v != '%' {
            return Err(format!("%{v} is not a tag that a name can fill"));
        }
        rest = &rest[1 + v.len_utf8()..];
        loop {
            if let Some((text, after)) = rest.strip_prefix(":-").and_then(bracket) {
                var.remove.push(text.into());
                rest = after;
            } else if let Some((text, after)) = rest.strip_prefix(':').and_then(bracket).filter(|x| !x.1.starts_with(":%")) {
                var.suffix += text;
                rest = after;
            } else {
                break;
            }
        }
        if !literal.is_empty() {
            out.push(Token::Literal(std::mem::take(&mut literal)));
        } else if matches!(out.last(), Some(Token::Var(_))) {
            return Err("Put a separator between the tags".into());
        }
        out.push(Token::Var(var));
    }
    if !literal.is_empty() {
        out.push(Token::Literal(literal));
    }
    Ok(out)
}

/// How to read names with a template.
#[derive(Clone, Copy, Default)]
pub struct Reading {
    pub case: Case,
    /// Dots and "_" count as spaces: "%2 S%DE%6 %3" fits "Robots.S01E02.The.Move".
    pub spaces: bool,
}

/// Reads tags out of a path with a template such as "%2 - %6 - %3". A "\" or
/// "/" in it steps up one folder, and two of them skip one. A tag that is there
/// twice gets both texts. `Ok(None)` means the name does not match.
pub fn extract(template: &str, path: &str, how: Reading) -> Result<Option<Vec<(Field, String)>>, String> {
    let mut segments: Vec<Vec<Token>> = template.split(['\\', '/']).map(tokenize).collect::<Result<_, _>>()?;
    if !segments.iter().flatten().any(|t| matches!(t, Token::Var(v) if v.field.is_some())) {
        return Err("Add at least one tag, such as %3 for the name".into());
    }
    let mut names: Vec<String> = path.split('/').map(str::to_string).collect();
    if let Some(file) = names.last_mut() {
        *file = stem(file).into();
    }
    if how.spaces {
        let plain = |s: &mut String| *s = s.replace(['.', '_'], " ");
        names.iter_mut().for_each(plain);
        for t in segments.iter_mut().flatten() {
            match t {
                Token::Literal(l) => plain(l),
                Token::Var(v) => v.remove.iter_mut().for_each(plain),
            }
        }
    }
    let Some(skip) = names.len().checked_sub(segments.len()) else { return Ok(None) };
    let mut found = Vec::new();
    for (tokens, name) in segments.iter().zip(&names[skip..]) {
        if !tokens.is_empty() && !read(tokens, name, how, &mut found) {
            return Ok(None);
        }
    }
    let mut all: Vec<(Field, String)> = Vec::new();
    for (f, text) in found {
        match all.iter_mut().find(|x| x.0 == f) {
            None => all.push((f, text)),
            Some(x) if f.is_number() => {
                if x.1 != text {
                    return Ok(None);
                }
            }
            Some(x) => x.1 = format!("{} {text}", x.1.trim_end()),
        }
    }
    all.iter_mut().for_each(|x| x.1 = x.1.trim().into());
    Ok(Some(all))
}

/// A file name without its ending.
pub fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |p| if p.0.is_empty() { name } else { p.0 })
}

/// Matches one name. Each tag is as short as the rest of the template allows,
/// so "%2 %Dx%6" finds the series "Ren y Stimpy" and not just "Ren".
fn read(tokens: &[Token], name: &str, how: Reading, found: &mut Vec<(Field, String)>) -> bool {
    let (var, end) = match tokens {
        // Text after the end of the template does not matter.
        [] => return true,
        // Only at the start: the others end the tag before them.
        [Token::Literal(l), after @ ..] => return strip(name, l).is_some_and(|rest| read(after, rest, how, found)),
        [Token::Var(var)] => return keep(var, name, how, found),
        [Token::Var(var), Token::Literal(end), ..] => (var, end),
        [Token::Var(_), Token::Var(_), ..] => return false, // `tokenize` refuses these
    };
    let known = found.len();
    for (i, _) in name.char_indices() {
        if let Some(rest) = strip(&name[i..], end) {
            if keep(var, &name[..i], how, found) && read(&tokens[2..], rest, how, found) {
                return true;
            }
            found.truncate(known);
        }
    }
    false
}

/// Notes a tag. False if it has to be a number and is not one.
fn keep(var: &Var, value: &str, how: Reading, found: &mut Vec<(Field, String)>) -> bool {
    let Some(f) = var.field else { return true };
    let mut value = value.to_string();
    for r in var.remove.iter().filter(|r| !r.is_empty()) {
        value = value.replace(r.as_str(), "");
    }
    let value = if how.spaces { tidy(&value) } else { value.trim().into() };
    let value = format!("{}{}{}", var.prefix, how.case.apply(&value), var.suffix);
    if f.is_number() {
        // "05" is 5.
        let value = value.trim();
        let Some(n) = value.parse::<u32>().ok().filter(|_| value.len() <= 4) else { return false };
        found.push((f, n.to_string()));
    } else if !value.trim().is_empty() {
        found.push((f, value));
    }
    true
}

fn strip<'a>(s: &'a str, start: &str) -> Option<&'a str> {
    s.get(..start.len()).filter(|h| h.eq_ignore_ascii_case(start)).map(|_| &s[start.len()..])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
    EachWord,
    FirstWord,
}

impl Case {
    pub const ALL: [Case; 5] = [Case::Keep, Case::Lower, Case::Upper, Case::EachWord, Case::FirstWord];

    pub fn label(self) -> &'static str {
        match self {
            Case::Keep => "Keep unchanged",
            Case::Lower => "lowercase",
            Case::Upper => "UPPERCASE",
            Case::EachWord => "Capitalize Each Word",
            Case::FirstWord => "Capitalize first word",
        }
    }
    pub fn apply(self, s: &str) -> String {
        match self {
            Case::Keep => s.to_string(),
            Case::Lower => s.to_lowercase(),
            Case::Upper => s.to_uppercase(),
            Case::EachWord | Case::FirstWord => {
                let mut out = String::with_capacity(s.len());
                let mut start = true;
                for c in s.chars() {
                    if !c.is_alphanumeric() {
                        out.push(c);
                        // An apostrophe does not start a new word: "Don't".
                        start |= self == Case::EachWord && !matches!(c, '\'' | '’');
                    } else if std::mem::take(&mut start) {
                        out.extend(c.to_uppercase());
                    } else {
                        out.extend(c.to_lowercase());
                    }
                }
                out
            }
        }
    }
}

/// Replaces every occurrence of `find`. None when there is none.
pub fn replace(text: &str, find: &str, with: &str, same_case: bool, whole_word: bool) -> Option<String> {
    let eq = |a: char, b: char| a == b || (!same_case && a.to_lowercase().eq(b.to_lowercase()));
    let (t, f): (Vec<char>, Vec<char>) = (text.chars().collect(), find.chars().collect());
    let edge = |i: Option<usize>| i.and_then(|i| t.get(i)).is_none_or(|c| !c.is_alphanumeric());
    let (mut out, mut i, mut hit) = (String::new(), 0, false);
    while i < t.len() {
        let end = i + f.len();
        if !f.is_empty() && end <= t.len() && t[i..end].iter().zip(&f).all(|(a, b)| eq(*a, *b)) && (!whole_word || (edge(i.checked_sub(1)) && edge(Some(end)))) {
            out.push_str(with);
            i = end;
            hit = true;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    hit.then_some(out)
}

/// Removes what replacing leaves behind: "Name  - -" becomes "Name".
pub fn tidy(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    words.join(" ").trim_matches(|c: char| c.is_whitespace() || "-–_,".contains(c)).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        let get = |t: &str, p: &str| extract(t, p, Reading::default()).map(|o| o.map(|v| v.into_iter().map(|(f, s)| format!("{}={s}", f.var())).collect::<Vec<_>>().join("|")));
        let some = |s: &str| Ok(Some(s.to_string()));
        assert_eq!(get("%2 %Dx%6 - %3", "Ren/Ren y Stimpy 2x06 - Monkey.avi"), some("2=Ren y Stimpy|D=2|6=6|3=Monkey"));
        assert_eq!(get("%2.s%De%6.%%", "Mr.Robot.S01E05.1080p.mkv"), some("2=Mr.Robot|D=1|6=5"));
        assert_eq!(get("%2\\Season %D\\%6 - %3", "TV/Robots/Season 3/04 - Snow.mkv"), some("2=Robots|D=3|6=4|3=Snow"));
        assert_eq!(get("%6 - %3", "Snow.mkv"), Ok(None));
        assert_eq!(get("%6 - %3", "x - Snow.mkv"), Ok(None));
        assert_eq!(get("a\\b\\%3", "Ñandú.mkv"), Ok(None));
        assert_eq!(get("é%3", "Ñandú.mkv"), Ok(None));
        for bad in ["%", "%2%3", "%z", "abc", ""] {
            assert!(extract(bad, "a.mkv", Reading::default()).is_err(), "{bad}");
        }
    }

    /// The examples of rd_Media_Tagger, with numbers where the library has numbers.
    #[test]
    fn templates_like_media_tagger() {
        let how = Reading::default();
        let get = |t: &str, p: &str| extract(t, p, how).unwrap().map(|v| v.into_iter().map(|(f, s)| format!("{}={s}", f.var())).collect::<Vec<_>>().join("|"));
        let some = |s: &str| Some(s.to_string());
        let potter = "m/Track05 - The Philosopher's Stone - Chapter 02b - At the Zoo with Dudley - J. K. Rowling.ogg";
        assert_eq!(get("%1 - %2 (%4)\\%6 - %3", "Mozart - Requiem (1987) (160)/01 - Requiem.mp3"), some("1=Mozart|2=Requiem|4=1987|6=1|3=Requiem"));
        assert_eq!(get("%6:-[Track] - %2 - %3 - %3 - %1", potter), some("6=5|2=The Philosopher's Stone|3=Chapter 02b At the Zoo with Dudley|1=J. K. Rowling"));
        assert_eq!(
            get("%6:-[Track] - [Audio Book: Harry Potter - ]:%2 - %3:[ - ] - %3 - %1", potter),
            some("6=5|2=Audio Book: Harry Potter - The Philosopher's Stone|3=Chapter 02b - At the Zoo with Dudley|1=J. K. Rowling")
        );
        assert_eq!(get("%1\\\\%6 - %% - %3", "m/Queen/CD1/02 - junk - Song.flac"), some("1=Queen|6=2|3=Song"));
        assert_eq!(get("%1\\%2\\%3\\%5", "a.mp3"), None);
        assert!(extract("%8", "a.mp3", how).is_err());
        let spaces = |t: &str, case| extract(t, "A/Mr.Robot.S01E02.the_move.mkv", Reading { case, spaces: true }).unwrap().unwrap().into_iter().map(|f| f.1).collect::<Vec<_>>();
        assert_eq!(spaces("%2 S%DE%6 %3", Case::EachWord), ["Mr Robot", "1", "2", "The Move"]);
        assert_eq!(spaces("%2.S%DE%6.[Dr. ]:%3", Case::Keep), ["Mr Robot", "1", "2", "Dr. the move"]);
    }

    #[test]
    fn names_from_tags() {
        let t = Track { title: "What? Who/Me".into(), album: "Robots".into(), disc: 1, track_no: 2, ..Default::default() };
        let info = FileInfo { bitrate: 320, seconds: 3725, index: 7, count: 120, stem: "old".into() };
        let get = |t: &str, v: &Values, case| new_name(t, case, v, &info, "mkv", true);
        assert_eq!(get("%2 S0%dE%6 - %3", &values(&t), Case::Keep).unwrap(), "Robots S01E02 - What_ Who-Me.mkv");
        assert_eq!(get("%0 %8 %9 %F 100%%", &values(&t), Case::Upper).unwrap(), "007 320 1-02-05 OLD 100%.mkv");
        assert_eq!(get("%3 %4 %1", &values(&t), Case::Keep), Err("no Year, Artist".into()));
        assert_eq!(get("...", &values(&t), Case::Keep), Err("the name would be empty".into()));
        assert_eq!((sanitize("con"), sanitize("Intro..."), sanitize(".hidden")), ("_con".into(), "Intro".into(), "hidden".into()));
        assert!(sanitize(&"ñ".repeat(400)).len() <= 240);
    }

    #[test]
    fn text_tools() {
        assert_eq!(Case::EachWord.apply("don't STOP me"), "Don't Stop Me");
        assert_eq!(Case::FirstWord.apply("la CASA ñ"), "La casa ñ");
        let r = replace("Balsamo - - por PREACHER lascaricaturas.com", "Por preacher lascaricaturas.com", "", false, false);
        assert_eq!(tidy(&r.unwrap()), "Balsamo");
        assert_eq!(replace("cat concat", "cat", "dog", true, true).as_deref(), Some("dog concat"));
        assert_eq!(replace("abc", "", "x", true, false), None);
        let t = crate::library::Track { title: "a".into(), disc: 2, ..Default::default() };
        let (before, mut now) = (values(&t), values(&t));
        (now[Disc as usize], now[Title as usize]) = ("3".into(), String::new());
        assert_eq!(changes(&before, &now), Tags { disc: Some(3), title: Some(String::new()), ..Default::default() });
    }
}
