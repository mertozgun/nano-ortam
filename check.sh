#!/bin/sh
set -eu
bin=${BIN:-target/debug/ortam}
base=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
export ORTAM_STORE="$d/store A"
mkdir "$ORTAM_STORE"
cp "$base" "$ORTAM_STORE/debian"
v="$(date +%s)-$$ agent's work"
before_base=$(cksum < "$ORTAM_STORE/debian")
"$bin" debian original -- sh -es -- "$v" <<'GUEST'
echo "$1" > ~/work
sudo cp ~/work /opt/proof
cat /proc/sys/kernel/random/boot_id > ~/boot
GUEST
test -f "$ORTAM_STORE/original"
before=$(cksum < "$ORTAM_STORE/original")
rc=0
"$bin" original fork -- sh -es -- "$v" <<'GUEST' || rc=$?
test "$(cat ~/work)" = "$1"
test "$(cat /opt/proof)" = "$1"
test "$(cat ~/boot)" != "$(cat /proc/sys/kernel/random/boot_id)"
echo fork > ~/work
exit 42
GUEST
test "$rc" = 42
test "$before" = "$(cksum < "$ORTAM_STORE/original")"
test "$before_base" = "$(cksum < "$ORTAM_STORE/debian")"
test "$(find "$ORTAM_STORE" -mindepth 1 -maxdepth 1 | wc -l)" -eq 3
du -h "$ORTAM_STORE"/*
mv "$ORTAM_STORE" "$d/store B"
export ORTAM_STORE="$d/store B"
a=$ORTAM_STORE/original
b=$ORTAM_STORE/fork
qemu-img info --backing-chain "$b"
qemu-img convert -f qcow2 -O qcow2 "$b" "$ORTAM_STORE/full"
qemu-img compare -f qcow2 -F qcow2 "$b" "$ORTAM_STORE/full"
mv "$a" "$d/hidden"
result=$("$bin" full next -- cat work)
test "$result" = fork
mv "$d/hidden" "$a"
if "$bin" original original -- true; then exit 1; fi
echo garbage > "$ORTAM_STORE/bad"
if "$bin" bad no -- true; then exit 1; fi
test ! -e "$ORTAM_STORE/no"
test "$before" = "$(cksum < "$a")"
result=$("$bin" fork reopened -- cat work)
test "$result" = fork
echo PASS
