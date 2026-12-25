#!/usr/bin/env bash
set -euo pipefail

profile=debug
identity=()
build=()
for arg in "$@"; do
    case "$arg" in
        --release) profile=release; build+=(--release) ;;
        --test-identity) identity=(--test-identity) ;;
        --help|-h) echo "Usage: $0 [--release] [--test-identity]"; exit 0 ;;
        *) echo "Usage: $0 [--release] [--test-identity]" >&2; exit 2 ;;
    esac
done
if [[ $(uname -s) != Darwin ]]; then
    echo "Packaging Nervboard.app requires macOS." >&2
    exit 1
fi

cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
binary="$CARGO_TARGET_DIR/$profile/nerveboard-desktop"
out="$CARGO_TARGET_DIR/$profile"
if [[ ${#identity[@]} -gt 0 ]]; then
    features=isolated-test-identity
    if [[ $profile == debug ]]; then features+=,native-tests; fi
    build+=(--features "$features")
    out="$CARGO_TARGET_DIR/native-test/$profile"
fi
# Guard empty arrays for macOS /bin/bash 3.2 with nounset enabled.
cargo build --locked -p nerveboard-desktop ${build[@]+"${build[@]}"}
python3 -B scripts/native_identity.py verify ${identity[@]+"${identity[@]}"} --binary "$binary"
app_name=$(python3 -B scripts/native_identity.py name ${identity[@]+"${identity[@]}"})
mkdir -p "$out"

# Cargo package IDs end in #name@version or #version. macOS expects numeric components.
pkgid=$(cargo pkgid --locked -p nerveboard-desktop)
version=${pkgid##*[@#]}
version=${version%%[-+]*}

work=$(mktemp -d "$out/.nervboard.XXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/$app_name.app"
contents="$app/Contents"
iconset="$work/Nervboard.iconset"
mkdir -p "$contents/MacOS" "$contents/Resources" "$iconset"
install -m 755 "$binary" "$contents/MacOS/"
python3 -B scripts/native_identity.py plist ${identity[@]+"${identity[@]}"} --version "$version" > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"

for size in 16 32 128 256 512; do
    base="$iconset/icon_${size}x${size}"
    sips -s format png -Z "$size" packaging/macos/Nervboard.svg --out "$base.png" >/dev/null
    sips -s format png -Z "$((size * 2))" packaging/macos/Nervboard.svg --out "$base@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$contents/Resources/Nervboard.icns"

codesign --force --sign - "$app"
codesign --verify --strict "$app"
rm -rf "$out/$app_name.app"
mv "$app" "$out/"
printf '%s\n' "$out/$app_name.app"
