#!/bin/sh
# Fetches the ISO Schematron reference implementation, for differential
# testing against it.
#
# The stylesheets are third-party and are deliberately NOT vendored into this
# repository: they carry their own licence and their own release cadence, and
# a copy here would rot. Fetch them into a directory of your choosing and
# point SCHEMATRON_SKELETON at it:
#
#   sh tests/differential/fetch-skeleton.sh /tmp/skeleton
#   SCHEMATRON_SKELETON=/tmp/skeleton cargo test --test main differential -- --ignored
#
# Requires curl and xsltproc.
set -eu

target="${1:-}"
if [ -z "$target" ]; then
    echo "usage: $0 <directory>" >&2
    exit 2
fi
mkdir -p "$target"

# Pinned, so a change upstream cannot change what the tests compare against.
# To move it, fetch the new commit, rerun the differential tests and update
# the known-divergence lists in tests/differential.rs in the same change.
commit="77dcd36c53d12ed786c144ece3b2af7694abdc56"
base="https://raw.githubusercontent.com/Schematron/schematron/$commit/trunk/schematron/code"
for file in \
    iso_dsdl_include.xsl \
    iso_abstract_expand.xsl \
    iso_svrl_for_xslt1.xsl \
    iso_schematron_skeleton_for_xslt1.xsl
do
    printf '%-42s' "$file"
    curl -sfL "$base/$file" -o "$target/$file"
    echo "ok"
done

echo
echo "Now run:"
echo "  SCHEMATRON_SKELETON=$target cargo test --test main differential -- --ignored"
