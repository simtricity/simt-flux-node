#!/bin/sh
# Makes a download from programs that are already built: ./scripts/package.sh <rust target> <name>
# for example ./scripts/package.sh aarch64-apple-darwin mac-apple. It is written to target/packages.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
built="target/$1/release"
name="fluxnode-$version-$2"
out="target/packages/$name"
rm -rf "$out"
mkdir -p "$out"
exe=""
case "$1" in *windows*) exe=.exe ;; esac
cp "$built/fluxnode$exe" "$built/vflux$exe" "$out/"
cp -R README.md AGENTS.md LICENSE THIRD-PARTY.md LICENCES-RUST.txt docs "$out/"
mkdir "$out/config" "$out/vendors" "$out/licences"
cp config/example.toml config/test.toml "$out/config/"
cp vendors/*.toml "$out/vendors/"
cp crates/vflux/ui/third-party/OFL-*.txt "$out/licences/"
# The programs contain Rust's standard library, so its notices go with them.
library=$(find "$(rustc --print sysroot)/share/doc" -name COPYRIGHT-library.html | head -1)
[ -n "$library" ] || { echo "this copy of Rust has no COPYRIGHT-library.html" >&2; exit 1; }
cp "$library" "$out/licences/RUST-STANDARD-LIBRARY.html"
cd target/packages
rm -f "$name.zip" "$name.tar.gz"
case "$1" in
    *windows*) 7z a -bso0 "$name.zip" "$name" ;;
    *darwin*) zip -qr "$name.zip" "$name" ;;
    *) tar -czf "$name.tar.gz" "$name" ;;
esac
ls -l "$name".*
