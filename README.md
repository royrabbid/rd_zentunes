# rd_zentunes

An offline music library and player for music kept on several drives. It has no
store and no accounts, and it never connects to the Internet. It never changes
your music files.

## Download and run

    git clone https://github.com/royrabbid/rd_zentunes.git
    cd rd_zentunes
    ./run.sh

If Git is missing, install it first: `sudo apt install git`.

`run.sh` installs everything else by itself: the sound package, a compiler and Rust.
It then builds and opens the app. The first run needs the Internet, may ask for your
password, and takes a few minutes. After that it starts straight away.

The first run also creates a shortcut with the app's icon,
`launcher/rd_zentunes.desktop`. Double-click it to start the app. If you move the
folder, run `./launcher/make-shortcut.sh`.

To add the app to your app launcher, run `./install.sh`. To remove it, run
`./install.sh --uninstall`; your library and settings are kept.

## Update

    git pull
    ./run.sh

It rebuilds only what changed. If you added the app to your launcher, also run
`./install.sh`.

## Sources

A source is a folder or a whole drive with music in it. Add as many as you like
with **Add Source…**, `Ctrl+O`, or by dropping a folder on the window.

- A source that is not connected is greyed out, and so are its songs. They stay in
  the library and in playlists, and are skipped when playing.
- Drives are recognised by their own ID, so they are found again if they are
  mounted somewhere else. Connecting one picks up new and changed files.
- A song whose file was deleted disappears from the library. In playlists it is
  marked "!". A file that was moved inside its source keeps its rating and playlists.
- Right-click a source to rescan, rename, move or remove it.

**Formats:** MP3, AAC and ALAC (M4A), FLAC, Ogg Vorbis, WAV, AIFF.

## Main keys

| | | | |
|---|---|---|---|
| `Space` play or pause | `Ctrl+Left` / `Ctrl+Right` previous, next | `Ctrl+Up` / `Ctrl+Down` volume | `Ctrl+L` current song |
| `Ctrl+F` search | `Ctrl+B` column browser | `Ctrl+I` song details | `Ctrl+N` new playlist |

Right-click the column headers to choose columns. Drag songs onto a playlist to add
them, or inside a playlist to reorder them.

**File > Import Library XML** copies play counts, ratings, dates and playlists from
another player's library file. Songs are matched by folder and file name, so it works
even if the music has moved to another drive.

## Files

- `~/.local/share/rd_zentunes/library.json`: library, playlists and settings.
- `~/.cache/rd_zentunes/covers`: small copies of covers. Safe to delete.

## Code

`src/sources.rs` finds drives, `scan.rs` reads tags, `library.rs` holds songs and
playlists, `player.rs` and `queue.rs` play. `app.rs` is the window's state;
`chrome.rs`, `list.rs` and `covers.rs` draw it. `build-release.sh` runs
the tests and builds; `deps.sh` installs what is missing.

## License

Copyright (C) 2026 Rod (royrabbid)

rd_zentunes is free software: you can use, share and change it under the terms of
the [GNU General Public License](LICENSE), version 3 or, at your option, any later
version. If you share a changed version, it must stay free under the same license,
with its source code available. It comes with no warranty.
