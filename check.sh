#!/bin/sh
set -eu
unset ORTAM_CONTROLLER ORTAM_POOL ORTAM_RUNNER ORTAM_FLEET_STORE
bin=${BIN:-target/release/ortam}
image=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
export ORTAM_HOME="$d/home" ORTAM_STORE="$d/store A" ORTAM_KEY_FILE="$d/key"
cleanup() {
  result=$?
  chmod 700 "$d/search" 2>/dev/null || true
  "$bin" delete prep >/dev/null 2>&1 || true
  if [ "$result" -ne 0 ]; then find "$d" -name '*.log' -exec tail -20 {} \; ; fi
  rm -rf "$d"
}
trap cleanup EXIT
mkdir "$ORTAM_STORE"
openssl rand -hex 32 >"$ORTAM_KEY_FILE"
mkdir -p "$d/search/private"
chmod 111 "$d/search"
test ! -r "$d/search"
qemu-img create -f qcow2 "$d/small" 8M
ORTAM_STORE="$d/search/private/store" "$bin" import first "$d/small"
chmod 300 "$d/search"
ORTAM_STORE="$d/search/private/store" "$bin" import second "$d/small"
if ORTAM_STORE="$d/search/new/branch/store" "$bin" import third "$d/small"; then exit 1;fi
test ! -e "$d/search/new/branch/store/env-third"
chmod 700 "$d/search"
ORTAM_STORE="$d/search/new/branch/store" "$bin" import third "$d/small"
before=$(cksum <"$image")
echo garbage >"$d/bad"
if "$bin" import base "$d/bad"; then exit 1; fi
if "$bin" import ../escape "$image"; then exit 1; fi
"$bin" import base "$image"
if "$bin" import base "$image"; then exit 1; fi
openssl rand -hex 32 >"$d/other-key"
if ORTAM_KEY_FILE="$d/other-key" "$bin" import other "$image"; then exit 1; fi
names=$("$bin" ls)
test "$names" = base
test "$before" = "$(cksum <"$image")"
if "$bin" base original -- true; then exit 1; fi
if "$bin" up Mixed; then exit 1; fi
if "$bin" up dev --resumable; then exit 1; fi
if "$bin" up dev --resume base; then exit 1; fi
if "$bin" up dev --from ../escape; then exit 1; fi
if "$bin" run --env build -- true; then exit 1; fi
sessions=$("$bin" ps)
test -z "$sessions"
v="$(date +%s)-$$ agent's work"
code=0
"$bin" run project -- true || code=$?
test "$code" = 125
names=$("$bin" ls)
test "$names" = base
"$bin" save base project
"$bin" run project -- sh -es -- "$v" <<'GUEST'
echo "$1" >work
sudo cp work /opt/proof
cat /proc/sys/kernel/random/boot_id >boot
GUEST
mv "$ORTAM_STORE" "$d/store B"
export ORTAM_STORE="$d/store B" ORTAM_HOME="$d/other"
inspect() {
  "$bin" run project -- sh -es -- "$v" "$1" <<'GUEST'
test "$(cat work)" = "$1"
test "$(cat /opt/proof)" = "$1"
test "$(cat boot)" != "$(cat /proc/sys/kernel/random/boot_id)"
echo rejected >work
cat work
exit "$2"
GUEST
}
for code in 42 255; do
  result=0
  marker=$(inspect "$code") || result=$?
  test "$marker" = rejected
  test "$result" = "$code"
done
test "$(find "$ORTAM_STORE/env-project" -type f | wc -l)" -eq 2
winner=$(python3 - "$bin" "$v" <<'PYTHON'
import subprocess, sys
bin, value = sys.argv[1:]
def start(side):
    return subprocess.Popen([bin, "run", "project", "--", "sh", "-ec",
        'test "$(cat work)" = "$1"; echo "$0" >work; echo "$0"; read proceed',
        side, value], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
left, right = start("left"), start("right")
assert left.stdout.readline() == "left\n"
assert right.stdout.readline() == "right\n"
for p in (left,right):
    p.stdin.write("publish\n")
    p.stdin.close()
codes = [p.wait(timeout=360) for p in (left,right)]
assert sorted(codes) == [0,125], codes
print(["left","right"][codes.index(0)])
PYTHON
)
test "$(find "$ORTAM_STORE/env-project" -type f | wc -l)" -eq 3
test "$("$bin" run project -- cat work)" = "$winner"
names=$("$bin" ls)
test "$names" = "$(printf 'base\nproject')"
id=$("$bin" inspect project | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
mkdir "$d/unmounted"
if ORTAM_STORE="$d/unmounted" "$bin" ls; then exit 1; fi
if ORTAM_STORE="$d/unmounted" "$bin" delete "project@$id"; then exit 1; fi
if "$bin" delete "project@$id" base project; then exit 1; fi
"$bin" inspect "project@$id" >/dev/null
names=$("$bin" ls)
test "$names" = "$(printf 'base\nproject')"

if "$bin" up project --ephemeral; then exit 1; fi
test -z "$(find "$ORTAM_HOME" -name '.vm-*')"
"$bin" delete "project@$id" base
"$bin" delete "project@$id" missing
"$bin" ls >"$d/empty"
test ! -s "$d/empty"
unset ORTAM_STORE ORTAM_KEY_FILE
export ORTAM_HOME="$d/default" AWS_SESSION_TOKEN=dummy
"$bin" import base "$image"
test -f "$ORTAM_HOME/key"
if "$bin" up prep --ephemeral; then exit 1; fi
"$bin" save base prep
"$bin" run prep --internet -- sh -ec 'echo prepared > task; sync'
"$bin" inspect prep | python3 -c 'import json,sys; assert not json.load(sys.stdin)["config"]["internet"]'
"$bin" save prep tools
"$bin" delete prep
if "$bin" inspect prep; then exit 1; fi
find "$ORTAM_HOME/store" -type f | sort >"$d/files"
"$bin" run tools --discard -- sh -ec 'test "$(cat task)" = prepared;echo discarded > task;sync'
find "$ORTAM_HOME/store" -type f | sort | cmp "$d/files" -
"$bin" fork tools prep
test "$("$bin" read prep task)" = prepared
"$bin" delete prep
if "$bin" inspect prep; then exit 1; fi
test -z "$(find "$ORTAM_HOME" -name '.vm-*')"
mv "$ORTAM_HOME/key" "$d/missing"
if "$bin" import second "$image"; then exit 1; fi
test ! -e "$ORTAM_HOME/key"
echo PASS
