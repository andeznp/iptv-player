#!/usr/bin/env bash
# Downloads VideoLAN's prebuilt VLCKit (the video player, ~830 MB) with curl
# and sets it up as a local Swift package in ios/build/vlckit-pkg, which
# project.yml uses. Xcode's own package downloader times out on slow
# connections; curl resumes an interrupted download.
#
# Same file and checksum as VideoLAN's Package.swift at the commit we used
# before (github.com/videolan/vlckit 40045c72).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
url="https://download.videolan.org/cocoapods/unstable/VLCKit-4.0-20261209-2142.zip"
sha="d24dd8461168aa5a6e5f5248b0d21bd6dcf91345115c966da2edb19c8c480aa5"
pkg="$here/build/vlckit-pkg"
zip="$here/build/VLCKit-4.0-20261209-2142.zip"

if [ -f "$pkg/.sha" ] && [ "$(cat "$pkg/.sha")" = "$sha" ] && [ -d "$pkg/VLCKit.xcframework" ]; then
    echo "VLCKit already set up."
    exit 0
fi
mkdir -p "$here/build"

checksum() { shasum -a 256 "$1" 2>/dev/null | cut -d' ' -f1; }

# A copy downloaded earlier by hand (e.g. into /tmp) saves the download.
for f in "${VLCKIT_ZIP:-}" /tmp/vlckit.zip "$HOME/Downloads/VLCKit-4.0-20261209-2142.zip"; do
    if [ -n "$f" ] && [ -f "$f" ] && [ ! -f "$zip" ] && [ "$(checksum "$f")" = "$sha" ]; then
        echo "Using the copy at $f"
        cp "$f" "$zip"
    fi
done

# Fastest: the copy on this repo's GitHub release (made by the "VLCKit mirror"
# workflow). Needs the GitHub command-line tool, signed in.
if { [ ! -f "$zip" ] || [ "$(checksum "$zip")" != "$sha" ]; } && command -v gh > /dev/null; then
    echo "Downloading VLCKit from your GitHub release (about 830 MB)"
    # curl with the gh login, for a progress bar (gh release download shows none).
    asset=$(cd "$here" && gh api "repos/{owner}/{repo}/releases/tags/vlckit-4.0-20261209-2142" \
        --jq ".assets[] | select(.name == \"$(basename "$zip")\") | .url" 2>/dev/null || true)
    if [ -n "$asset" ] && curl -fL --retry 5 -C - -# -o "$zip" \
            -H "Authorization: Bearer $(gh auth token)" -H "Accept: application/octet-stream" "$asset"; then
        [ "$(checksum "$zip")" = "$sha" ] || { echo "The GitHub copy didn't match the checksum; trying VideoLAN."; rm -f "$zip"; }
    else
        echo "No copy on GitHub; downloading from VideoLAN instead."
    fi
fi

if [ ! -f "$zip" ] || [ "$(checksum "$zip")" != "$sha" ]; then
    echo "Downloading VLCKit from VideoLAN (about 830 MB; an interrupted download resumes)"
    for attempt in 1 2 3 4 5 6 7 8; do
        if curl -L --fail --retry 5 --retry-delay 3 --connect-timeout 30 -C - -o "$zip.part" "$url"; then
            break
        fi
        echo "Download interrupted (try $attempt of 8); resuming in 5 s"
        sleep 5
    done
    [ "$(checksum "$zip.part")" = "$sha" ] || {
        echo "The VLCKit download is incomplete or damaged. Run this again to resume, or delete $zip.part to start over."
        exit 1
    }
    mv "$zip.part" "$zip"
fi

echo "Unpacking VLCKit"
rm -rf "$pkg" "$here/build/vlckit-unzip"
mkdir -p "$pkg" "$here/build/vlckit-unzip"
unzip -q "$zip" -d "$here/build/vlckit-unzip"
fw=$(find "$here/build/vlckit-unzip" -maxdepth 4 -type d -name 'VLCKit.xcframework' | head -n 1)
[ -n "$fw" ] || { echo "VLCKit.xcframework not found in the download"; exit 1; }
mv "$fw" "$pkg/VLCKit.xcframework"
rm -rf "$here/build/vlckit-unzip"
cat > "$pkg/Package.swift" <<'SWIFT'
// swift-tools-version: 5.9
// Made by ios/fetch-vlckit.sh: VideoLAN's prebuilt VLCKit, downloaded with curl.
import PackageDescription

let package = Package(
    name: "VLCKit",
    platforms: [.iOS(.v15)],
    products: [.library(name: "VLCKit", targets: ["VLCKit"])],
    targets: [.binaryTarget(name: "VLCKit", path: "VLCKit.xcframework")]
)
SWIFT
echo "$sha" > "$pkg/.sha"
echo "VLCKit ready."
