#!/usr/bin/env bash
# Builds IPTVPlayer-ios.ipa on your own Mac, the same unsigned file the
# release gets from GitHub, for when GitHub has no Mac free.
# Install it with Sideloadly or AltStore, which sign it with your Apple ID.
#
# Usage (from anywhere in the repo):
#   ios/make-ipa.sh              # makes IPTVPlayer-ios.ipa in the repo folder
#   ios/make-ipa.sh --upload     # also adds it to the newest GitHub release (needs `gh auth login`)
#
# Needs Xcode 16+ (from the App Store, opened once). Rust and XcodeGen are
# installed on the first run if missing.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/.."
upload=false
[ "${1:-}" = --upload ] && upload=true

say() { printf '\n==> %s\n' "$1"; }

if ! xcodebuild -version > /dev/null 2>&1; then
    echo "Xcode is missing. Install it from the App Store, open it once, then run:"
    echo "  sudo xcode-select -s /Applications/Xcode.app"
    exit 1
fi
# rustup's Rust, which can add the iPhone targets (a Rust from conda or
# Homebrew can't, so rustup's goes first on PATH).
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
if ! command -v rustup > /dev/null; then
    say "Installing Rust"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
fi
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
if ! command -v xcodegen > /dev/null; then
    if ! command -v brew > /dev/null; then
        echo "XcodeGen is missing. Install Homebrew (https://brew.sh), then run this again."
        exit 1
    fi
    say "Installing XcodeGen"
    brew install xcodegen
fi

# Version: the newest release's number, so the phone shows which one it is.
number=0
if command -v gh > /dev/null && tag=$(cd "$root" && gh release view --json tagName --jq .tagName 2>/dev/null); then
    number="${tag##*.}"
fi
[[ "$number" =~ ^[0-9]+$ ]] || number=0

say "Building the Rust core for iPhone"
"$here/build-rust.sh" release

say "Making the Xcode project"
(cd "$here" && xcodegen)

say "Building the app (takes a few minutes the first time)"
cd "$here"
mkdir -p build
xcodebuild build -project IPTVPlayer.xcodeproj -scheme IPTVPlayer -configuration Release \
    -destination generic/platform=iOS -derivedDataPath build/dd \
    CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY="" \
    MARKETING_VERSION="0.1.$number" CURRENT_PROJECT_VERSION="$((number > 0 ? number : 1))" \
    > build/build.log 2>&1 || { grep -E 'error:' build/build.log | head -n 50; echo "Full log: ios/build/build.log"; exit 1; }

rm -rf build/ipa && mkdir -p build/ipa/Payload
cp -R build/dd/Build/Products/Release-iphoneos/IPTVPlayer.app build/ipa/Payload/
ipa="$(cd "$root" && pwd)/IPTVPlayer-ios.ipa"
rm -f "$ipa"
(cd build/ipa && zip -qry "$ipa" Payload)
say "Done: $ipa"

if $upload; then
    [ -n "${tag:-}" ] || { echo "No release found (is gh logged in? run: gh auth login)"; exit 1; }
    say "Adding it to release $tag"
    (cd "$root" && gh release upload "$tag" "$ipa" --clobber)
fi
echo "Install: open Sideloadly, plug in your iPhone, drop IPTVPlayer-ios.ipa on it, sign in with your Apple ID."
