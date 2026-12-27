//! Tags in Matroska and WebM files. Reads them itself; `mkvpropedit`, from
//! MKVToolNix, writes them in place.
use crate::tags::{Field, Values, MARK};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const INFO: u32 = 0x1549_A966;
const CLUSTER: u32 = 0x1F43_B675;
const TAGS: u32 = 0x1254_C367;

#[derive(Clone, Debug, Default, PartialEq)]
struct Simple {
    name: String,
    language: String,
    text: Option<String>,
    binary: Vec<u8>,
    inside: Vec<Simple>,
}

/// The tags of the whole file at one level: 70 is a series, 60 a season, and
/// 50 an episode or film.
#[derive(Clone, Debug, PartialEq)]
struct Tag {
    level: u64,
    kind: String,
    simple: Vec<Simple>,
}

/// Where this app keeps each field, as Matroska names them.
const PLACES: [(Field, u64, &str); 7] = [
    (Field::Album, 70, "TITLE"),
    (Field::Disc, 60, "PART_NUMBER"),
    (Field::Title, 50, "TITLE"),
    (Field::Track, 50, "PART_NUMBER"),
    (Field::Artist, 50, "ARTIST"),
    (Field::Genre, 50, "GENRE"),
    (Field::Year, 50, "DATE_RELEASED"),
];

/// A number of the kind that starts elements. `mark` keeps its length bit.
fn vint(r: &mut impl Read, mark: bool) -> io::Result<(u64, usize)> {
    let mut b = [0; 1];
    r.read_exact(&mut b)?;
    let n = b[0].leading_zeros() as usize + 1;
    if n > 8 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut v = u64::from(if mark { b[0] } else { b[0] & (0xFFu16 >> n) as u8 });
    for _ in 1..n {
        r.read_exact(&mut b)?;
        v = v << 8 | u64::from(b[0]);
    }
    Ok((v, n))
}

/// The id and size of an element. No size: it goes on until its parent ends.
fn head(r: &mut impl Read) -> io::Result<(u32, Option<u64>)> {
    let id = vint(r, true)?.0;
    let (size, n) = vint(r, false)?;
    Ok((u32::try_from(id).map_err(|_| io::ErrorKind::InvalidData)?, (size != (1 << (7 * n)) - 1).then_some(size)))
}

/// The elements inside another one that was read whole.
fn children(mut data: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    while let Ok((id, Some(size))) = head(&mut data) {
        let Some((inside, rest)) = usize::try_from(size).ok().and_then(|s| data.split_at_checked(s)) else { break };
        out.push((id, inside));
        data = rest;
    }
    out
}

fn number(data: &[u8]) -> u64 {
    data.iter().take(8).fold(0, |n, b| n << 8 | u64::from(*b))
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).trim_end_matches('\0').to_string()
}

fn simple(data: &[u8]) -> Simple {
    let mut s = Simple { language: "und".into(), ..Default::default() };
    for (id, d) in children(data) {
        match id {
            0x45A3 => s.name = text(d),
            0x447A => s.language = text(d),
            0x4487 => s.text = Some(text(d)),
            0x4485 => s.binary = d.into(),
            0x67C8 => s.inside.push(simple(d)),
            _ => {}
        }
    }
    s
}

/// The tags of the whole file, and not those of a track or chapter.
fn whole_file(data: &[u8]) -> Vec<Tag> {
    let mut out = Vec::new();
    for (_, tag) in children(data).into_iter().filter(|c| c.0 == 0x7373) {
        let mut t = Tag { level: 50, kind: String::new(), simple: Vec::new() };
        let mut part = false;
        for (id, d) in children(tag) {
            match id {
                0x63C0 => for (id, d) in children(d) {
                    match id {
                        0x68CA => t.level = number(d),
                        0x63CA => t.kind = text(d),
                        0x63C5 | 0x63C9 | 0x63C4 | 0x63C6 => part |= number(d) != 0,
                        _ => {}
                    }
                },
                0x67C8 => t.simple.push(simple(d)),
                _ => {}
            }
        }
        if !part {
            out.push(t);
        }
    }
    out
}

/// The title of the file and its tags. `search` looks through the whole file if
/// its index does not list any tags.
fn tags(path: &Path, search: bool) -> io::Result<(String, Vec<Tag>)> {
    let mut f = io::BufReader::new(File::open(path)?);
    let end = f.seek(SeekFrom::End(0))?;
    f.rewind()?;
    let (id, size) = head(&mut f)?;
    if id != 0x1A45_DFA3 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "this is not a Matroska file"));
    }
    f.seek_relative(size.unwrap_or(0) as i64)?;
    let (id, size) = head(&mut f)?;
    if id != SEGMENT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let start = f.stream_position()?;
    let end = size.map_or(end, |s| end.min(start.saturating_add(s)));
    let whole = |f: &mut io::BufReader<File>, size: u64| -> io::Result<Vec<u8>> {
        if size > 64 << 20 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut data = vec![0; size as usize];
        f.read_exact(&mut data)?;
        Ok(data)
    };
    let mut places = vec![start];
    let (mut heads, mut title) = (Vec::new(), String::new());
    let mut found: Vec<(u64, Vec<Tag>)> = Vec::new();
    // The top of the file first, and then what its index points to.
    while let Some(mut at) = places.pop() {
        let top = at == start;
        while at < end {
            f.seek(SeekFrom::Start(at))?;
            let Ok((id, Some(size))) = head(&mut f) else { break };
            let next = f.stream_position()?.saturating_add(size);
            if id == TAGS && !found.iter().any(|x| x.0 == at) {
                found.push((at, whole_file(&whole(&mut f, size)?)));
            } else if id == INFO {
                title = children(&whole(&mut f, size)?).into_iter().find(|c| c.0 == 0x7BA9).map(|c| text(c.1)).unwrap_or_default();
            } else if id == SEEK_HEAD && !heads.contains(&at) {
                heads.push(at);
                for (_, seek) in children(&whole(&mut f, size)?) {
                    let of = |id| children(seek).into_iter().find(|c| c.0 == id).map(|c| number(c.1));
                    if let (Some(id), Some(to)) = (of(0x53AB), of(0x53AC))
                        && [u64::from(TAGS), u64::from(SEEK_HEAD)].contains(&id)
                    {
                        places.push(start.saturating_add(to));
                    }
                }
            }
            if !top || (id == CLUSTER && !search) {
                break;
            }
            at = next;
        }
    }
    found.sort_by_key(|x| x.0);
    Ok((title, found.into_iter().flat_map(|x| x.1).collect()))
}

fn marked(tags: &[Tag]) -> bool {
    tags.iter().any(|t| t.simple.iter().any(|s| s.name == MARK))
}

fn values(tags: &[Tag]) -> Values {
    let mut v = Values::default();
    for (f, level, name) in PLACES {
        let found = tags.iter().filter(|t| t.level == level).flat_map(|t| &t.simple).find(|s| s.name.eq_ignore_ascii_case(name));
        v[f as usize] = found.and_then(|s| s.text.clone()).unwrap_or_default();
    }
    v
}

/// The tags that this app wrote, or else the title of the file.
pub fn read(path: &Path) -> Result<Values, String> {
    let (title, tags) = tags(path, false).unwrap_or_default();
    if marked(&tags) { Ok(values(&tags)) } else { Err(title) }
}

fn escape(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn write_simple(out: &mut String, s: &Simple) {
    *out += &format!("<Simple><Name>{}</Name>", escape(&s.name));
    match &s.text {
        Some(t) => *out += &format!("<String>{}</String>", escape(t)),
        None if !s.binary.is_empty() => {
            let hex: String = s.binary.iter().map(|b| format!("{b:02x}")).collect();
            *out += &format!("<Binary format=\"hex\">{hex}</Binary>");
        }
        None => {}
    }
    *out += &format!("<TagLanguage>{}</TagLanguage>", escape(if s.language.is_empty() { "und" } else { &s.language }));
    s.inside.iter().for_each(|s| write_simple(out, s));
    *out += "</Simple>";
}

/// The tags already in the file, with those of the library in place of theirs.
fn merge(mut old: Vec<Tag>, want: &Values) -> Vec<Tag> {
    let ours = marked(&old);
    for (f, level, name) in PLACES {
        // Something that the library never showed is not emptied.
        if ours || !want[f as usize].is_empty() {
            old.iter_mut().filter(|t| t.level == level).for_each(|t| t.simple.retain(|s| !s.name.eq_ignore_ascii_case(name)));
        }
    }
    old.iter_mut().for_each(|t| t.simple.retain(|s| s.name != MARK));
    old.retain(|t| !t.simple.is_empty());
    let mark = (50, MARK, "1".to_string());
    for (level, name, value) in PLACES.iter().map(|(f, l, n)| (*l, *n, want[*f as usize].clone())).chain([mark]).filter(|x| !x.2.is_empty()) {
        let new = Simple { name: name.into(), language: "und".into(), text: Some(value), ..Default::default() };
        match old.iter_mut().find(|t| t.level == level) {
            Some(t) => t.simple.push(new),
            None => {
                let kind = match level { 70 => "COLLECTION", 60 => "SEASON", _ => "" };
                old.push(Tag { level, kind: kind.into(), simple: vec![new] });
            }
        }
    }
    old
}

pub fn write(path: &Path, want: &Values) -> Result<(), String> {
    let old = tags(path, true).map_err(|e| e.to_string())?.1;
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Tags>");
    for t in merge(old, want) {
        xml += &format!("<Tag><Targets><TargetTypeValue>{}</TargetTypeValue>", t.level);
        if !t.kind.is_empty() {
            xml += &format!("<TargetType>{}</TargetType>", escape(&t.kind));
        }
        xml += "</Targets>";
        t.simple.iter().for_each(|s| write_simple(&mut xml, s));
        xml += "</Tag>";
    }
    xml += "</Tags>\n";
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let list = std::env::temp_dir().join(format!("rd_zentunes-{}-{}-{}.xml", std::process::id(), crate::text::now(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let made = File::options().write(true).create_new(true).open(&list).and_then(|mut f| f.write_all(xml.as_bytes()));
    let mut run = std::process::Command::new("mkvpropedit");
    // Names with accents need it.
    run.env("LC_ALL", "C.UTF-8").arg(path).arg("--tags").arg(format!("global:{}", list.display()));
    let title = &want[Field::Title as usize];
    if !title.is_empty() {
        run.args(["--edit", "info", "--set"]).arg(format!("title={title}"));
    }
    let done = made.and_then(|()| run.stdin(std::process::Stdio::null()).output());
    let _ = std::fs::remove_file(&list);
    match done {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err("MKVToolNix is needed to write tags into this kind of file. Install the package mkvtoolnix".into()),
        Err(e) => Err(e.to_string()),
        // 1 is only a warning.
        Ok(o) if matches!(o.status.code(), Some(0 | 1)) => Ok(()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or("mkvpropedit failed").to_string()),
    }
}
