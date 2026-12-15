IPTV Player for Mac
===================

IPTVPlayer-macOS.zip is for Apple Silicon Macs (M1 or newer).
IPTVPlayer-macOS-Intel.zip is for Intel Macs; it also runs on Apple Silicon
(macOS offers to install Rosetta the first time).
Each needs the macOS version it was built on or newer (see the release notes;
at least macOS 15 Sequoia).

Install: drag IPTVPlayer.app into your Applications folder.

First start: the app isn't notarized by Apple, so macOS blocks it the first
time. Open it once, close the warning, then go to System Settings > Privacy &
Security, scroll down and click "Open Anyway". (Or in Terminal:
  xattr -dr com.apple.quarantine /Applications/IPTVPlayer.app )

Then click "+ Add" and paste your Xtream server addresses, username and
password, or an M3U link.

Keys
  Up / Down   previous / next channel     Space   pause
  F           full screen                 Esc     leave full screen
  G           TV guide                    M       mute
  + / -       volume
  Copy and paste use Cmd+C / Cmd+V.

Where things are kept
  Settings: ~/Library/Application Support/IPTVPlayer
  Guide cache: ~/Library/Caches/IPTVPlayer
  Your password: the macOS Keychain (entries named "IPTVPlayer").
  After installing a new version, macOS may ask whether IPTVPlayer may use
  your Keychain item: click "Always Allow". If you click Deny, the app
  can't read the password; use Edit to enter it again.
  If macOS asks to find devices on your local network, allow it when your
  playlist or streams come from a device at home.

Video playback uses libmpv (https://mpv.io) and FFmpeg, bundled inside the
app, under the GPL. This app is GPL-3.0-or-later; see LICENSE.txt.
