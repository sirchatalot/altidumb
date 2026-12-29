#!/usr/bin/env bash
# Adds files to a release on GitHub, which is made if there is none yet. Systems publish on their own and in any
# order, so the checksums and the notes always follow from what is there.
#
#   scripts/publish.sh v0.1.0 FILE...
set -euo pipefail
cd "$(dirname "$0")/.."
tag=$1
shift
notes=docs/releases/$tag.md
[ -f "$notes" ] || { echo "$notes is missing"; exit 1; }

# Another system may be faster, and then it is there.
gh release view "$tag" > /dev/null 2>&1 ||
    gh release create "$tag" --verify-tag --prerelease --title "Altidumb ${tag#v}" --notes-file "$notes" ||
    gh release view "$tag" > /dev/null
gh release upload "$tag" "$@" --clobber

# Until nothing was added by another system meanwhile.
sums() {
    gh release view "$tag" --json assets --jq \
        '.assets | sort_by(.name)[] | select(.name != "SHA256SUMS.txt") | "\(.digest | ltrimstr("sha256:"))  \(.name)"'
}
work=$(mktemp -d)
for _ in 1 2 3 4 5; do
    sums > "$work/SHA256SUMS.txt"
    gh release upload "$tag" "$work/SHA256SUMS.txt" --clobber
    sleep 10
    sums | cmp -s - "$work/SHA256SUMS.txt" && break
done
cat "$work/SHA256SUMS.txt"

# Says which systems are still missing.
missing=
grep -q macos "$work/SHA256SUMS.txt" || missing="$missing macOS"
grep -q windows "$work/SHA256SUMS.txt" || missing="$missing Windows"
grep -q linux "$work/SHA256SUMS.txt" || missing="$missing Linux"
{
    if [ -n "$missing" ]; then
        list=$(echo $missing | sed 's/ / and /g')
        echo "> **The version for $list isn't here yet.** It is still being built, and will be added to this page."
        echo
    fi
    cat "$notes"
} > "$work/notes.md"
gh release edit "$tag" --notes-file "$work/notes.md" > /dev/null
