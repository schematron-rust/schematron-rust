#!/bin/sh
# Saxon-HE is a test oracle only. Fetch the two jars into a dedicated directory.
set -eu
target=${1:?"usage: fetch-saxon.sh <directory>"}
mkdir -p "$target"
cd "$target"
fetch() {
    file=${1##*/}
    curl -fsSL "https://repo.maven.apache.org/maven2/$1" -o "$file"
    printf '%s  %s\n' "$2" "$file" | shasum -a 256 -c -
}
fetch net/sf/saxon/Saxon-HE/12.7/Saxon-HE-12.7.jar \
    c607e8b395d4ee237495ad163183971ca3453d491534c847ebb55e0462772086
fetch org/xmlresolver/xmlresolver/5.3.3/xmlresolver-5.3.3.jar \
    1fe4d5b92f708dcdb82dbce12919e0171e6b5ca62c6dca6220483625098feb5f
