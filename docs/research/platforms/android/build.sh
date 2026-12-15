#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
: "${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK directory}"
: "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to the NDK directory}"
case $(uname -s) in
    Darwin) host=darwin-x86_64 ;;
    Linux) host=linux-x86_64 ;;
    *) echo 'Use a macOS or Linux host' >&2; exit 1 ;;
esac
tools="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host/bin"
export CC_aarch64_linux_android="$tools/aarch64-linux-android28-clang"
export CXX_aarch64_linux_android="$tools/aarch64-linux-android28-clang++"
export AR_aarch64_linux_android="$tools/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS='-C link-arg=-Wl,-z,max-page-size=16384'
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$here/target}"
cargo build --locked --manifest-path "$here/Cargo.toml" --target aarch64-linux-android

out="$(cd "$CARGO_TARGET_DIR" && pwd)/apk"
lib=libnervboard_android_probe.so
mkdir -p "$out/jniLibs/arm64-v8a"
"$tools/llvm-strip" --strip-unneeded -o "$out/jniLibs/arm64-v8a/$lib" \
    "$CARGO_TARGET_DIR/aarch64-linux-android/debug/$lib"

# Сюда же Gradle положит временный ключ отладочной подписи.
export ANDROID_USER_HOME="$out/android-home"
"${GRADLE:-gradle}" --no-daemon -p "$here" --project-cache-dir "$out/gradle-cache" \
    -PprobeOutput="$out" assembleDebug
apk="$out/build/outputs/apk/debug/nervboard-probe-debug.apk"
"$ANDROID_HOME/build-tools/36.0.0/zipalign" -c -P 16 4 "$apk"
"$ANDROID_HOME/build-tools/36.0.0/apksigner" verify "$apk"
printf '%s\n' "$apk"
