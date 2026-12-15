#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$here/target}"
target=wasm32-unknown-unknown
out="$CARGO_TARGET_DIR/web"
cargo build --release --locked --manifest-path "$here/Cargo.toml" --target "$target" --bin nervboard-ui-probe
wasm-bindgen --target web --out-dir "$out" --out-name editor \
    "$CARGO_TARGET_DIR/$target/release/nervboard-ui-probe.wasm"

# Отдельная страница запускает те же проверки CRDT, что и нативный пример.
cargo build --release --locked --manifest-path "$here/../collab/Cargo.toml" --target "$target"
wasm-bindgen --target web --out-dir "$out" --out-name collab \
    "$CARGO_TARGET_DIR/$target/release/nervboard-collab-probe.wasm"
cp "$here/index.html" "$here/model.html" "$out/"
printf '%s\n' "$out"
