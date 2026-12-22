#!/bin/sh
# Builds the node and vflux, and opens its test page at http://127.0.0.1:8150. Options are passed to
# `vflux ui`. Press Ctrl-C to stop.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cargo build --release --quiet --manifest-path "$root/Cargo.toml"
case " $* " in
    *" --vendors "* | *" --at "*) ;;
    *) set -- --vendors "$root/vendors" "$@" ;;
esac
exec "$root/target/release/vflux" ui "$@"
