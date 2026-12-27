# rd_zentunes

An offline library and player for music and videos kept on several drives. It has no
store and no accounts, and it never connects to the Internet. It never changes
your files.

## Download and run

    git clone https://github.com/royrabbid/rd_zentunes.git
    cd rd_zentunes
    ./run.sh

If Git is missing, install it first: `sudo apt install git`.

`run.sh` installs everything else by itself, then builds and opens the app. The first
run needs the Internet, may ask for your password, and takes a few minutes. After that
it starts straight away.

The first run also creates a shortcut with the app's icon,
`launcher/rd_zentunes.desktop`. Double-click it to start the app. If you move the
folder, run `./launcher/make-shortcut.sh`.

To add the app to your app launcher, run `./install.sh`. To remove it, run
`./install.sh --uninstall`; your library and settings are kept.

## Dependencies

**You do not have to install any of these yourself.** `run.sh`, `install.sh`,
`build-release.sh` and the shortcuts check them every time, and install only what is
missing, on Ubuntu, Debian, Fedora, Arch, openSUSE and distributions based on them.

| Needed | For | Package on Ubuntu |
|---|---|---|
| libmpv | playing videos | `libmpv2`, or `libmpv1` on 22.04 |
| ALSA | sound | `libasound2-dev` |
| OpenGL (GL and EGL) | drawing the window and videos | `libgl1`, `libegl1` |
| libxkbcommon-x11 | the keyboard | `libxkbcommon-x11-0` |
| C compiler, pkg-config, curl | building | `build-essential`, `pkg-config`, `curl` |
| Rust 1.96 or newer | building | from [rustup.rs](https://rustup.rs) |

If libmpv cannot be installed, music still plays and only videos do not. The app
installed with `install.sh` checks its libraries at every start on Ubuntu and Debian.

## Update

    git pull
    ./run.sh

It rebuilds only what changed. If you added the app to your launcher, also run
`./install.sh`.

## Sources

A source is a folder or a whole drive with music or videos in it. Add as many as you like
with **Add Source…**, `Ctrl+O`, by right-clicking and
choosing **Add Folder to Library…**, or by dropping a folder on the window.

To add single songs or videos without the rest of their folder, right-click and choose
**Add Files to Library…**, or drop them on the window. Their folder is then listed as a
source that holds only those files.

- A source that is not connected is greyed out, and so are its songs. They stay in
  the library and in playlists, and are skipped when playing.
- Drives are recognised by their own ID, so they are found again if they are
  mounted somewhere else. Connecting one picks up new and changed files.
- A song whose file was deleted disappears from the library. In playlists it is
  marked "!". A file that was moved inside its source keeps its rating and playlists.
- Right-click a source to rescan, rename, move or remove it.

**Music formats:** MP3, AAC and ALAC (M4A), FLAC, Ogg Vorbis, WAV, AIFF.

**Video formats:** MP4, M4V, MKV, WebM, AVI, MOV, MPEG, VOB, WMV, FLV, OGV, 3GP, TS,
M2TS and a few more.

## Videos

Videos in your sources appear under **Videos**, listed like songs, with ratings, play
counts and playlists. The next episode follows by itself.

- Double-click one to play it. Double-click the picture or press `F` for full screen.
- `Esc` goes back to the list. The video goes on playing, small, under the sidebar;
  click it to make it large again.
- `Left` / `Right` jump 10 seconds, `Up` / `Down` change the volume, `S` changes
  subtitles and `A` the sound track. Right-click the picture for a menu.
- The usual view is a grid of pictures, one for each series, album or single video.
  Double-click a series to see its episodes, or choose **as List** or **as Album List**.

## Removing

Right-click songs or videos and choose **Remove from Library…**, or press `Delete`.
**The files are never deleted from your drive**: the items only leave the library and
your playlists, and later scans do not add them again. They are listed under **Removed**
in the sidebar, where a right-click puts them back.

## Tags

Select one or more songs or videos and press `Ctrl+T`, or right-click and choose
**Edit Tags**. For videos, the album is the series, the disc is the season and the
track is the episode. With several selected, only the fields you fill in change, and
their episodes can be numbered in order.

New videos start with tags read from names such as `Robots.S01E02.The Move.mkv` or
`Robots/Season 1/02 - The Move.mkv`. Tags you edit are kept in the library, not in the
files, and stay when a file changes or moves inside its source.

## Equalizer

Click the button with three sliders, or press `Ctrl+E`. It has 10 or 31 bands, 16
presets and your own, and works for music and videos.

- Drag a knob, or hold `Shift` and draw the whole curve. The curve is what you hear:
  the overlap between bands is worked out for you.
- Choose a preset from the list. **Save…** keeps your curve in that list, or in a file;
  **Load…** brings a file back, also on another computer.
- **Auto** lowers the volume just enough that raised bands do not distort.
- The bars show the sound of the song that is playing. They do not move for videos.

## Main keys

| | | | |
|---|---|---|---|
| `Space` play or pause | `Ctrl+Left` / `Ctrl+Right` previous, next | `Ctrl+Up` / `Ctrl+Down` volume | `Ctrl+L` current song |
| `Ctrl+F` search | `Ctrl+B` column browser | `Ctrl+I` song details | `Ctrl+N` new playlist |
| `Ctrl+T` edit tags | `Ctrl+E` equalizer | `F` full-screen video | `F5` rescan |

Right-click the column headers to choose columns. Drag songs onto a playlist to add
them, or inside a playlist to reorder them.

**File > Import Library XML** copies play counts, ratings, dates and playlists from
another player's library file. Songs are matched by folder and file name, so it works
even if the music has moved to another drive.

## Files

- `~/.local/share/rd_zentunes/library.json`: library, playlists and
  settings, and under `sources` the folders and drives your media is loaded from.
- `~/.cache/rd_zentunes/covers`: small copies of covers and pictures from videos. Safe to delete.

## Code

`src/sources.rs` finds drives, `scan.rs` reads tags, `library.rs` holds songs and
playlists, `player.rs`, `video.rs` and `queue.rs` play. `eq.rs` is the
equalizer, and `series.rs` reads file names. `app.rs` is the window's state;
`chrome.rs`, `list.rs`, `covers.rs`, `stage.rs`, `mixer.rs` and `tagger.rs` draw it. `build-release.sh` runs
the tests and builds; `deps.sh` installs what is missing.

## License

Copyright (C) 2026 Rod (royrabbid)

rd_zentunes is free software: you can use, share and change it under the terms of
the [GNU General Public License](LICENSE), version 3 or, at your option, any later
version. If you share a changed version, it must stay free under the same license,
with its source code available. It comes with no warranty.
