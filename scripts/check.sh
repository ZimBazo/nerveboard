#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
: "${TEST_DATABASE_URL:?Set TEST_DATABASE_URL to a PostgreSQL test database}"

cargo fmt --all --check
cargo build --locked -p nerveboard-server
cargo test --locked --workspace --exclude nerveboard-desktop
cargo test --locked -p nerveboard-server --test space_transfer -- --ignored
cargo test --locked -p nerveboard-e2e -- --ignored
