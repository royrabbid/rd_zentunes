//! Renames files, without ever replacing another one.
use rustix::fs::{renameat_with, RenameFlags, CWD};
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::io::Errno;
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {
            // This drive cannot check it by itself.
            if to.symlink_metadata().is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            std::fs::rename(from, to)
        }
        Err(e) => Err(e.into()),
    }
}

/// "a" and "A" on a Windows file system.
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.symlink_metadata(), b.symlink_metadata()), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino()))
}

/// Renames files inside their folders. Files can also take each other's names,
/// for which they get a temporary one. Returns which were renamed, by their
/// place in `moves`, and what went wrong with the others.
pub fn all(moves: &[(PathBuf, PathBuf)]) -> (Vec<usize>, Vec<String>) {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let sources: HashSet<&Path> = moves.iter().map(|m| m.0.as_path()).collect();
    let (mut done, mut errors) = (Vec::new(), Vec::new());
    let mut targets = HashSet::new();
    let mut waiting: Vec<(usize, PathBuf)> = Vec::new();
    for (i, (from, to)) in moves.iter().enumerate().filter(|(_, m)| m.0 != m.1) {
        if !targets.insert(to.to_string_lossy().to_lowercase()) {
            errors.push(format!("{}: another file gets the name “{}” too", name(from), name(to)));
            continue;
        }
        let mut now = from.clone();
        if to.symlink_metadata().is_ok() {
            if !sources.contains(to.as_path()) && !same_file(from, to) {
                errors.push(format!("{}: “{}” already exists", name(from), name(to)));
                continue;
            }
            now = from.with_file_name(format!(".rd_zentunes-{}-{i}", std::process::id()));
            if let Err(e) = rename(from, &now) {
                errors.push(format!("{}: {e}", name(from)));
                continue;
            }
        }
        waiting.push((i, now));
    }
    // A name can still belong to a file that has not been renamed yet, so this
    // goes on until nothing moves any more.
    loop {
        let before = waiting.len();
        waiting.retain(|(i, now)| {
            let (from, to) = &moves[*i];
            if to.symlink_metadata().is_ok() {
                return true;
            }
            match rename(now, to) {
                Ok(()) => done.push(*i),
                Err(e) => {
                    errors.push(format!("{}: {e}", name(from)));
                    put_back(now, from, &mut errors);
                }
            }
            false
        });
        if waiting.len() == before {
            break;
        }
    }
    for (i, now) in waiting {
        let (from, to) = &moves[i];
        errors.push(format!("{}: “{}” already exists", name(from), name(to)));
        put_back(&now, from, &mut errors);
    }
    done.sort_unstable();
    (done, errors)
}

fn put_back(now: &Path, from: &Path, errors: &mut Vec<String>) {
    if now != from && let Err(e) = rename(now, from) {
        errors.push(format!("{} is now called {}: {e}", from.display(), now.display()));
    }
}

#[cfg(test)]
#[test]
fn never_replaces_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = |n: &str| dir.path().join(n);
    for n in ["a", "b", "c", "d", "e", "keep"] {
        std::fs::write(p(n), n).unwrap();
    }
    let read = |n: &str| std::fs::read_to_string(p(n)).unwrap_or_default();
    let run = |m: &[(&str, &str)]| all(&m.iter().map(|m| (p(m.0), p(m.1))).collect::<Vec<_>>());
    // Swapped, in a chain, onto another file, twice the same, and gone.
    let (done, errors) = run(&[("a", "b"), ("b", "a"), ("c", "keep"), ("d", "x"), ("e", "X"), ("gone", "y")]);
    assert_eq!((done, errors.len()), (vec![0, 1, 3], 3), "{errors:?}");
    assert_eq!([read("a"), read("b"), read("c"), read("keep"), read("x"), read("e")], ["b", "a", "c", "keep", "d", "e"]);
    // The second cannot move, so the first cannot either, and gets its name back.
    let (done, errors) = run(&[("a", "b"), ("b", "keep")]);
    assert_eq!((done, errors.len()), (vec![], 2), "{errors:?}");
    assert_eq!([read("a"), read("b")], ["b", "a"]);
    assert_eq!(run(&[("a", "A")]).0, [0]);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 6, "no temporary names are left");
}
