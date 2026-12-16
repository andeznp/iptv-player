#!/usr/bin/env bash
# Builds the shared Rust core for iPhone (and the simulator), packs it as
# IptvMobileFFI.xcframework and generates its Swift bindings. Runs on a Mac.
#   rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
# Usage: build-rust.sh [release|debug]   (default: release)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/.."
profile="${1:-release}"
flag=()
[ "$profile" = release ] && flag=(--release)
# Same as the app's deployment target.
export IPHONEOS_DEPLOYMENT_TARGET=17.0

cd "$root"
# Phone, and the simulator on Apple Silicon and Intel Macs.
targets=(aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios)
for t in "${targets[@]}"; do
    cargo build -p iptv-mobile --lib --target "$t" ${flag[@]+"${flag[@]}"} --locked
done

# Bindings come from a host build (the generator reads its metadata).
cargo build -p iptv-mobile --lib --locked
lib="$root/target/debug/libiptv_mobile.dylib"
[ -f "$lib" ] || lib="$root/target/debug/libiptv_mobile.so"
gen="$here/build/uniffi"
rm -rf "$gen"
cargo run -q -p iptv-mobile --features bindgen --bin uniffi-bindgen --locked -- \
    generate --library "$lib" --language swift --out-dir "$gen" --no-format

# The app compiles the Swift file; the C header and module map go in the framework.
mkdir -p "$here/generated"
cp "$gen/iptv_mobile.swift" "$here/generated/"
headers="$here/build/headers"
rm -rf "$headers"
mkdir -p "$headers"
cp "$gen/iptv_mobileFFI.h" "$headers/"
cp "$gen/iptv_mobileFFI.modulemap" "$headers/module.modulemap"

# One simulator library for both kinds of Mac.
sim="$here/build/sim"
mkdir -p "$sim"
lipo -create \
    "$root/target/aarch64-apple-ios-sim/$profile/libiptv_mobile.a" \
    "$root/target/x86_64-apple-ios/$profile/libiptv_mobile.a" \
    -output "$sim/libiptv_mobile.a"

out="$here/build/IptvMobileFFI.xcframework"
rm -rf "$out"
xcodebuild -create-xcframework \
    -library "$root/target/aarch64-apple-ios/$profile/libiptv_mobile.a" -headers "$headers" \
    -library "$sim/libiptv_mobile.a" -headers "$headers" \
    -output "$out"
echo "Built $out"
