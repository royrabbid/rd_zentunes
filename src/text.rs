//! Small text helpers.

/// Lower case without accents, so searching "cancion" finds "Canción".
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.trim().chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {} // combining accents
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ë' | 'ê' => out.push('e'),
            'í' | 'ì' | 'ï' | 'î' => out.push('i'),
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ú' | 'ù' | 'ü' | 'û' => out.push('u'),
            'ñ' => out.push('n'),
            'ç' => out.push('c'),
            '’' | '´' | '`' => out.push('\''),
            c => out.push(c),
        }
    }
    out
}

/// Sort key: folded, ignoring a leading "The ", with empty values last.
pub fn sort_key(s: &str) -> String {
    let f = fold(s);
    match f.strip_prefix("the ") {
        _ if f.is_empty() => "\u{10ffff}".into(),
        Some(rest) => rest.to_string(),
        None => f,
    }
}

pub fn clock(millis: u64) -> String {
    let s = millis / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// "9,825 songs, 27.3 days, 66.4 GB". `noun` is "song" or "video".
pub fn summary(songs: usize, noun: &str, millis: u64, bytes: u64) -> String {
    let h = millis as f64 / 3_600_000.0;
    let time = if h >= 24.0 {
        format!("{:.1} days", h / 24.0)
    } else if h >= 1.0 {
        format!("{h:.1} hours")
    } else {
        let m = (h * 60.0).round();
        format!("{m} minute{}", if m == 1.0 { "" } else { "s" })
    };
    format!("{} {noun}{}, {time}, {}", thousands(songs), if songs == 1 { "" } else { "s" }, size(bytes))
}

pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 { format!("{:.2} GB", mb / 1000.0) } else { format!("{mb:.1} MB") }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Unix time as "2024-08-28 14:05", in local time. Empty for 0.
pub fn date(t: i64) -> String {
    use chrono::{Local, TimeZone};
    let at = if t > 0 { Local.timestamp_opt(t, 0).single() } else { None };
    at.map_or(String::new(), |d| d.format("%Y-%m-%d %H:%M").to_string())
}

/// A hash that stays the same between runs (FNV-1a), used to name cached covers.
pub fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(fold("  Canción Ñandú "), "cancion nandu");
        assert_eq!(fold("Cancio\u{301}n"), "cancion");
        assert_eq!(sort_key("The Beatles"), "beatles");
        assert_eq!(clock(212_662), "3:32");
        assert_eq!(clock(3_725_000), "1:02:05");
        assert_eq!(thousands(9825), "9,825");
        assert_eq!(thousands(100), "100");
        assert_eq!(date(0), "");
        assert!(date(1_724_853_900).starts_with("2024-08-2"));
    }
}
