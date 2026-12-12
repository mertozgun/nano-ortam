#!/bin/sh
set -eu
bin=${BIN:-target/debug/ortam}
base=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
cleanup() {
  if [ "$?" -ne 0 ]; then
    find "$d" -name boot.log -exec tail -20 {} \;
  fi
  rm -rf "$d"
}
trap cleanup EXIT
mkdir "$d/compute"
export TMPDIR="$d/compute"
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
test -z "$(find "$TMPDIR" -mindepth 1 -print -quit)"
test -z "$(find "$ORTAM_STORE/original" ! -perm 400 -print)"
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
if "$bin" original original -- true 2>"$d/error"; then exit 1; fi
grep -F 'output exists' "$d/error"
echo garbage > "$ORTAM_STORE/bad"
if "$bin" bad no -- true 2>"$d/error"; then exit 1; fi
grep -F 'qemu-img' "$d/error"
test ! -e "$ORTAM_STORE/no"
test "$before" = "$(cksum < "$a")"
result=$("$bin" fork reopened -- cat work)
test "$result" = fork
if "$bin" original ../escape -- true 2>"$d/error"; then exit 1; fi
grep -F 'expected a disk name' "$d/error"
test ! -e "$d/escape"
"$bin" original race -- sh -es >"$d/left" <<'GUEST' &
echo left > winner
cat winner
GUEST
left=$!
"$bin" original race -- sh -es >"$d/right" <<'GUEST' &
echo right > winner
cat winner
GUEST
right=$!
a_rc=0
b_rc=0
wait "$left" || a_rc=$?
wait "$right" || b_rc=$?
test "$(cat "$d/left")" = left
test "$(cat "$d/right")" = right
case "$a_rc:$b_rc" in
  0:1) winner=left ;;
  1:0) winner=right ;;
  *) exit 1 ;;
esac
test -n "$(find "$TMPDIR" -name disk -print -quit)"
test -z "$(find "$TMPDIR" -name 'ortam-*' ! -perm 700 -print)"
result=$("$bin" race confirmed -- cat winner)
test "$result" = "$winner"
test "$before" = "$(cksum < "$a")"
"$bin" original closed -- true 2>&1 | sed -n '/^Ready$/q'
test -f "$ORTAM_STORE/closed"
if "$bin" original unknown -- sh -c 'exit 255' 2>"$d/error"; then exit 1; fi
grep -F 'SSH failed or command exited 255' "$d/error"
test ! -e "$ORTAM_STORE/unknown"
echo PASS
