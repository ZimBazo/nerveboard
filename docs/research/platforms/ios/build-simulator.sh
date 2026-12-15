#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$here/../target}"
export IPHONEOS_DEPLOYMENT_TARGET=15.0
target=aarch64-apple-ios-sim
cargo build --locked --manifest-path "$here/../Cargo.toml" --target "$target" --bin nervboard-ui-probe

app="$CARGO_TARGET_DIR/$target/debug/Nervboard.app"
mkdir -p "$app"
cp "$CARGO_TARGET_DIR/$target/debug/nervboard-ui-probe" "$app/"
cp "$here/Info.plist" "$app/"
plutil -lint "$app/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
printf '%s\n' "$app"
