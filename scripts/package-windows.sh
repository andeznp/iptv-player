#!/usr/bin/env bash
# Build the portable Windows folder from Linux (cross-compile with mingw-w64).
#   needs: rustup target add x86_64-pc-windows-gnu; mingw-w64; 7z; curl
#   usage: scripts/package-windows.sh [libmpv-dev.7z URL]
set -euo pipefail
cd "$(dirname "$0")/.."

MPV_URL="${1:-https://sourceforge.net/projects/mpv-player-windows/files/libmpv/mpv-dev-x86_64-20261108-git-55d3feb45c.7z/download}"
# SHA-256 of the default archive; pass a URL and MPV_SHA256=... for another build.
MPV_SHA256="${MPV_SHA256:-7c147cb7ceaba717414e782ef4398de728f679db6e86daaa8aeb175670cb7994}"
OUT=dist/IPTVPlayer
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

cargo build --release --target x86_64-pc-windows-gnu

rm -rf "$OUT" && mkdir -p "$OUT"
cp target/x86_64-pc-windows-gnu/release/iptv-player.exe "$OUT/IPTVPlayer.exe"

# libmpv from the mpv-winbuild project (generic x86-64 build, not -v3).
mkdir "$WORK/dl" "$WORK/x"
curl -fsSL -o "$WORK/dl/mpv-dev.7z" "$MPV_URL"
echo "$MPV_SHA256  $WORK/dl/mpv-dev.7z" | sha256sum -c --quiet
7z x -y -o"$WORK/x" "$WORK/dl/mpv-dev.7z" libmpv-2.dll >/dev/null
cp "$WORK/x/libmpv-2.dll" "$OUT/"

cp packaging/README.txt "$OUT/README.txt"
cp packaging/LICENSE.txt "$OUT/LICENSE.txt"
(cd "$OUT" && sha256sum IPTVPlayer.exe libmpv-2.dll > SHA256SUMS.txt)
echo "Portable folder ready: $OUT"
