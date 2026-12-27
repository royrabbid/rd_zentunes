//! Works out series, season, episode and title from a video's path.

#[derive(Debug, Default, PartialEq)]
pub struct Guess {
    pub series: String,
    pub season: u32,
    pub episode: u32,
    /// Empty if the name has only the number of the episode.
    pub title: String,
    pub year: u32,
}

/// Longer words first, so "episode" is not read as "ep" and "isode".
const SEASON: &[&str] = &["season", "temporada", "series", "temp", "s"];
const EPISODE: &[&str] = &["episode", "episodio", "capítulo", "capitulo", "cap", "ep", "e"];
/// From these words on, a file name describes the file and not the video.
const JUNK: &[&str] = &[
    "480p", "576p", "720p", "1080p", "1080i", "2160p", "4k", "uhd", "x264", "x265", "h264", "h265", "hevc", "xvid", "divx", "webrip", "web-dl", "web-rip", "bluray", "blu-ray",
    "bdrip", "brrip", "dvdrip", "hdtv", "hdrip", "remux", "aac", "ac3", "dts",
];

/// Whether words like "1080p" are in it. `s` is lower case.
pub fn is_junk(s: &str) -> bool {
    s.split(|c: char| !(c.is_alphanumeric() || c == '-')).any(|w| JUNK.contains(&w))
}

struct Mark {
    start: usize,
    end: usize,
    season: Option<u32>,
    episode: u32,
}

fn skip(s: &str, at: usize) -> usize {
    at + s[at..].bytes().take_while(|b| b" ._-#,".contains(b)).count()
}

/// A number of at most `max` digits, and where it ends.
fn number(s: &str, at: usize, max: usize) -> Option<(u32, usize)> {
    let n = s[at..].bytes().take_while(u8::is_ascii_digit).count();
    (1..=max).contains(&n).then(|| (s[at..at + n].parse().unwrap_or(0), at + n))
}

/// One of `words` followed by a number.
fn numbered(s: &str, at: usize, words: &[&str], max: usize) -> Option<(u32, usize)> {
    words.iter().find_map(|w| s[at..].starts_with(w).then(|| number(s, skip(s, at + w.len()), max)).flatten())
}

/// Where an episode's number really ends: "05x08a" is half of episode 8.
fn half(s: &str, at: usize) -> usize {
    at + usize::from(matches!(s.as_bytes().get(at), Some(b'a'..=b'd')) && ends(s, at + 1))
}

/// "s3", "Season III" or "sIII" as a whole name.
fn roman(name: &str) -> Option<u32> {
    let low = name.trim().to_ascii_lowercase();
    let n = ["temporada", "season", "s"].iter().find_map(|w| low.strip_prefix(w))?.trim_matches([' ', '.', '_', '-']);
    ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"].iter().position(|r| *r == n).map(|i| i as u32 + 1)
}

fn ends(s: &str, at: usize) -> bool {
    !s[at..].chars().next().is_some_and(char::is_alphanumeric)
}

/// Finds "S01E02", "1x02", "Season 1 Episode 2" or "Episode 2". `s` is lower case.
fn mark(s: &str) -> Option<Mark> {
    let mut before = ' ';
    let starts: Vec<usize> = s.char_indices().filter(|(_, c)| !std::mem::replace(&mut before, *c).is_alphanumeric()).map(|(i, _)| i).collect();
    for &i in &starts {
        if let Some((season, a)) = numbered(s, i, SEASON, 2)
            && let Some((episode, mut end)) = numbered(s, skip(s, a), EPISODE, 4)
        {
            // A double episode, "S01E01E02" or "S01E01-E02", counts as its first.
            while let Some((_, e)) = numbered(s, end + usize::from(s[end..].starts_with('-')), &["e"], 4) {
                end = e;
            }
            let end = half(s, end);
            if ends(s, end) {
                return Some(Mark { start: i, end, season: Some(season), episode });
            }
        }
        // "3x04", also as "Temp3x04".
        if let Some((season, a)) = number(s, i, 2).or_else(|| numbered(s, i, SEASON, 2))
            && s[a..].starts_with('x')
            && let Some((episode, end)) = number(s, a + 1, 3)
            && end - a > 2
            && ends(s, half(s, end))
        {
            let end = half(s, end);
            return Some(Mark { start: i, end, season: Some(season), episode });
        }
    }
    starts.into_iter().find_map(|i| {
        let (episode, end) = numbered(s, i, EPISODE, 4).filter(|(_, e)| ends(s, *e))?;
        Some(Mark { start: i, end, season: None, episode })
    })
}

/// "Season 2" or "Robots Season 2": what comes before, and the number.
fn season_folder(name: &str) -> Option<(String, u32)> {
    if let Some(n) = roman(name) {
        return Some((String::new(), n));
    }
    let low = name.to_ascii_lowercase();
    let mut before = ' ';
    let mut starts = low.char_indices().filter(|(_, c)| !std::mem::replace(&mut before, *c).is_alphanumeric()).map(|(i, _)| i);
    starts.find_map(|i| {
        let (n, _) = numbered(&low, i, SEASON, 2).filter(|(_, e)| ends(&low, *e))?;
        Some((clean(&name[..i]).0, n))
    })
}

/// Makes a file name readable, and finds its year.
fn clean(s: &str) -> (String, u32) {
    // "[Group] Name [ABCD1234]"
    let mut text = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => text.push(c),
            _ => {}
        }
    }
    let text = text.replace('_', " ");
    let text = if text.trim().contains(' ') { text } else { text.replace('.', " ") };
    let words: Vec<&str> = text.split_whitespace().collect();
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let junk = |w: &str| {
        let b = bare(w);
        w == "WEB" || JUNK.contains(&b.as_str()) || b.split_once('-').is_some_and(|(a, _)| JUNK.contains(&a))
    };
    let mut end = (1..words.len()).find(|i| junk(words[*i])).unwrap_or(words.len());
    let mut year = 0;
    if let Some(i) = (1..end).rev().find(|i| matches!(bare(words[*i]).parse::<u32>(), Ok(1900..=2099))) {
        year = bare(words[i]).parse().unwrap_or(0);
        // "Film (2019)" or "Film.2019.1080p", but "Holiday 2021" is a name.
        if i + 1 == end && (words[i].starts_with('(') || end < words.len()) {
            end = i;
        }
    }
    let name = words[..end].join(" ");
    let name = name.trim_matches(|c: char| c.is_whitespace() || "-–—_.,:([".contains(c));
    (name.to_string(), year)
}

/// `path` is relative to its source, with "/" between folders.
pub fn guess(path: &str) -> Guess {
    let mut folders: Vec<&str> = path.split('/').collect();
    let file = folders.pop().unwrap_or("");
    let stem = file.rsplit_once('.').map_or(file, |p| p.0);
    let low = stem.to_ascii_lowercase();
    // The nearest folder that names a season; the series is above it.
    let at = (folders.len().saturating_sub(2)..folders.len()).rev().find(|i| season_folder(folders[*i]).is_some());
    let season = at.and_then(|i| season_folder(folders[i]));
    // Inside a season's folder, "02 - Name" is enough.
    let found = mark(&low).or_else(|| {
        season.as_ref()?;
        if let Some((episode, end)) = number(&low, 0, 3).filter(|(_, e)| ends(&low, *e)) {
            return Some(Mark { start: 0, end, season: None, episode });
        }
        // "Name - Part 7"
        let mut before = ' ';
        let mut starts = low.char_indices().filter(|(_, c)| !std::mem::replace(&mut before, *c).is_alphanumeric()).map(|(i, _)| i);
        starts.find_map(|i| numbered(&low, i, &["parte", "part"], 3).filter(|(_, e)| ends(&low, *e)).map(|(episode, end)| Mark { start: i, end, season: None, episode }))
    });
    let Some(m) = found else {
        let (title, year) = clean(stem);
        return Guess { title: if title.is_empty() { stem.into() } else { title }, year, ..Default::default() };
    };
    let (mut series, year) = clean(&stem[..m.start]);
    if series.is_empty() {
        series = match &season {
            Some((name, _)) if !name.is_empty() => name.clone(),
            Some(_) => at.and_then(|i| i.checked_sub(1)).map(|i| clean(folders[i]).0).unwrap_or_default(),
            None => folders.last().map(|f| clean(f).0).unwrap_or_default(),
        };
    }
    let mut title = clean(&stem[m.end..]).0;
    // `clean` never treats the first word as junk, because a name may be one.
    if title.is_empty() || title.split(' ').next().is_some_and(|w| JUNK.contains(&w.to_lowercase().as_str())) {
        title.clear();
    }
    Guess { series, season: m.season.or(season.map(|s| s.1)).unwrap_or(0), episode: m.episode, title, year }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_series_from_names() {
        for (path, series, season, episode, title, year) in [
            ("Robots.S01E02.The.Move.720p.WEB-DL.x264-GRP.mkv", "Robots", 1, 2, "The Move", 0),
            ("TV/Robots - 1x03 - Rain.mp4", "Robots", 1, 3, "Rain", 0),
            ("Robots (2016)/Season 2/Robots s02e10-e11.mkv", "Robots", 2, 10, "", 0),
            ("Robots (2016)/Season 2/04 - Snow.mkv", "Robots", 2, 4, "Snow", 0),
            ("Robots Season 3/Episode 7.avi", "Robots", 3, 7, "", 0),
            ("La casa/Temporada 1/Capítulo 5 - Adiós.mp4", "La casa", 1, 5, "Adiós", 0),
            ("Ren&Stimpy/Ren Y Stimpy 05x08a Sammy y yo.avi", "Ren Y Stimpy", 5, 8, "Sammy y yo", 0),
            ("vInvasion/sIII/New folder/V.Invasion.Temp3x04_Español.avi", "V Invasion", 3, 4, "Español", 0),
            ("vInvasion/sII/V Invasion - Parte7_ESP.avi", "V Invasion", 2, 7, "ESP", 0),
            ("Films/Big Film Part 2.mkv", "", 0, 0, "Big Film Part 2", 0),
            ("Course/Episode 12 Loops.mp4", "Course", 0, 12, "Loops", 0),
            ("Show S01E01 1080p.mkv", "Show", 1, 1, "", 0),
            ("Films/Big.Film.2019.1080p.BluRay.mkv", "", 0, 0, "Big Film", 2019),
            ("Films/Big Film (2019).mkv", "", 0, 0, "Big Film", 2019),
            ("Holiday 2021.webm", "", 0, 0, "Holiday 2021", 2021),
            ("2012.mkv", "", 0, 0, "2012", 0),
            ("clip 1920x1080.mp4", "", 0, 0, "clip 1920x1080", 0),
            ("Apollo 13.mkv", "", 0, 0, "Apollo 13", 0),
            ("Ñandú.mkv", "", 0, 0, "Ñandú", 0),
            (".mkv", "", 0, 0, "", 0),
        ] {
            let g = guess(path);
            assert_eq!((g.series.as_str(), g.season, g.episode, g.title.as_str(), g.year), (series, season, episode, title, year), "{path}");
        }
    }
}
