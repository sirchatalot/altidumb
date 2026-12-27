#!/bin/sh
# Fetches the sample Altium files used by the tests into corpus/ (not committed).
# Each source is pinned to a commit so results are repeatable.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
corpus="$root/corpus"
mkdir -p "$corpus"

# fetch NAME URL COMMIT PATH...
fetch() {
    name=$1 url=$2 commit=$3
    shift 3
    dest="$corpus/$name"
    if [ "$(git -C "$dest" rev-parse HEAD 2>/dev/null || true)" = "$commit" ]; then
        echo "$name: up to date"
        return
    fi
    if [ -e "$dest" ]; then
        echo "$name: $dest exists but is not at $commit; move it away and run again" >&2
        exit 1
    fi
    echo "$name: fetching $commit"
    git init -q "$dest"
    git -C "$dest" remote add origin "$url"
    git -C "$dest" sparse-checkout set "$@"
    git -C "$dest" fetch -q --depth 1 --filter=blob:none origin "$commit"
    git -C "$dest" checkout -q --detach FETCH_HEAD
}

# MIT licensed.
fetch altiumsharp https://github.com/issus/AltiumSharp.git \
    544728d4aad1cc7fc4a484b49e4baeae5622e0b8 \
    TestData src/OriginalCircuit.Altium/Templates

# The tests inherited from altiumrs look for a testdata/ directory.
[ -e "$root/testdata" ] || ln -s corpus/altiumsharp/TestData "$root/testdata"
