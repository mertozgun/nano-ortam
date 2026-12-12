#!/bin/sh
set -eu
bin=${BIN:-target/release/ortam}
image=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
export ORTAM_HOME="$d/a" ORTAM_STORE="$d/store" ORTAM_KEY_FILE="$d/key"
cleanup() {
  result=$?
  for home in "$d/a" "$d/b"; do
    ORTAM_HOME=$home "$bin" stop dev >/dev/null 2>&1 || true
  done
  if [ "$result" -ne 0 ]; then find "$d" -name '*.log' -exec tail -20 {} \; ; fi
  rm -rf "$d"
}
trap cleanup EXIT
mkdir "$ORTAM_STORE"
openssl rand -hex 32 >"$ORTAM_KEY_FILE"
"$bin" import base "$image"
"$bin" up dev --from base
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
"$bin" save dev point
"$bin" saves | grep -Fx point
if "$bin" save dev point; then exit 1; fi
"$bin" exec dev -- sh -c 'echo later > note'
"$bin" stop dev final
export ORTAM_HOME="$d/b"
"$bin" up dev --from point
"$bin" exec dev -- sh -es <<'GUEST'
test "$(cat note)" = changed
test "$(cat /opt/proof)" = original
test "$(cat boot)" != "$(cat /proc/sys/kernel/random/boot_id)"
GUEST
"$bin" stop dev fork
"$bin" up dev --from final
result=$("$bin" exec dev -- cat note)
test "$result" = later
"$bin" stop dev
echo PASS
