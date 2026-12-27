//! Tags in AVI files. They go into the empty space that programs leave before
//! the video, so nothing else in the file moves or changes.
use crate::tags::{Field, Values};
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

/// AVI has no usual place for a season, so "ISEA" is this app's own.
const PLACES: [(Field, &[u8; 4]); 7] = [
    (Field::Title, b"INAM"),
    (Field::Artist, b"IART"),
    (Field::Album, b"IPRD"),
    (Field::Genre, b"IGNR"),
    (Field::Year, b"ICRD"),
    (Field::Disc, b"ISEA"),
    (Field::Track, b"IPRT"),
];
const MARK: &[u8; 4] = b"IRDZ";

type Items = Vec<([u8; 4], Vec<u8>)>;

/// The list of tags and the empty space around it: where it starts, how long
/// it is, and its tags.
fn space(f: &File) -> io::Result<Option<(u64, usize, Items)>> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "this is not an AVI file");
    let mut h = [0; 12];
    f.read_exact_at(&mut h, 0)?;
    if &h[..4] != b"RIFF" || &h[8..] != b"AVI " {
        return Err(bad());
    }
    let (mut at, mut found): (u64, Option<(u64, usize, Items)>) = (12, None);
    loop {
        f.read_exact_at(&mut h, at)?;
        let size = u32::from_le_bytes(h[4..8].try_into().unwrap()) as usize;
        let info = &h[..4] == b"LIST" && &h[8..] == b"INFO";
        if (info || &h[..4] == b"JUNK") && size < 1 << 20 {
            let whole = 8 + size + size % 2;
            let (_, len, items) = found.get_or_insert((at, 0, Vec::new()));
            *len += whole;
            if info {
                let mut data = vec![0; size];
                f.read_exact_at(&mut data, at + 8)?;
                let mut rest = &data[4..];
                while rest.len() >= 8 {
                    let n = u32::from_le_bytes(rest[4..8].try_into().unwrap()) as usize;
                    let Some(value) = rest.get(8..8 + n) else { break };
                    items.push((rest[..4].try_into().unwrap(), value.into()));
                    rest = rest.get(8 + n + n % 2..).unwrap_or(&[]);
                }
            }
        } else if found.is_some() || (&h[..4] == b"LIST" && &h[8..] == b"movi") {
            return Ok(found);
        }
        at += 8 + size as u64 + size as u64 % 2;
    }
}

/// The tags that this app wrote, or else the title of the file.
pub fn read(path: &Path) -> Result<Values, String> {
    let items = File::open(path).and_then(|f| space(&f)).ok().flatten().map(|x| x.2).unwrap_or_default();
    let mut v = Values::default();
    for (f, id) in PLACES {
        let found = items.iter().find(|i| i.0 == *id);
        v[f as usize] = found.map_or(String::new(), |i| String::from_utf8_lossy(&i.1).trim_end_matches('\0').to_string());
    }
    if items.iter().any(|i| i.0 == *MARK) { Ok(v) } else { Err(std::mem::take(&mut v[Field::Title as usize])) }
}

pub fn write(path: &Path, want: &Values) -> Result<(), String> {
    let say = |e: io::Error| e.to_string();
    let f = File::options().read(true).write(true).open(path).map_err(say)?;
    let Some((at, len, mut items)) = space(&f).map_err(say)? else { return Err("this file has no free space for tags".into()) };
    let ours = items.iter().any(|i| i.0 == *MARK);
    items.retain(|i| i.0 != *MARK && !PLACES.iter().any(|(f, id)| i.0 == **id && (ours || !want[*f as usize].is_empty())));
    for (f, id) in PLACES {
        if !want[f as usize].is_empty() {
            items.push((*id, [want[f as usize].as_bytes(), &[0]].concat()));
        }
    }
    items.push((*MARK, b"1\0".into()));
    let list = |items: &Items| {
        let mut out = b"INFO".to_vec();
        for (id, v) in items {
            out.extend(id);
            out.extend((v.len() as u32).to_le_bytes());
            out.extend(v);
            out.resize(out.len().next_multiple_of(2), 0);
        }
        [&b"LIST"[..], &(out.len() as u32).to_le_bytes(), &out].concat()
    };
    let mut new = list(&items);
    // What is left becomes empty space again, which takes 8 bytes itself.
    if new.len() < len && len - new.len() < 8 {
        let more = len - new.len();
        items.last_mut().unwrap().1.resize(2 + more, 0);
        new = list(&items);
    }
    if new.len() > len {
        return Err("these tags are too long for the free space in this file".into());
    }
    if new.len() < len {
        let rest = len - new.len() - 8;
        new.extend(b"JUNK");
        new.extend((rest as u32).to_le_bytes());
        new.resize(len, 0);
    }
    let mut old = vec![0; len];
    f.read_exact_at(&mut old, at).map_err(say)?;
    if let Err(e) = f.write_all_at(&new, at).and_then(|()| f.sync_all()) {
        let _ = f.write_all_at(&old, at);
        return Err(e.to_string());
    }
    Ok(())
}
