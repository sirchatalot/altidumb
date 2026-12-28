#!/bin/sh
# Checks the project the way CI does.
#
#   scripts/check.sh         everything, about four minutes once built
#   scripts/check.sh quick   format, lint, types and the fast tests
#   scripts/check.sh fmt     formats our own crates, and nothing else
set -eu
cd "$(dirname "$0")/.."

# Not the vendored crates/altium, which keeps the format of its authors.
own="-p engine -p altium-io -p scene -p altidumb"

step() {
    printf '\n== %s\n' "$*"
    "$@"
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
# Building first, so that the time for that doesn't look like a slow test.
step cargo test -q --workspace --no-run
if [ "${1:-}" = quick ]; then
    step cargo test -q -p altium-io -p scene
    step cargo test -q -p engine --lib --test samples --test nets --test check \
        --test cross_probe --test copper --test drc --test pour --test sync
    exit
fi
step cargo test -q -p altium --all-features
# All of them, so that one run shows everything that is wrong.
step cargo test -q --workspace --no-fail-fast
echo
echo "All checks passed."
