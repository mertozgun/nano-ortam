#!/bin/sh
set -eu
bin=${BIN:-target/debug/ortam}
base=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
a=$d/original.qcow2
b=$d/fork.qcow2
v=$(date +%s)-$$
"$bin" "$base" "$a" -- sh -ec 'echo "$1" > ~/work; sudo cp ~/work /opt/proof; cat /proc/sys/kernel/random/boot_id > ~/boot' sh "$v"
before=$(cksum < "$a")
"$bin" "$a" "$b" -- sh -ec 'test "$(cat ~/work)" = "$1"; test "$(cat /opt/proof)" = "$1"; test "$(cat ~/boot)" != "$(cat /proc/sys/kernel/random/boot_id)"; echo fork > ~/work; exit 42' sh "$v" || rc=$?
test "${rc:-0}" = 42
test "$before" = "$(cksum < "$a")"
du -h "$base" "$a" "$b"
qemu-img convert -f qcow2 -O qcow2 "$b" "$d/full"
qemu-img compare -f qcow2 -F qcow2 "$b" "$d/full"
mv "$a" "$d/hidden"
"$bin" "$d/full" "$d/next" -- sh -ec 'test "$(cat ~/work)" = fork'
mv "$d/hidden" "$a"
if "$bin" "$a" "$a" -- true; then exit 1; fi
echo garbage > "$d/bad"
if "$bin" "$d/bad" "$d/no" -- true; then exit 1; fi
test ! -e "$d/no"
test "$before" = "$(cksum < "$a")"
echo PASS
