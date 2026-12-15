#!/usr/bin/env bash
# Build IPTVPlayer.app for Apple Silicon with libmpv and its libraries inside.
# Runs on macOS with Homebrew:  brew install mpv dylibbundler
#   usage: scripts/package-macos.sh        (builds the release binary first)
set -euo pipefail
cd "$(dirname "$0")/.."

APP=dist/IPTVPlayer.app
FW="$APP/Contents/Frameworks"
BREW="$(brew --prefix)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
MIN_MACOS="$(sw_vers -productVersion | cut -d. -f1).0"   # Homebrew libraries need this macOS or newer

# If any step fails, don't leave a half-built app behind.
trap 'echo "Packaging failed; see the error above." >&2; rm -rf dist' EXIT
cargo build --release --locked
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
# (Fed from a file, not "yes |": with pipefail, yes's broken pipe would end the script.)
printf 'quit\n%.0s' $(seq 1 100) > "$FW/.answers"
dylibbundler -of -b -x "$FW/libmpv.2.dylib" -d "$FW" -p "@loader_path/" -s "$BREW/lib" < "$FW/.answers"
rm -f "$FW/.answers"

# macOS 15.4+ refuses a library that lists the same LC_RPATH twice, which
# dylibbundler can leave behind. Keep one copy of each.
for f in "$FW"/*; do
  otool -l "$f" | awk '/cmd LC_RPATH/{getline; getline; print $2}' | sort | uniq -c | while read -r n p; do
    while [ "$n" -gt 1 ]; do
      install_name_tool -delete_rpath "$p" "$f"
      n=$((n - 1))
    done
  done
done
# dylibbundler turns libmpv's /usr/lib/swift search path into @loader_path/;
# the Swift runtime lives in the system, so put that path back.
for f in "$FW"/*; do
  deps="$(otool -L "$f")"; cmds="$(otool -l "$f")"   # (no "| grep -q": it breaks pipefail)
  if [[ "$deps" == *"@rpath/libswift"* && "$cmds" != *"path /usr/lib/swift "* ]]; then
    install_name_tool -add_rpath /usr/lib/swift "$f"
  fi
done
if otool -l "$FW"/* | awk '/:$/ && !/^Load command/{file=$0} /cmd LC_RPATH/{getline; getline; print file, $2}' | sort | uniq -d | grep .; then
  echo "error: duplicate LC_RPATH entries remain" >&2
  exit 1
fi

# Nothing may still point into Homebrew, and every @rpath/@loader_path
# library must be inside the bundle.
if otool -L "$FW"/* | grep -E "$BREW|/usr/local/(opt|Cellar)"; then
  echo "error: bundled libraries still reference Homebrew paths" >&2
  exit 1
fi
missing=0
for ref in $(otool -L "$FW"/* | awk '/^\t/{print $1}' | grep -E '^@(rpath|loader_path)/' | grep -v '^@rpath/libswift' | sort -u); do
  name="${ref#*/}"
  if [ ! -e "$FW/$name" ]; then
    echo "error: $ref is not in the bundle" >&2
    missing=1
  fi
done
[ "$missing" = 0 ] || exit 1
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
(cd dist && ditto -c -k --norsrc --keepParent IPTVPlayer.app IPTVPlayer-macOS.zip && \
  zip -q IPTVPlayer-macOS.zip README.txt LICENSE.txt)
trap - EXIT
echo "Done: dist/IPTVPlayer-macOS.zip (needs macOS ${MIN_MACOS} or newer)"
