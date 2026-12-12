#!/bin/sh
set -eu
bin=${BIN:-target/release/ortam}
image=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
export ORTAM_HOME="$d/a" ORTAM_STORE="$d/store" ORTAM_KEY_FILE="$d/key"
cleanup() {
  result=$?
  for home in "$d/a" "$d/b"; do
    ORTAM_HOME=$home "$bin" stop build >/dev/null 2>&1 || true
    ORTAM_HOME=$home "$bin" stop dev >/dev/null 2>&1 || true
  done
  if [ "$result" -ne 0 ]; then find "$d" -name '*.log' -exec tail -20 {} \; ; fi
  rm -rf "$d"
}
trap cleanup EXIT
mkdir "$ORTAM_STORE"
openssl rand -hex 32 >"$ORTAM_KEY_FILE"
"$bin" import base "$image"
ORTAM_AUTOSAVE_SECS=4 "$bin" up dev --from base
"$bin" ps | grep -E '^dev[[:space:]]1024[[:space:]]2[[:space:]]base[[:space:]]running$'
if [ -c /dev/kvm ] && [ "$(uname -s)" = Linux ]; then
  "$bin" exec dev -- sh -ec 'test -d /sys/bus/virtio/drivers/virtio_balloon/virtio*'
fi
mkdir "$d/boot"
kernel=$("$bin" exec dev -- uname -r)
for f in vmlinuz initrd.img; do
  "$bin" exec dev -- sudo cat "/boot/$f-$kernel" >"$d/boot/$f"
  test -s "$d/boot/$f"
done
"$bin" exec dev -- sh -es <<'GUEST'
echo original > note
sudo cp note /opt/proof
cat /proc/sys/kernel/random/boot_id >boot
GUEST
"$bin" exec dev -- sh -c 'sleep 5; cat note' > "$d/live" &
job=$!
"$bin" ssh dev -- sh -c 'echo changed > note'
wait "$job"
test "$(cat "$d/live")" = changed
for i in $(seq 1 30); do
  if "$bin" saves | grep -E '^dev-[0-9]+-[0-9a-f]+$'; then break; fi
  test "$i" -lt 30
  sleep 1
done
"$bin" save dev point
"$bin" saves | grep -Fx point
if "$bin" save dev point; then exit 1; fi
if "$bin" stop dev point; then exit 1; fi
"$bin" exec dev -- sh -c 'echo later > note'
"$bin" stop dev final
export ORTAM_HOME="$d/b"
find "$ORTAM_STORE" -type f | sort >"$d/before"
printf 'agent\000input\n' >"$d/input"
"$bin" run --from point --boot "$d/boot" -- python3 -c '
import pathlib, sys
note = pathlib.Path("note")
assert note.read_text().strip() == "changed"
note.write_text("left")
sys.stdout.buffer.write(sys.stdin.buffer.read())
' <"$d/input" >"$d/output" &
left=$!
"$bin" run --from point -- sh -es -- "agent's result" 2>"$d/error" <<'GUEST' &
test "$(cat note)" = changed
echo right > note
printf "%s\n" "$1" >&2
exit 42
GUEST
right=$!
a=0
b=0
wait "$left" || a=$?
wait "$right" || b=$?
cat "$d/error" >&2
test "$a" = 0 && test "$b" = 42 || exit 1
cmp "$d/input" "$d/output"
grep -Fq "agent's result" "$d/error"
test -z "$("$bin" ps)"
code=0
"$bin" run --from missing -- true || code=$?
test "$code" = 125
test -z "$(find "$ORTAM_HOME" -maxdepth 1 -name '.vm-*' -print)"
find "$ORTAM_STORE" -type f | sort | cmp "$d/before" -
"$bin" up dev --from point 2>"$d/historical"
grep -q detached "$d/historical"
"$bin" exec dev -- sh -es <<'GUEST'
test "$(cat note)" = changed
test "$(cat /opt/proof)" = original
test "$(cat boot)" != "$(cat /proc/sys/kernel/random/boot_id)"
GUEST
"$bin" stop dev fork 2>"$d/historical"
grep -q detached "$d/historical"
"$bin" up dev
test "$("$bin" exec dev -- cat note)" = later
"$bin" stop dev
"$bin" up dev --from final --boot "$d/boot"
result=$("$bin" exec dev -- cat note)
test "$result" = later
"$bin" stop dev
"$bin" run --env build --from point -- sh -ec 'test "$(cat note)" = changed; echo one > note'
if "$bin" run --env build --from point -- true; then exit 1; fi
code=0
ORTAM_HOME="$d/a" "$bin" run --env build -- sh -ec 'test "$(cat note)" = one; echo bad > note; exit 42' || code=$?
test "$code" = 42
ORTAM_HOME="$d/a" "$bin" run --env build -- sh -ec 'test "$(cat note)" = one; echo two > note'
test "$(find "$ORTAM_STORE/env-build" -type f | wc -l)" -eq 2
"$bin" up build
test "$("$bin" exec build -- cat note)" = two
python3 - "$bin" <<'PYTHON'
import os, pty, subprocess, sys
master, slave = pty.openpty()
for command, expected in [('ssh', 0), ('exec', 1)]:
    result = subprocess.run([sys.argv[1], command, 'build', '--', 'test', '-t', '0'], stdin=slave, timeout=30)
    assert result.returncode == expected
os.close(slave)
os.close(master)
PYTHON
code=0
"$bin" exec build -- sh -ec 'echo partial > note; exit 42' || code=$?
test "$code" = 42
test "$("$bin" exec build -- cat note)" = partial
test "$(find "$ORTAM_STORE/env-build" -type f | wc -l)" -eq 2
"$bin" stop build
ORTAM_HOME="$d/a" "$bin" run --env build -- sh -ec 'test "$(cat note)" = partial'
for home in "$d/a" "$d/b"; do
  test -z "$(ORTAM_HOME="$home" "$bin" ps)"
  test -z "$(find "$home" -name '.vm-*' -print)"
done
echo PASS
