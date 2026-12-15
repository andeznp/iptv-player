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
  <key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoads</key><true/></dict>
</dict>
</plist>
PLIST

# libmpv is opened at run time (dlopen), so bundle it and everything it links to.
cp "$BREW/lib/libmpv.2.dylib" "$FW/"
chmod u+w "$FW/libmpv.2.dylib"
install_name_tool -id "@loader_path/libmpv.2.dylib" "$FW/libmpv.2.dylib"
dylibbundler -of -b -x "$FW/libmpv.2.dylib" -d "$FW" -p "@loader_path/" -s "$BREW/lib" </dev/null

# Nothing may still point into Homebrew.
if otool -L "$FW"/*.dylib | grep -E "$BREW|/usr/local/(opt|Cellar)"; then
  echo "error: bundled libraries still reference Homebrew paths" >&2
  exit 1
fi

cp packaging/README-macOS.txt "$APP/../README.txt"
cp LICENSE "$APP/../LICENSE.txt"
codesign --force --deep --sign - "$APP"     # ad-hoc signature (required on Apple Silicon)
codesign --verify --deep --strict "$APP"
(cd dist && ditto -c -k --keepParent IPTVPlayer.app IPTVPlayer-macOS.zip.tmp && \
  zip -q IPTVPlayer-macOS.zip.tmp README.txt LICENSE.txt && mv IPTVPlayer-macOS.zip.tmp IPTVPlayer-macOS.zip)
echo "Done: dist/IPTVPlayer-macOS.zip (needs macOS ${MIN_MACOS} or newer)"
