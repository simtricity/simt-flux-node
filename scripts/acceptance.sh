#!/bin/sh
# Runs every acceptance test at once, each against its own fluxnode with virtual hardware: all of them on
# the device of the worked examples, then on each of the other supplied devices those that apply to it.
# Takes about a minute. Reports are kept in target/acceptance.
#
#   ./scripts/acceptance.sh [T-nn...]                    only these tests
#   FLUXNODE_HARDWARE=my-device ./scripts/acceptance.sh       only this device, from vendors/my-device.toml
#   FLUXNODE_BIN=<folder> ./scripts/acceptance.sh             programs that are already built, not new ones
set -eu
cd "$(dirname "$0")/.."
bin=${FLUXNODE_BIN:-target/release}
[ -n "${FLUXNODE_BIN:-}" ] || cargo build --release --quiet
out=target/acceptance
rm -rf "$out"
mkdir -p "$out"
daemons=""
trap 'kill $daemons 2>/dev/null || true' EXIT INT TERM

port=${FLUXNODE_TEST_PORT:-15020}
devices=${FLUXNODE_HARDWARE:-example dc-188-280 ac-215-100}
tests=${*:-T-01 T-02 T-03 T-04 T-05 T-06 T-07 T-08 T-09 T-10 T-11 T-12 T-14 T-15 T-16 T-18 T-20 T-21 T-22 T-23 T-24 T-26}
clients=""
for u in $devices; do
    "$bin/vflux" settings --hardware "$u" --vendors vendors --config config/test.toml > "$out/$u.toml"
    for t in $tests; do
        d="$out/$u/$t"
        mkdir -p "$d"
        sed "s/^port = .*/port = $port/" "$out/$u.toml" > "$d/fluxnode.toml"
        "$bin/fluxnode" --config "$d/fluxnode.toml" 2> "$d/fluxnode.log" &
        daemons="$daemons $!"
        ( sleep 1; "$bin/vflux" --at "127.0.0.1:$port" test --only "$t" \
            > "$d/report.txt" 2>&1 ) &
        clients="$clients $!"
        port=$((port + 1))
    done
done

for c in $clients; do wait "$c" || true; done
failed=0
for u in $devices; do
    echo "$u"
    for t in $tests; do
        r="$out/$u/$t/report.txt"
        grep -E "^(PASS|FAIL|SKIP)" "$r" || { echo "FAIL  $t  did not run:"; cat "$r"; }
        grep -qE "^(PASS|SKIP)" "$r" || failed=$((failed + 1))
    done
    echo
done
if [ "$failed" -gt 0 ]; then echo "$failed failed"; exit 1; fi
echo "none failed. A skipped test does not apply to that device, and says why."
