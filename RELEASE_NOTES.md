## IPTV Player

A simple player for your IPTV subscription: Xtream Codes logins and M3U playlists, with a TV guide.

### Downloads

| File | For |
|---|---|
| `IPTVPlayer-portable.zip` | **Windows 10/11** (64-bit) |
| `IPTVPlayer-macOS.zip` | **Mac with Apple Silicon** (M1 or newer). Works on the macOS version it was built on or newer; see the note in the release. |
| `IPTVPlayer-android.apk` | **Android phones and tablets** (Android 7.0 or newer) |
| `IPTVPlayer-ios.ipa` | **iPhone and iPad** (iOS 17 or newer), installed with AltStore or Sideloadly; see below. It can arrive a few hours after the other files. |

### What it does
- **Xtream Codes and M3U**: paste your server addresses (one per line), username and password, or an M3U link or file. If one server is down, it tries the next.
- **Live TV**: categories, search across all channels, favourites (★), and it reopens the last channel you watched. Streams that drop reconnect automatically.
- **TV guide**: now and next under the video, and a full guide grid (press **G**). Click a programme that's on now to watch it.
- **Themes**: System, Dark or Light (top right).
- **Your login stays private**: the password is kept in Windows Credential Manager or the macOS Keychain, never in a file or in error messages.

### Install

**Windows**
1. Unzip `IPTVPlayer-portable.zip` anywhere and double-click `IPTVPlayer.exe` (keep `libmpv-2.dll` next to it).
2. If Windows shows "Windows protected your PC", click **More info → Run anyway** (the app isn't code-signed).
3. Updating: unzip the new version over the old folder. Your playlists and favourites are kept.

**Mac**
1. Unzip `IPTVPlayer-macOS.zip` and drag **IPTVPlayer.app** into Applications.
2. The first time, macOS blocks it because it isn't notarized: open it once, then go to **System Settings → Privacy & Security** and click **Open Anyway**.
3. After an update, if macOS asks to use your Keychain item, click **Always Allow**.

**Android**
1. Open this page on your phone and tap `IPTVPlayer-android.apk` to download it.
2. Open the downloaded file. The first time, Android asks to allow installing apps from your browser (or Files app): turn on **Allow from this source**, go back, and tap **Install**.
3. If Play Protect warns about an unknown app, tap **More details → Install anyway** (the app isn't from the Play Store).
4. Updating: install the newer APK the same way. Your playlists, favourites and saved login are kept.

**iPhone / iPad** (free, with your Apple ID)
1. On your Mac, install [AltStore](https://altstore.io) (AltServer) or [Sideloadly](https://sideloadly.io), and connect your iPhone with a cable the first time.
2. Download `IPTVPlayer-ios.ipa` on the Mac and drag it into Sideloadly (or, in AltStore on the iPhone, tap **+** and pick the file). Sign in with your Apple ID when asked.
3. On the iPhone, go to **Settings → General → VPN & Device Management**, tap your Apple ID and **Trust** it. Since iOS 16 also turn on **Settings → Privacy & Security → Developer Mode** (the phone restarts once).
4. With a free Apple ID the app must be re-signed every **7 days**: AltStore does this by itself over Wi-Fi while AltServer runs on your Mac; with Sideloadly install it again. Your playlists and favourites are kept.
5. Updating: install the newer `.ipa` the same way.

On iPhone: swipe up/down on the video (or use the arrows) to change channel, tap the video for the controls, press and hold a channel for its schedule, and use the picture-in-picture button to keep watching in a small window. For a TV, start **Screen Mirroring** to your Apple TV or AirPlay TV from Control Center: the TV shows the channel full screen while the phone shows the controls. The AirPlay button in the player sends the sound to AirPlay speakers. The password is kept in the iPhone's Keychain.

On Android: swipe up/down on the video (or use the arrows) to change channel, tap the video for the controls, long-press a channel for its schedule, and press Home while watching for picture-in-picture. The password is encrypted with the phone's Android Keystore.

### Keys (Windows and Mac)
| Key | Action |
|---|---|
| ↑ / ↓ | previous / next channel |
| Space | pause |
| F (or F11 on Windows) | full screen, Esc to leave |
| G | TV guide |
| M | mute |
| + / − | volume |

### Good to know
- Many providers allow only **one stream at a time**: close the stream on your TV or phone before watching here.
- If a playlist won't load, use **Edit** to check the login, or **Remove** it and add it again.
- Video playback uses [mpv](https://mpv.io) (on iPhone, [VLC](https://www.videolan.org)'s VLCKit). The app is open source under GPL-3.0.
