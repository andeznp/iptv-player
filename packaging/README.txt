IPTV Player - portable
======================

Start: double-click IPTVPlayer.exe. Keep libmpv-2.dll in the same folder.
Nothing is installed. Windows may show "Windows protected your PC" the first
time because the program isn't signed: click "More info", then "Run anyway".

First run
  1. Click "+ Add".
  2. Xtream Codes: paste your server addresses (one per line, the app tries
     the next one if a server is down), your username and password.
     M3U: paste a playlist link or pick a file, plus an EPG (XMLTV) link if
     your provider gives one.
  3. Save. Channels load, then the TV guide downloads in the background
     (about 75 MB for a big provider, refreshed every 12 hours).

Keys
  Up / Down   previous / next channel     Space   pause
  F or F11    full screen                 Esc     leave full screen
  G           TV guide                    M       mute
  + / -       volume
  Double-click the video for full screen. Star a channel to add it to
  Favorites.

Where things are kept
  Settings: %APPDATA%\IPTVPlayer
  Guide cache: %LOCALAPPDATA%\IPTVPlayer
  Your password: Windows Credential Manager (entries ending in ".IPTVPlayer").
  To remove everything: delete those two folders, and remove the password with
  the "Remove" button (or in Credential Manager).

If video doesn't play
  - "libmpv-2.dll ... could not be loaded": update your graphics driver
    (mpv needs vulkan-1.dll, which comes with it).
  - "The provider refused the stream": the account allows one connection,
    so close the stream on any other device first.
  - If the program closes or doesn't open, look in
    %APPDATA%\IPTVPlayer\crash.log
  - For a playback log, open PowerShell in this folder (Shift + right-click,
    "Open PowerShell window here" or "Open in Terminal") and run:
        $env:IPTV_MPV_LOG="$PWD\mpv.log"; .\IPTVPlayer.exe
    The log contains your stream links (with your login), so don't share
    it without removing those.

Video playback uses libmpv (https://mpv.io), licensed under the GPL v2+.
Its source is at https://github.com/mpv-player/mpv and the build used here
comes from https://sourceforge.net/projects/mpv-player-windows/files/libmpv/.
