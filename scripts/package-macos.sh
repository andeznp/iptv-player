#!/usr/bin/env bash
# Build IPTVPlayer.app for Apple Silicon with libmpv and its libraries inside.
# Runs on macOS with Homebrew:  brew install mpv dylibbundler
#   usage: scripts/package-macos.sh        (after: cargo build --release)
set -euo pipefail
cd "$(dirname "$0")/.."

APP=dist/IPTVPlayer.app
FW="$APP/Contents/Frameworks"
BREW="$(brew --prefix)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
MIN_MACOS="$(sw_vers -productVersion | cut -d. -f1).0"   # Homebrew libraries need this macOS or newer

rm -rf dist && mkdir -p "$APP/Contents/MacOS" "$FW" "$APP/Contents/Resources"
cp target/release/iptv-player "$APP/Contents/MacOS/IPTVPlayer"
cp assets/IPTVPlayer.icns "$APP/Contents/Resources/IPTVPlayer.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>IPTV Player</string>
  <key>CFBundleDisplayName</key><string>IPTV Player</string>
  <key>CFBundleIdentifier</key><string>io.github.andeznp.iptvplayer</string>
  <key>CFBundleExecutable</key><string>IPTVPlayer</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>${MIN_MACOS}</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>CFBundleIconFile</key><string>IPTVPlayer</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.video</string>
  <key>NSLocalNetworkUsageDescription</key><string>IPTV Player connects to playlist and stream servers, which can be on your local network.</string>
</dict>
</plist>
PLIST

# libmpv is opened at run time (dlopen), so bundle it and everything it links to.
cp "$BREW/lib/libmpv.2.dylib" "$FW/"
chmod u+w "$FW/libmpv.2.dylib"
install_name_tool -id "@loader_path/libmpv.2.dylib" "$FW/libmpv.2.dylib"
# If it can't find a library it asks on stdin; answer "quit" so CI fails instead of hanging.
yes quit | dylibbundler -of -b -x "$FW/libmpv.2.dylib" -d "$FW" -p "@loader_path/" -s "$BREW/lib"

# Nothing may still point into Homebrew.
if otool -L "$FW"/* | grep -E "$BREW|/usr/local/(opt|Cellar)|@rpath/"; then
  echo "error: bundled libraries still reference Homebrew or @rpath paths" >&2
  exit 1
fi
if otool -l "$FW"/* | grep -A2 LC_RPATH | grep -E "path (/opt|/usr/local)"; then
  echo "error: bundled libraries still search Homebrew folders" >&2
  exit 1
fi

cp packaging/README-macOS.txt "$APP/../README.txt"
cp LICENSE "$APP/../LICENSE.txt"
# Ad-hoc signatures (required on Apple Silicon): each library, then the app.
for f in "$FW"/*; do codesign --force --sign - "$f"; done
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP"
(cd dist && ditto -c -k --norsrc --keepParent IPTVPlayer.app IPTVPlayer-macOS.zip.tmp && \
  zip -q IPTVPlayer-macOS.zip.tmp README.txt LICENSE.txt && mv IPTVPlayer-macOS.zip.tmp IPTVPlayer-macOS.zip)
echo "Done: dist/IPTVPlayer-macOS.zip (needs macOS ${MIN_MACOS} or newer)"
