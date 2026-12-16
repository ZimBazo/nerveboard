#!/usr/bin/env bash
# Run from the repository. Logs stay local and each run gets its own directory.
set -euo pipefail
cd "$(dirname "$0")/.."
rev=$(git rev-parse --short HEAD)
root="$PWD"
export CARGO_TARGET_DIR="$root/target"
export TEST_DATABASE_URL
TEST_DATABASE_URL=$(sed -n 's/^TEST_DATABASE_URL=//p' .env.example)
[[ "$TEST_DATABASE_URL" =~ ^postgres://[^/]+@127\.0\.0\.1:[0-9]+/nerveboard_test$ ]] || exit 2
mkdir -p target/acceptance
out=$(mktemp -d "$root/target/acceptance/$rev.XXXXXX")
echo "$out"
git status --short > "$out/changes.txt"
report="$out/results.md"
printf '# Приёмка на одном Mac\n\nGit `%s` · %s · %s\n\n' "$(git rev-parse HEAD)" "$(date -u +%FT%TZ)" "$(uname -m)" > "$report"
if [[ -s "$out/changes.txt" ]]; then echo 'Проверено рабочее дерево. Изменения перечислены в changes.txt.' >> "$report"; fi
failures=0
check() {
    local name=$1 status=PASS
    shift
    echo "Running $name"
    if ! "$@" > "$out/$name.log" 2>&1; then
        status=FAIL
        failures=$((failures+1))
    fi
    echo "- $status [$name]($name.log)" | tee -a "$report"
    [[ "$status" == PASS ]]
}
package() (
    if [[ -d "target/pilot/$rev/dist" ]]; then
        cd "target/pilot/$rev/dist" || exit 1
        grep -Fx "Git $(git rev-parse HEAD)" BUILD.txt || exit 1
        shasum -a 256 -c SHA256SUMS || exit 1
    else
        # Package a clean snapshot without replacing the developer's .app.
        mkdir "$out/source" || exit 1
        git archive "$rev" | tar xf - -C "$out/source" || exit 1
        cd "$out/source" || exit 1
        CARGO_BUILD_BUILD_DIR="$root/target" bash scripts/package-macos.sh || exit 1
        ditto -c -k --keepParent target/debug/Nervboard.app Nervboard-macos-arm64.zip || exit 1
    fi
    ditto -x -k Nervboard-macos-arm64.zip "$out/verify" || exit 1
    codesign --verify --deep --strict --verbose=2 "$out/verify/Nervboard.app" || exit 1
    lipo -verify_arch arm64 "$out/verify/Nervboard.app/Contents/MacOS/nerveboard-desktop"
)
check package package || :
check database psql -XqAt -d "$TEST_DATABASE_URL" -c 'SELECT current_database(), version()' || :
check workspace bash scripts/check.sh || :
check desktop cargo test --locked -p nerveboard-desktop --features native-tests || :
if check build cargo build --locked -p nerveboard-server -p nerveboard-desktop --features nerveboard-desktop/native-tests; then
    for scenario in scripts/native-*.py; do
        name=$(basename "$scenario" .py)
        check "$name" python3 -u "$scenario" || :
    done
else
    echo 'Сценарии GPUI пропущены из-за ошибки сборки.' >> "$report"
fi
deployment() {
    local reference image
    for reference in 549a41b "$rev"; do
        image="nerveboard-server:$reference"
        if ! docker image inspect "$image" >/dev/null 2>&1; then
            git archive "$reference" Dockerfile .dockerignore Cargo.toml Cargo.lock apps crates |
                docker build --platform linux/arm64 --label "org.opencontainers.image.revision=$(git rev-parse "$reference")" -t "$image" - || return 1
        fi
        docker image inspect "$image" --format '{{.Os}}/{{.Architecture}} {{.Id}}' || return 1
    done
    python3 -u scripts/check-deployment.py nerveboard-server:549a41b "nerveboard-server:$rev"
}
check deployment deployment || :
printf '\nОшибок в этапах — %d. Для физической приёмки см. docs/acceptance-macos.md.\n' "$failures" >> "$report"
echo "$report"
[[ $failures == 0 ]]
