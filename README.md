# rd_zentunes

An offline library and player for music and videos kept on several drives. It has no
store and no accounts, and it never connects to the Internet. It never
deletes your files. Tags you edit are written into them, and **Rename Files** renames them.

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
| MKVToolNix | writing tags into MKV and WebM videos | `mkvtoolnix` |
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
- Files that were renamed or moved are found again by their size and date, also in another
  source. They keep their tags, rating, playlists and artwork.
- What cannot be found is listed under **Not Found**, in orange in the sidebar, and marked
  "!" in playlists. There you can remove it, show where the file is now with **Locate…**, or
  choose **Look Again**. After removing it, the file is loaded as a new one when it is back.
- If a source's own folder was renamed, right-click the source and choose **Change Folder…**.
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
- The usual view is a grid of pictures, one for each season, album or single video.
  Double-click a season to see its episodes, or choose **as List** or **as Album List**.
- In a list, point at a row and click the triangle in front of it to play or pause it. The
  pictures in **as Album List** have a button that plays the whole season or album. Music
  has both too.
- Lists that hold only videos have columns for the series, season and episode.
- Videos and music each keep their own view. When you add artwork to a season, the videos
  change to **as Album List**: each season with its picture and its episodes beside it.

### Pictures for seasons

A season shows a frame of its first episode until you choose a picture. Right-click it
and open **Picture**:

- **Choose Season Picture…** takes a JPG, PNG, WebP, BMP or GIF file.
- **Use the Frame Playing Now** takes what is on the screen. While a video plays,
  right-clicking it offers the same for its own season.
- **Automatic Picture** uses the one in the season's folder, or else the frame again.

The tag editor has the same under its picture: **Choose…**, or click the picture, and
**Automatic**.

This works for music albums too. The app keeps its own copy of the picture.

You can also put the picture into the season's folder, with a name such as
`Robots_s01.jpg`, `Season 1.png` or `poster.webp`. If all videos in the folder are of one
season and it is the only picture there, any name will do. Press `F5` to see it at once.

## Removing

Right-click songs or videos and choose **Remove from Library…**, or press `Delete`.
**The files are never deleted from your drive**: the items only leave the library and
your playlists, and later scans do not add them again. To have them back, add the file or
its folder again.

## Tags

Select songs or videos and press `Ctrl+T`, or right-click and choose **Edit Tags…**.
The tag editor lists the files, with the tags of the chosen ones below. Click, `Ctrl`
and `Shift` choose files; what you type goes into all the chosen ones. Videos have a
series, season and episode, where songs have an album, disc and track.

| Tool | |
|---|---|
| Tags from Name | Fills the tags from the file names with a template, see below. For videos, **Automatic** needs no template |
| Rename Files | Names the files on the drive after their tags, with a template |
| Number | Numbers the chosen files in order, from any number |
| Replace | Finds and replaces text in one field or all, or removes it |
| Case | Lower case, upper case, or capitals for each word or the first |
| Swap | Exchanges artist, album (series) and name |
| Undo, Redo, Revert | Tags are not saved until you press **Save**. Undo also gives renamed files their old names back, while the editor is open |

The `▾` beside each field offers the names already in your library.

### Templates

They work as in rd_Media_Tagger, in both directions: `%2 %Dx%6 - %3` reads or makes
`Robots 1x02 - The Move`. The editor shows what each file gets before anything happens.

| | |
|---|---|
| `%1` artist, `%2` album or series, `%3` name, `%4` year, `%5` genre, `%6` track or episode, `%7` composer, `%A` album artist, `%D` disc or season | Tags |
| `%0` file number, `%8` bitrate, `%9` duration, `%F` old file name | Only for new names |
| `%%` | Text to leave out. In new names, a `%` |
| `\` | The folder above: `%2\Season %D\%6 - %3`. `\\` skips a folder |
| `[text]:%3`, `%3:[text]`, `%6:-[Track]` | Adds text before or after a tag, or removes it |

**Add** keeps a template in the list, and the one with the ★ is chosen when the page opens.
Songs and videos have their own lists. Renaming never replaces another file, and leaves out
files that lack a tag the template needs. Tags, ratings, playlists and artwork stay.

The list shows the name tag. Without one, it shows the file name.

### Tags are in the files

**Save** writes the tags into the files that you edited, and into no others. Other players
and rd_Media_Tagger can read them.

| Files | |
|---|---|
| MP3, M4A, AAC, FLAC, OGG, WAV, AIFF | All tags. Pictures and other tags in the file stay |
| MKV, WebM, MP4, M4V, MOV | Name, series, season, episode, artist, genre and year, in the usual places for TV shows |
| AVI | The same, in the free space at the start of the file. Other programs do not know the season |
| Other videos, such as VOB, WMV and MPEG | These have no place for tags, so they stay in the library |

A small window with a progress bar shows how far the saving is, and tells you when tags
are saved or files are renamed.

Songs and MP4 videos are changed in a copy, which takes the place of the file only after
its tags and sound were checked. If a file cannot be written, you are told, and its tags
stay in the library. Pictures you choose for albums and seasons are kept in the library too.

New videos start with the title inside the file, unless it is advertising, and with tags
read from names such as `Robots.S01E02.The Move.mkv` or
`Robots/Season 1/02 - The Move.mkv`.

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
| `Ctrl+,` preferences | | | |

**Edit > Preferences** has the colour of selections, pressed buttons and other highlights.

Right-click the column headers to choose columns. Drag songs onto a playlist to add
them, or inside a playlist to reorder them.

**File > Import Library XML** copies play counts, ratings, dates and playlists from
another player's library file. Songs are matched by folder and file name, so it works
even if the music has moved to another drive.

## Files

- `~/.local/share/rd_zentunes/library.json`: library, playlists and
  settings, and under `sources` the folders and drives your media is loaded from.
- `~/.local/share/rd_zentunes/art`: the pictures you chose for seasons and albums.
- `~/.cache/rd_zentunes/covers`: small copies of covers and pictures from videos. Safe to delete.

## Code

`src/sources.rs` finds drives, `scan.rs` reads tags, `library.rs` holds songs and
playlists, `player.rs`, `video.rs` and `queue.rs` play. `eq.rs` is the
equalizer, `series.rs` reads file names, `rename.rs` changes them, `filetags.rs`, `mkv.rs` and `avi.rs` write tags into files, and `tags.rs` has the tools of the tag editor. `app.rs` is the window's state;
`chrome.rs`, `list.rs`, `covers.rs`, `stage.rs`, `mixer.rs` and `tagger.rs` draw it. `build-release.sh` runs
the tests and builds; `deps.sh` installs what is missing.

## License

Copyright (C) 2026 Rod (royrabbid)

rd_zentunes is free software: you can use, share and change it under the terms of
the [GNU General Public License](LICENSE), version 3 or, at your option, any later
version. If you share a changed version, it must stay free under the same license,
with its source code available. It comes with no warranty.
