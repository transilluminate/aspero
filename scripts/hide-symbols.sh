#!/usr/bin/env bash
# Leaves only UniFFI's symbols for an app to link to in the macOS static
# library. As cargo makes it, it exports all it's built from, its SQLite
# included, and an app using SQLite itself is given that one, silently,
# in place of the system's.
#
# Usage: scripts/hide-symbols.sh <in.a> <header> <out.a>
#   in.a    for one architecture
#   header  UniFFI's C header: what it declares is kept
#
# The objects are linked into one, whose other symbols are made its own.
# AWS-LC's assembly stays apart: linked in, it would stop the app's linker
# dropping code that isn't used. Its names carry AWS-LC's version
# (`aws_lc_0_47_0_…`), so they're no one else's.
set -euo pipefail
in=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
header=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
out=$(cd "$(dirname "$3")" && pwd)/$(basename "$3")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/objects"
cd "$work/objects"

# Defined for others, of nm's lines: address, type, name.
defined() { nm -gU "$@" 2>/dev/null | awk 'NF == 3 { print $3 }' | sort -u; }

ar x "$in"
# Same-named members would have been written over each other.
[[ $(find . -name '*.o' | wc -l) -eq $(ar t "$in" | grep -c '\.o$') ]] ||
    { echo "hide-symbols: two objects of one name" >&2; exit 1; }
grep -oE '\b(uniffi|ffi)_[a-z0-9_]+' "$header" | sed 's/^/_/' | sort -u >../kept
otool -hv ./*.o | awk '
    /:$/ { name = substr($1, 1, length($1) - 1) }
    /MH_MAGIC/ { print name > (/SUBSECTIONS_VIA_SYMBOLS/ ? "../whole" : "../apart") }'
touch ../apart
# What the assembly calls, of its own and of the rest: none on arm64.
xargs nm -gm <../apart | awk '/\(undefined\)/ { print $3 }' | sort -u >../asked
sort -u ../kept ../asked >../global

macos="${MACOSX_DEPLOYMENT_TARGET:-26.0}"
# Without -S the debug map points dsymutil at the temporary objects we
# delete on exit, even after this library is linked into an app.
ld -r -S -arch "$(lipo -archs "$in")" \
    -platform_version macos "$macos" "$(xcrun --sdk macosx --show-sdk-version)" \
    -exported_symbols_list ../global -filelist ../whole -o ../aspero_ffi.o

# Of the assembly, what the rest calls is kept.
nm -gu ../aspero_ffi.o | awk '{ print $NF }' | sort -u - ../asked >../called
apart=()
while read -r object; do
    defined "$object" | comm -12 - ../called >../its
    if [[ -s ../its ]]; then
        nmedit -s ../its "$object"
        apart+=("$object")
    fi
done <../apart
rm -f "$out"
libtool -static -o "$out" ../aspero_ffi.o ${apart[@]+"${apart[@]}"}

refs=$(nm -ap "$out" | awk '$5 == "OSO" { n++ } END { print n+0 }')
[[ $refs == 0 ]] ||
    { echo "hide-symbols: archive has $refs OSO debug references" >&2; exit 1; }
defined "$out" | grep -v '^_aws_lc_[0-9]' | diff ../kept - >&2 ||
    { echo "hide-symbols: exports aren't the header's (above: < missing, > extra)" >&2; exit 1; }
