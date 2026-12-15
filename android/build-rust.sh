#!/usr/bin/env bash
# Builds the shared Rust core for Android and generates its Kotlin bindings.
# Needs: Rust with the Android targets, cargo-ndk, and the Android NDK
# (ANDROID_NDK_HOME, or the newest NDK under ANDROID_HOME/ndk).
#   rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
#   cargo install cargo-ndk
# Usage: build-rust.sh [debug|release] [ABI...]   (default: release, all ABIs)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/.."
profile="${1:-release}"
shift || true
abis=("$@")
[ ${#abis[@]} -eq 0 ] && abis=(arm64-v8a armeabi-v7a x86_64)

if [ -z "${ANDROID_NDK_HOME:-}" ] && [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME/ndk" ]; then
    ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$(ls "$ANDROID_HOME/ndk" | sort -V | tail -1)"
    export ANDROID_NDK_HOME
fi

targets=()
for a in "${abis[@]}"; do targets+=(-t "$a"); done
flag=()
[ "$profile" = release ] && flag=(--release)

cd "$root"
# minSdk of the app (Android 7.0).
cargo ndk "${targets[@]}" -P 24 -o "$here/app/src/main/jniLibs" build -p iptv-mobile "${flag[@]}" --locked

# Bindings come from a host build: the Android release library is stripped
# of the metadata the generator reads.
cargo build -p iptv-mobile --locked
lib="$root/target/debug/libiptv_mobile.so"
[ -f "$lib" ] || lib="$root/target/debug/libiptv_mobile.dylib"
out="$here/app/build/generated/uniffi"
rm -rf "$out"
cargo run -q -p iptv-mobile --features bindgen --bin uniffi-bindgen --locked -- \
    generate --library "$lib" --language kotlin --out-dir "$out" --no-format
