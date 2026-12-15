#!/usr/bin/env bash
set -euo pipefail

case "$#:${1-}" in
    0:) profile=debug ;;
    1:--release) profile=release ;;
    1:--help|1:-h) echo "Usage: $0 [--release]"; exit 0 ;;
    *) echo "Usage: $0 [--release]" >&2; exit 2 ;;
esac
if [[ $(uname -s) != Darwin ]]; then
    echo "Packaging Nervboard.app requires macOS." >&2
    exit 1
fi

cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
out="$CARGO_TARGET_DIR/$profile"
cargo build --locked -p nerveboard-desktop "$@"

# Cargo package IDs end in #name@version or #version. macOS expects numeric components.
pkgid=$(cargo pkgid --locked -p nerveboard-desktop)
version=${pkgid##*[@#]}
version=${version%%[-+]*}

work=$(mktemp -d "$out/.nervboard.XXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/Nervboard.app"
contents="$app/Contents"
iconset="$work/Nervboard.iconset"
mkdir -p "$contents/MacOS" "$contents/Resources" "$iconset"
install -m 755 "$out/nerveboard-desktop" "$contents/MacOS/"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"

for size in 16 32 128 256 512; do
    base="$iconset/icon_${size}x${size}"
    sips -s format png -Z "$size" packaging/macos/Nervboard.svg --out "$base.png" >/dev/null
    sips -s format png -Z "$((size * 2))" packaging/macos/Nervboard.svg --out "$base@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$contents/Resources/Nervboard.icns"

codesign --force --sign - "$app"
codesign --verify --strict "$app"
rm -rf "$out/Nervboard.app"
mv "$app" "$out/"
printf '%s\n' "$out/Nervboard.app"
