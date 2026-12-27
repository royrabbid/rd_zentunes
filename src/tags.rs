//! What the tag editor does to tags: templates, letter case, find and replace.
//! It works as in RD_Mtagger, on the tags kept in the library.
use crate::library::{Tags, Track};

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
    /// The letter after "%" in a template, the same as in RD_Mtagger.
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
        title: text(Title).filter(|t| !t.is_empty()),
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

#[derive(Debug, PartialEq)]
enum Token {
    Literal(String),
    /// None is "%%": text to leave out.
    Var(Option<Field>),
}

fn tokenize(segment: &str) -> Result<Vec<Token>, String> {
    let mut out: Vec<Token> = Vec::new();
    let mut it = segment.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            match out.last_mut() {
                Some(Token::Literal(l)) => l.push(c),
                _ => out.push(Token::Literal(c.into())),
            }
            continue;
        }
        let v = it.next().ok_or("The template ends with a lone %")?.to_ascii_uppercase();
        let field = Field::ALL.into_iter().find(|f| f.var() == v);
        if field.is_none() && v != '%' {
            return Err(format!("%{v} is not a tag"));
        }
        if matches!(out.last(), Some(Token::Var(_))) {
            return Err("Put a separator between the tags".into());
        }
        out.push(Token::Var(field));
    }
    Ok(out)
}

/// Reads tags out of a path with a template such as "%2 - %6 - %3". A "\" or
/// "/" in it steps up one folder. `Ok(None)` means the name does not match.
pub fn extract(template: &str, path: &str) -> Result<Option<Vec<(Field, String)>>, String> {
    let segments: Vec<Vec<Token>> = template.split(['\\', '/']).map(tokenize).collect::<Result<_, _>>()?;
    if !segments.iter().flatten().any(|t| matches!(t, Token::Var(Some(_)))) {
        return Err("Add at least one tag, such as %3 for the name".into());
    }
    let mut names: Vec<&str> = path.split('/').collect();
    if let Some(file) = names.last_mut() {
        *file = file.rsplit_once('.').map_or(*file, |p| p.0);
    }
    let Some(skip) = names.len().checked_sub(segments.len()) else { return Ok(None) };
    let mut found = Vec::new();
    for (tokens, name) in segments.iter().zip(&names[skip..]) {
        if !read(tokens, name, &mut found) {
            return Ok(None);
        }
    }
    Ok(Some(found))
}

/// Matches one name. Each tag is as short as the rest of the template allows,
/// so "%2 %Dx%6" finds the series "Ren y Stimpy" and not just "Ren".
fn read(tokens: &[Token], name: &str, found: &mut Vec<(Field, String)>) -> bool {
    let (field, end) = match tokens {
        [] => return name.trim().is_empty(),
        // Only at the start: the others end the tag before them.
        [Token::Literal(l), after @ ..] => return strip(name, l).is_some_and(|rest| read(after, rest, found)),
        [Token::Var(field)] => return keep(*field, name, found),
        [Token::Var(field), Token::Literal(end), ..] => (*field, end),
        [Token::Var(_), Token::Var(_), ..] => return false, // `tokenize` refuses these
    };
    let known = found.len();
    for (i, _) in name.char_indices() {
        if let Some(rest) = strip(&name[i..], end) {
            if keep(field, &name[..i], found) && read(&tokens[2..], rest, found) {
                return true;
            }
            found.truncate(known);
        }
    }
    false
}

/// Notes a tag. False if it has to be a number and is not one.
fn keep(field: Option<Field>, value: &str, found: &mut Vec<(Field, String)>) -> bool {
    let (Some(f), value) = (field, value.trim()) else { return true };
    if f.is_number() {
        // "05" is 5.
        let Some(n) = value.parse::<u32>().ok().filter(|_| value.len() <= 4) else { return false };
        found.push((f, n.to_string()));
    } else if !value.is_empty() {
        found.push((f, value.into()));
    }
    true
}

fn strip<'a>(s: &'a str, start: &str) -> Option<&'a str> {
    s.get(..start.len()).filter(|h| h.eq_ignore_ascii_case(start)).map(|_| &s[start.len()..])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Lower,
    Upper,
    EachWord,
    FirstWord,
}

impl Case {
    pub const ALL: [Case; 4] = [Case::Lower, Case::Upper, Case::EachWord, Case::FirstWord];

    pub fn label(self) -> &'static str {
        match self {
            Case::Lower => "lowercase",
            Case::Upper => "UPPERCASE",
            Case::EachWord => "Capitalize Each Word",
            Case::FirstWord => "Capitalize first word",
        }
    }
    pub fn apply(self, s: &str) -> String {
        match self {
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
        let get = |t: &str, p: &str| extract(t, p).map(|o| o.map(|v| v.into_iter().map(|(f, s)| format!("{}={s}", f.var())).collect::<Vec<_>>().join("|")));
        let some = |s: &str| Ok(Some(s.to_string()));
        assert_eq!(get("%2 %Dx%6 - %3", "Ren/Ren y Stimpy 2x06 - Monkey.avi"), some("2=Ren y Stimpy|D=2|6=6|3=Monkey"));
        assert_eq!(get("%2.s%De%6.%%", "Mr.Robot.S01E05.1080p.mkv"), some("2=Mr.Robot|D=1|6=5"));
        assert_eq!(get("%2\\Season %D\\%6 - %3", "TV/Robots/Season 3/04 - Snow.mkv"), some("2=Robots|D=3|6=4|3=Snow"));
        assert_eq!(get("%6 - %3", "Snow.mkv"), Ok(None));
        assert_eq!(get("%6 - %3", "x - Snow.mkv"), Ok(None));
        assert_eq!(get("a\\b\\%3", "Ñandú.mkv"), Ok(None));
        assert_eq!(get("é%3", "Ñandú.mkv"), Ok(None));
        for bad in ["%", "%2%3", "%z", "abc", ""] {
            assert!(extract(bad, "a.mkv").is_err(), "{bad}");
        }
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
        assert_eq!(changes(&before, &now), Tags { disc: Some(3), ..Default::default() }, "a name is never emptied");
    }
}
