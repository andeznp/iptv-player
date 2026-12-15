# IPTV Player (Rust, Windows and Mac)

Personal IPTV player for Xtream Codes accounts and M3U playlists, with a TV guide (EPG).
All four planned steps are done: sources, live TV window, EPG, portable build.

**Just want to use it?** Open the `IPTVPlayer` folder (portable build) and read its
`README.txt`. Double-click `IPTVPlayer.exe`.

## Features
- Xtream Codes (several server addresses with automatic failover) and M3U/M3U8
  (link or file, Xtream `get.php` links are recognised).
- Categories, search across all channels, favorites, resume last channel.
- Playback through libmpv (hardware decoding, auto-reconnect when a stream drops).
- TV guide: now/next under the video, full guide grid (G), XMLTV from the panel or
  any EPG link, cached 12 h, Xtream short EPG as fallback for unmatched channels.
- Password kept in Windows Credential Manager or the macOS Keychain, never in logs or error messages.

## Layout
- `src/sources/` Xtream client and M3U parser
- `src/epg.rs` XMLTV parser and guide lookups
- `src/player/` libmpv binding (loaded at run time) and the player thread
- `src/app/` the egui window, settings, add/edit dialog, guide grid
- `examples/probe.rs`, `examples/epg_probe.rs` command-line checks
- `scripts/package-windows.sh` builds the portable folder from Linux

## Build on Windows
1. Install Rust from https://rustup.rs and accept its prompt to install the Visual Studio C++ Build Tools.
2. In this folder: `cargo build --release`
3. Copy `target\release\iptv-player.exe` as `IPTVPlayer.exe` into a folder together with `libmpv-2.dll`
   (from the portable folder, or from an `mpv-dev-x86_64-*.7z` at
   https://sourceforge.net/projects/mpv-player-windows/files/libmpv/).

`cargo test` runs the parser, EPG and fake-panel tests.

## Automatic builds
Every push to `main` builds and tests the Windows and Mac versions on GitHub and
publishes them on the Releases page: `IPTVPlayer-portable.zip` (Windows) and
`IPTVPlayer-macOS.zip` (Apple Silicon Mac) and `IPTVPlayer-macOS-Intel.zip` (Intel Mac, also runs on Apple Silicon); see `packaging/README-macOS.txt`.

## Build on a Mac
```
brew install mpv
cargo run --release
```
`scripts/package-macos.sh` (needs `brew install dylibbundler`) makes a
self-contained `IPTVPlayer.app` with libmpv inside.

## Build the portable folder from Linux
```
rustup target add x86_64-pc-windows-gnu
sudo apt install mingw-w64 p7zip-full
scripts/package-windows.sh
```

## Troubleshooting
- `IPTV_MPV_LOG=<path>` writes mpv's log (it includes stream links with the login).
- `IPTV_MPV_OPTS="key=value ..."` passes extra mpv options, e.g. `hwdec=no`.

Your login is never stored in the code; you enter it in the "+ Add" dialog.

## License
GPL-3.0-or-later (see `LICENSE`). The portable build bundles libmpv (https://mpv.io),
which is also GPL-licensed; its source is at https://github.com/mpv-player/mpv.
