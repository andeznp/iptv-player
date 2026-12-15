IPTV Player for Mac (Apple Silicon)
===================================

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

Video playback uses libmpv (https://mpv.io) and FFmpeg, bundled inside the
app, under the GPL. This app is GPL-3.0-or-later; see LICENSE.txt.
