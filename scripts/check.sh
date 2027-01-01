#!/bin/sh
# Checks the project the way CI does.
#
#   scripts/check.sh         everything (uses cargo-nextest when installed)
#   scripts/check.sh quick   format, lint, types and the fast tests
#   scripts/check.sh fmt     formats our own crates, and nothing else
set -eu
cd "$(dirname "$0")/.."

# Not the vendored crates/altium, which keeps the format of its authors.
own="-p engine -p altium-io -p scene -p altidumb"
use_nextest=0
if command -v cargo-nextest >/dev/null 2>&1; then
    use_nextest=1
fi

step() {
    printf '\n== %s\n' "$*"
    "$@"
}

run_tests() {
    if [ "$use_nextest" = 1 ]; then
        step cargo nextest run --cargo-quiet --status-level fail --no-fail-fast "$@"
    else
        step cargo test -q --no-fail-fast "$@"
    fi
}

if [ "${1:-}" = fmt ]; then
    step cargo fmt $own
    exit
fi
if [ ! -d corpus ]; then
    echo "The tests need sample files: run scripts/fetch-corpus.sh" >&2
    exit 1
fi

# The app doesn't compile without the interface.
[ -d ui/dist ] || step npm run build --silent
step cargo fmt $own --check
step npx tsc --noEmit
step npm test --silent
# The vendored crate has warnings of its own, which are not ours to fix.
step cargo clippy -q $own --no-deps --all-targets -- -D warnings

if [ "${1:-}" = quick ]; then
    run_tests -p altium-io -p scene -p altidumb
    run_tests -p engine --lib --test samples --test nets --test check \
        --test cross_probe --test copper --test drc --test pour --test sync \
        --test rule_guard --test board_safety
    echo
    echo "Quick checks passed."
    exit
fi

# In CI, or whenever the vendored altium crate changed, test all of its optional features too.
if [ -n "${CI:-}" ] || ! git diff --quiet origin/main -- crates/altium crates/altium-derive 2>/dev/null; then
    run_tests -p altium --all-features
    if [ "$use_nextest" = 1 ]; then
        step cargo test -q --doc -p altium --all-features
    fi
fi

# Build first with plain cargo test so build time doesn't look like a slow test; nextest already separates them.
if [ "$use_nextest" = 0 ]; then
    step cargo test -q --workspace --no-run
fi
# All of them, so that one run shows everything that is wrong.
run_tests --workspace
if [ "$use_nextest" = 1 ]; then
    step cargo test -q --doc --workspace
fi
echo
echo "All checks passed."
