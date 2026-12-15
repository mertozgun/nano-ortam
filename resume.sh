#!/bin/sh
finish() {
  chmod 700 "$d/store/env-dev" "$d/store/blocks" 2>/dev/null || true
  for h in h race rival host4 host5; do
    chmod 700 "$d/$h" "$d/$h/pending" 2>/dev/null || true
    retire "$h" store || return 1
  done
  retire recovery isolate && retire clean compact
}
. "$(dirname "$0")/testlib.sh"
export ORTAM_HOME="$d/h" ORTAM_STORE="$d/store"
"$bin" server import base "$image"
"$bin" up dev
if [ -c /dev/kvm ]; then
  "$bin" exec dev -- sh -ec 'test -d /sys/bus/virtio/drivers/virtio_balloon/virtio*'
else
  "$bin" exec dev -- sh -ec 'test ! -d /sys/bus/virtio/drivers/virtio_balloon/virtio*'
fi
start_proof() {
  "$bin" exec "$1" -- sh -es <<'GUEST'
cat /proc/sys/kernel/random/boot_id > before
sudo systemd-run --quiet --unit=proof python3 -c 'import os,socket,hashlib
s=socket.socket()
s.bind(("127.0.0.1",4242))
s.listen()
n=os.urandom(16).hex()
data=os.urandom(160<<20)
i=0
while True:
 c,_=s.accept()
 i+=1
 c.sendall(f"{os.getpid()} {n} {hashlib.sha256(data).hexdigest()} {i}".encode())
 c.close()'
GUEST
}
ask() {
  "$bin" exec "${1:-dev}" -- python3 -c 'import socket; print(socket.create_connection(("127.0.0.1",4242)).makefile().read())'
}
proof() {
  start_proof "$1"
  for i in $(seq 1 10); do
    if first=$(ask "$1"); then break; fi
    test "$i" -lt 10
    sleep 1
  done
  test "${first##* }" = 1
}
proof dev
if "$bin" fork dev </dev/null 2>"$d/usage"; then exit 1; fi
grep -q 'fork NAME' "$d/usage"
if "$bin" fork dev one one; then exit 1; fi
if "$bin" fork dev dev; then exit 1; fi
"$bin" exec dev -- sh -c 'echo start > branch; cp branch inherited; sync'
python3 - "$bin" <<'PYTHON'
import concurrent.futures, subprocess, sys, time
start = time.monotonic()
subprocess.run([sys.argv[1], "fork", "dev", "one", "two", "three"], check=True)
def probe(name):
    result = subprocess.check_output([sys.argv[1], "exec", name, "--", "sh", "-ec",
        'test "$(cat branch)" = start; echo "$0" > branch; sync; head -c 32 /dev/urandom', name])
    print(f"{name} first command completed in {time.monotonic()-start:.3f}s")
    assert len(result) == 32
    return result
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    assert len(set(pool.map(probe, ["one", "two", "three", "dev"]))) == 4
PYTHON
if [ "$(uname)" = Linux ]; then
  python3 - "$ORTAM_HOME" <<'PYTHON'
import json, os, pathlib, sys
home = pathlib.Path(sys.argv[1])
def ram(name):
    return pathlib.Path(json.loads((home / (name + ".live")).read_text())["dir"]) / "memory"
assert os.readlink(os.readlink(ram("dev"))) == "/memfd:ortam-ram (deleted)"
assert all(os.readlink(os.readlink(ram(n))) == "/memfd:ortam-ram (deleted)" for n in ("one","two","three"))
PYTHON
fi
names=$("$bin" ls)
test "$names" = "$(printf 'base\ndev\none\nthree\ntwo')"
for vm in one two three; do
  test "$(ask "$vm")" = "${first% *} 2"
  test "$(ask "$vm")" = "${first% *} 3"
  test "$("$bin" exec "$vm" -- cat branch)" = "$vm"
  "$bin" exec "$vm" -- cmp before /proc/sys/kernel/random/boot_id
done
if "$bin" fork dev one 2>"$d/conflict"; then exit 1; fi
grep -q 'computer already exists' "$d/conflict"
if grep -q Captured "$d/conflict"; then exit 1; fi
mkdir "$d/isolate"
cp "$ORTAM_STORE/identity" "$d/isolate/"
ln -s "$ORTAM_STORE/blocks" "$d/isolate/blocks"
cp -R "$ORTAM_STORE/env-three" "$d/isolate/"
recovery() {
  ORTAM_STORE="$d/isolate" ORTAM_HOME="$d/recovery" "$bin" "$@"
}
claim=$(recovery inspect three | python3 -c 'import json,sys; print(json.load(sys.stdin)["recovery"])')
if recovery server recover three || recovery server recover three stale; then exit 1;fi
recovery server recover three "$claim"
recovery inspect three | python3 -c 'import json,sys; assert json.load(sys.stdin)["state"]=="stopped"'
if recovery server recover three "$claim"; then exit 1;fi
recovery up three
test "$(recovery exec three -- cat inherited)" = start
test "$(recovery exec three -- cat branch)" = three
recovery stop three
"$bin" suspend two
mkdir "$d/status"
cat >"$d/status/ssh" <<'SSH'
#!/bin/sh
case "$*" in *"date -u -s @"*) chmod 500 "$ORTAM_HOME";; esac
exec /usr/bin/ssh "$@"
SSH
chmod 700 "$d/status/ssh"
if PATH="$d/status:$PATH" "$bin" up two 2>"$d/problem"; then exit 1;fi
grep -q 'runner status unconfirmed' "$d/problem"
chmod 700 "$ORTAM_HOME"
for i in $(seq 1 10); do
  "$bin" ps >"$d/ps-out"
  if grep '^two[[:space:]].*running' "$d/ps-out"; then break; fi
  sleep 1
done
"$bin" up two
test "$(ask two)" = "${first% *} 4"
if ORTAM_HOME="$d/rival" "$bin" up two; then exit 1; fi
test "$("$bin" exec dev -- cat branch)" = dev
for vm in one two three; do "$bin" save "$vm" "branch-$vm"; "$bin" stop "$vm"; done
"$bin" up one
test "$("$bin" exec one -- cat branch)" = one
if "$bin" fork one two 2>"$d/conflict"; then exit 1; fi
grep -q 'computer already exists' "$d/conflict"
if "$bin" fork one --ephemeral a; then exit 1; fi
"$bin" stop one
"$bin" save dev before-workers
before=$("$bin" ls)
mkdir "$d/inject"
cat >"$d/inject/ssh" <<'SSH'
#!/bin/sh
case "$*" in
  *systemd-run*poweroff*)
    if [ -f "$ORTAM_HOME/reject" ]; then exit 255; fi
    /usr/bin/ssh "$@" || exit 1
    exit 255 ;;
  *RNDRESEEDCRNG*) echo "guest greeting" ;;
esac
exec /usr/bin/ssh "$@"
SSH
chmod +x "$d/inject/ssh"
PATH="$d/inject:$PATH" python3 - "$bin" <<'PYTHON'
import concurrent.futures, json, os, pathlib, subprocess, sys, time
home = pathlib.Path(os.environ["ORTAM_HOME"])
def run(*args):
    return subprocess.check_output([sys.argv[1], *args])
start = time.monotonic()
run("fork", "dev", "a", "b", "c")
def probe(name):
    value = run("exec", name, "--", "cat", "/run/ortam-id").strip()
    print(f"{name} first command completed in {time.monotonic()-start:.3f}s")
    return value
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    ids = list(pool.map(probe, ["a", "b", "c", "dev"]))
assert len(set(ids)) == 4 and all(len(i) == 32 for i in ids)
entries = [json.loads(run("inspect", name)) for name in ("a", "b", "c", "dev")]
assert len(set(r["id"] for r in entries)) == 4
assert all(r["config"] == entries[0]["config"] for r in entries)
PYTHON
for vm in a b c; do
  test "$(ask "$vm")" = "${first% *} 2"
  "$bin" exec "$vm" -- sh -c "echo $vm > branch"
  test "$(ask "$vm")" = "${first% *} 3"
done
"$bin" suspend a
"$bin" fork a nested
test "$(ask nested)" = "${first% *} 4"
test "$("$bin" exec nested -- cat branch)" = a
"$bin" delete nested a
"$bin" exec b -- sudo systemd-run --quiet --on-active=1s --timer-property=AccuracySec=100ms systemctl poweroff
for i in $(seq 1 30); do
  "$bin" ps >"$d/ps-out"
  if ! grep '^b[[:space:]]' "$d/ps-out" >/dev/null; then break; fi
  sleep 1
done
"$bin" ps >"$d/ps-out"
if grep '^[ab][[:space:]]' "$d/ps-out" >/dev/null; then exit 1; fi
"$bin" inspect b | python3 -c 'import json,sys; assert json.load(sys.stdin)["state"]=="stopped"'
test "$("$bin" run b --discard -- cat branch)" = b
"$bin" delete b
test "$("$bin" exec dev -- cat branch)" = dev
test "$("$bin" exec c -- cat branch)" = c
touch "$ORTAM_HOME/reject"
if "$bin" stop c; then exit 1; fi
rm "$ORTAM_HOME/reject"
"$bin" ps >"$d/ps-out"
grep '^c[[:space:]].*stopping' "$d/ps-out"
if "$bin" up c; then exit 1; fi
test "$("$bin" exec c -- cat branch)" = c
if "$bin" stop c; then exit 1; fi
"$bin" ps >"$d/ps-out"
if grep '^c[[:space:]].*running' "$d/ps-out"; then exit 1;fi
for i in $(seq 1 30); do
  "$bin" ps >"$d/ps-out"
  if ! grep '^c[[:space:]]' "$d/ps-out" >/dev/null; then break; fi
  sleep 1
done
"$bin" inspect c | python3 -c 'import json,sys; assert json.load(sys.stdin)["state"]=="stopped"'
"$bin" fork c result
test "$("$bin" exec result -- cat branch)" = c
"$bin" delete result c
names=$("$bin" ls)
test "$names" = "$before"
printf '%s\n' '#!/bin/sh' 'case "$*" in *RNDRESEEDCRNG*) exit 1;; esac' 'exec /usr/bin/ssh "$@"' >"$d/inject/ssh"
if PATH="$d/inject:$PATH" "$bin" fork dev broken 2>"$d/problem"; then exit 1;fi
grep -q 'recover' "$d/problem"
"$bin" inspect broken | python3 -c 'import json,sys; assert json.load(sys.stdin)["state"]=="claimed"'
if "$bin" up broken || "$bin" delete broken; then exit 1;fi
claim=$("$bin" inspect broken | python3 -c 'import json,sys; print(json.load(sys.stdin)["recovery"])')
if "$bin" server recover broken || "$bin" server recover broken stale; then exit 1;fi
"$bin" server recover broken "$claim"
"$bin" inspect broken | python3 -c 'import json,sys; assert json.load(sys.stdin)["state"]=="stopped"'
if "$bin" server recover broken "$claim"; then exit 1;fi
"$bin" up broken
test "$("$bin" exec broken -- cat branch)" = dev
"$bin" delete broken
if "$bin" up a --ephemeral --template-branch 2>"$d/error"; then exit 1; fi
grep -q "unknown option" "$d/error"
if "$bin" fork dev --from-template a; then exit 1; fi
if "$bin" template dev; then exit 1; fi
"$bin" exec dev -- sh -c 'echo changed > branch'
"$bin" suspend dev
sessions=$("$bin" ps)
test -z "$sessions"
"$bin" inspect dev >"$d/suspended"
find "$ORTAM_STORE/pages" -type f | sort >"$d/files"
if "$bin" fork dev two 2>"$d/conflict"; then exit 1; fi
grep -q 'computer already exists' "$d/conflict"
"$bin" fork dev a
"$bin" exec a -- sh -c 'echo private > branch'
"$bin" fork dev b
test "$("$bin" exec a -- cat branch)" = private
test "$("$bin" exec b -- cat branch)" = changed
test "$("$bin" exec a -- cat /run/ortam-id)" != "$("$bin" exec b -- cat /run/ortam-id)"
test "$(ask a)" = "$(ask b)"
"$bin" delete a b
find "$ORTAM_STORE/pages" -type f | sort | cmp "$d/files" -
"$bin" inspect dev | cmp "$d/suspended" -
names=$("$bin" ls)
test "$names" = "$before"
"$bin" up dev
test "$("$bin" exec dev -- cat branch)" = changed
if "$bin" stop dev --portable; then exit 1; fi
if "$bin" suspend dev --portable; then exit 1; fi
if "$bin" suspend dev --portable --portable; then exit 1; fi
if "$bin" suspend dev base; then exit 1; fi
wait_ready() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if "$bin" up "$1" 2>/dev/null; then return;fi
    sleep 1
  done
  "$bin" up "$1"
}
check_clock() {
  guest=$("$bin" exec "${1:-dev}" -- date +%s)
  diff=$(($(date +%s) - guest))
  test "$diff" -lt 3 && test "$diff" -gt -3 || exit 1
}
"$bin" exec dev -- sudo date -u -s '20 seconds ago' >/dev/null
"$bin" exec dev -- sh -ec 'echo pending > recoverable; sync'
chmod 500 "$ORTAM_STORE/blocks"
if "$bin" suspend dev 2>"$d/rejection"; then exit 1; fi
chmod 700 "$ORTAM_STORE/blocks"
cat "$d/rejection"
grep -qi 'permission denied' "$d/rejection"
test "$("$bin" exec dev -- cat recoverable)" = pending
test ! -e "$ORTAM_STORE/env-failed"
check_clock
"$bin" exec dev -- cmp before /proc/sys/kernel/random/boot_id
for n in 2 3 4 5; do
  "$bin" exec dev -- sh -c "echo $n > sequence"
  if [ "$n" = 5 ]; then
    "$bin" fork dev afterwake
    test "$("$bin" exec afterwake -- cat sequence)" = 5
    test "$(ask afterwake)" = "${first% *} 5"
    "$bin" stop afterwake
    if "$bin" suspend dev implicit; then exit 1; fi
    test ! -e "$ORTAM_STORE/ram/implicit"
  fi
  if [ "$n" = 2 ]; then "$bin" save dev point2; fi
  "$bin" suspend dev
  if "$bin" run dev -- true; then exit 1; fi
  if "$bin" up dev --memory 768; then exit 1; fi
  sessions=$("$bin" ps)
  test -z "$sessions"
  if "$bin" exec dev -- true; then exit 1; fi
  if [ "$n" = 2 ]; then
    "$bin" inspect dev >"$d/suspended"
    "$bin" fork dev copy
    test "$("$bin" exec copy -- cat sequence)" = 2
    "$bin" delete copy
    test -z "$(find "$ORTAM_HOME" -name '.vm-*')"
    if "$bin" fork ../dev copy; then exit 1;fi
    "$bin" fork dev --internet copy
    "$bin" exec copy -- cmp before /proc/sys/kernel/random/boot_id
    "$bin" exec copy -- resolvectl default-route | grep -q ' yes$'
    "$bin" exec copy -- sh -es <<'GUEST'
test ! -e /usr/local/bin/resolvectl
cat >route <<'WRAPPER'
#!/bin/sh
if [ "$1" = default-route ] && [ -n "${3:-}" ] && mkdir /run/first-route 2>/dev/null; then exit 1;fi
exec /usr/bin/resolvectl "$@"
WRAPPER
sudo install -m755 route /usr/local/bin/resolvectl
GUEST
    "$bin" fork copy --offline nested
    "$bin" exec copy -- sh -ec 'test ! -e /run/first-route && /usr/bin/resolvectl default-route | grep -q " yes$"'
    "$bin" exec nested -- sh -ec 'test -d /run/first-route && /usr/bin/resolvectl default-route | grep -q " no$"'
    "$bin" exec nested -- sh -c 'timeout 4 getent ahosts deb.debian.org; test "$?" = 2'
    test "$("$bin" exec nested -- cat sequence)" = 2
    test "$("$bin" exec copy -- cat /run/ortam-id)" != "$("$bin" exec nested -- cat /run/ortam-id)"
    "$bin" inspect copy | python3 -c 'import json,sys; assert json.load(sys.stdin)["config"]["internet"]'
    "$bin" inspect nested | python3 -c 'import json,sys; assert not json.load(sys.stdin)["config"]["internet"]'
    "$bin" exec nested -- sh -es <<'GUEST'
sudo date -u -s '20 seconds ago'
sudo install -m755 /usr/bin/false /usr/local/bin/resolvectl
sudo install -m755 /usr/bin/false /usr/local/bin/date
GUEST
    chmod 500 "$ORTAM_HOME"
    if "$bin" fork nested broken 2>"$d/clock"; then exit 1;fi
    grep -q 'login unconfirmed' "$d/clock"
    if "$bin" up nested; then exit 1;fi
    "$bin" ps >"$d/ps-out"
    grep '^nested[[:space:]].*unconfirmed' "$d/ps-out"
    if "$bin" fork nested broken 2>"$d/clock"; then exit 1;fi
    grep -q 'is unconfirmed' "$d/clock"
    chmod 700 "$ORTAM_HOME"
    "$bin" exec nested -- sudo rm /usr/local/bin/date
    sleep 7
    check_clock nested
    if "$bin" up nested; then exit 1;fi
    "$bin" stop nested
    if "$bin" up nested 2>"$d/dns"; then exit 1;fi
    grep -q 'DNS unconfirmed' "$d/dns"
    "$bin" exec nested -- sh -ec 'sudo install -m755 /usr/bin/false /usr/local/bin/systemctl; sudo rm /usr/local/bin/resolvectl'
    sleep 7
    if "$bin" up nested; then exit 1;fi
    "$bin" exec nested -- sudo rm /usr/local/bin/systemctl
    wait_ready nested
    "$bin" exec nested -- resolvectl default-route | grep -q ' no$'
    "$bin" exec nested -- sudo install -m755 /usr/bin/false /usr/local/bin/date
    "$bin" suspend nested
    if "$bin" up nested --internet; then exit 1; fi
    "$bin" exec nested -- resolvectl default-route | grep -q ' yes$'
    "$bin" suspend copy
    mkdir "$d/slow"
    cat >"$d/slow/ssh" <<'SSH'
#!/bin/sh
case "$*" in
  *"date -u -s @"*|*"/usr/bin/date +%s"*) if [ -f "$ORTAM_HOME/delay" ]; then sleep 3; fi ;;
esac
exec /usr/bin/ssh "$@"
SSH
    chmod 700 "$d/slow/ssh"
    touch "$ORTAM_HOME/delay"
    if PATH="$d/slow:$PATH" "$bin" up copy --offline; then exit 1; fi
    rm "$ORTAM_HOME/delay"
    wait_ready copy
    check_clock copy
    "$bin" exec copy -- sh -es <<'GUEST'
test ! -e /usr/local/bin/date
cat >late <<'WRAPPER'
#!/bin/sh
if [ "$2" = -s ] && mkdir /run/late-clock 2>/dev/null; then sleep 13; fi
exec /usr/bin/date "$@"
WRAPPER
sudo install -m755 late /usr/local/bin/date
GUEST
    "$bin" suspend copy
    "$bin" up copy
    "$bin" exec copy -- test -d /run/late-clock
    sleep 9
    check_clock copy
    "$bin" delete nested copy
    sessions=$("$bin" ps)
    test -z "$sessions"
    "$bin" inspect dev | cmp "$d/suspended" -
    if "$bin" inspect nested; then exit 1; fi
    openssl rand -hex 32 >"$d/wrong"
    if ORTAM_KEY_FILE="$d/wrong" "$bin" up dev; then exit 1; fi
    sleep 4
  fi
  if [ "$n" -ge 4 ]; then
    export ORTAM_HOME="$d/host$n"
  fi
  log="$d/ready"
  if [ "$n" = 4 ]; then
    ORTAM_HOME="$d/race" "$bin" up dev >"$d/other" 2>&1 &
    rival=$!
    if "$bin" up dev >"$d/ready" 2>&1; then
      if wait "$rival"; then
        ORTAM_HOME="$d/race" "$bin" stop dev
        exit 1
      fi
    else
      wait "$rival" || { cat "$d/ready" "$d/other"; exit 1; }
      export ORTAM_HOME="$d/race"
      log="$d/other"
    fi
    grep -q claim "$d/other" "$d/ready"
  else
    ORTAM_RUNNER=source "$bin" up dev >"$d/ready" 2>&1 || { cat "$d/ready"; exit 1; }
  fi
  cat "$log"
  if [ "$n" -ge 4 ] && [ "$(uname)" = Linux ]; then
    bytes=$(sed -n 's/.*[,] \([0-9]*\) compressed RAM bytes fetched/\1/p' "$log")
    test "$bytes" -ge 167772160
  fi
  test "$(ask)" = "${first% *} $n"
  test "$("$bin" exec dev -- cat sequence)" = "$n"
  "$bin" exec dev -- cmp before /proc/sys/kernel/random/boot_id
  test "$("$bin" exec dev -- cat /proc/sys/kernel/tainted)" = 0
  check_clock
done
mkdir -p "$ORTAM_HOME/pending"
chmod 500 "$ORTAM_HOME/pending"
if "$bin" suspend dev; then exit 1; fi
chmod 700 "$ORTAM_HOME/pending"
test "$("$bin" exec dev -- cat sequence)" = 5
reject_publication() {
  python3 - "$bin" <<'PYTHON'
import os, pathlib, subprocess, sys, time
store = pathlib.Path(os.environ["ORTAM_STORE"])
blocks = store / "blocks"
before = blocks.stat().st_mtime_ns
with subprocess.Popen([sys.argv[1], "suspend", "dev"]) as p:
    while blocks.stat().st_mtime_ns == before:
        assert p.poll() is None, "no memory upload"
        time.sleep(0.001)
    (store / "env-dev").chmod(0o500)
    assert p.wait() != 0
PYTHON
}
chmod 000 "$ORTAM_HOME/pending"
reject_publication
test ! -w "$ORTAM_STORE/env-dev"
chmod 700 "$ORTAM_STORE/env-dev"
chmod 700 "$ORTAM_HOME/pending"
test "$("$bin" exec dev -- cat sequence)" = 5
reject_publication
test ! -w "$ORTAM_STORE/env-dev"
chmod 700 "$ORTAM_STORE/env-dev"
sessions=$("$bin" ps)
test -z "$sessions"
"$bin" ls >"$d/ls-out"
grep -Fx dev "$d/ls-out"
if "$bin" server pack "$d/premature"; then exit 1;fi
test ! -e "$d/premature"
record=$(find "$ORTAM_HOME/pending" -type f)
test -f "$record"
if ORTAM_HOME="$d/rival" "$bin" up dev; then exit 1; fi
"$bin" up dev
test ! -e "$record"
"$bin" inspect dev | python3 -c 'import json,sys; assert json.load(sys.stdin)["runner"] == "source"'
test "$(ask)" = "${first% *} 6"
"$bin" save dev final
"$bin" stop dev
if "$bin" up dev --resume recover; then exit 1; fi
if "$bin" up dev --resume point4; then exit 1; fi
export ORTAM_HOME="$d/h"
if "$bin" up dev --resume point2; then exit 1; fi
if "$bin" up dev --from point2; then exit 1; fi
"$bin" fork point2 history
test "$("$bin" exec history -- cat sequence)" = 2
if "$bin" exec history -- cmp before /proc/sys/kernel/random/boot_id; then exit 1; fi
"$bin" save history untouched
boot=$("$bin" exec history -- cat /proc/sys/kernel/random/boot_id)
"$bin" suspend history
"$bin" inspect history >"$d/check-head"
"$bin" ls >"$d/retained"
"$bin" server pack "$d/compact"
if "$bin" server pack "$d/compact"; then exit 1;fi
export ORTAM_STORE="$d/compact" ORTAM_HOME="$d/clean"
"$bin" ls >"$d/ls-out"
cmp "$d/retained" "$d/ls-out"
"$bin" inspect history | cmp "$d/check-head" -
"$bin" fork history nested
test "$("$bin" exec nested -- cat /proc/sys/kernel/random/boot_id)" = "$boot"
test "$("$bin" exec nested -- cat sequence)" = 2
"$bin" delete nested
if "$bin" run history -- sh -c 'echo changed >sequence'; then exit 1; fi
"$bin" fork untouched earlier
test "$("$bin" exec earlier -- cat sequence)" = 2
"$bin" stop earlier
claim=$("$bin" inspect history | python3 -c 'import json,sys; print(json.load(sys.stdin)["recovery"])')
if "$bin" server recover history stale; then exit 1; fi
"$bin" server recover history "$claim"
"$bin" up history
fresh=$("$bin" exec history -- cat /proc/sys/kernel/random/boot_id)
test -n "$fresh" && test -n "$boot" && test "$fresh" != "$boot" || exit 1
test "$("$bin" exec history -- cat sequence)" = 2
"$bin" stop history
if "$bin" server recover history "$claim"; then exit 1; fi
if [ -c /dev/kvm ]; then
  "$bin" up online --memory 768 --internet --cpus 1
  "$bin" exec online -- sh -ec 'test -d /sys/bus/virtio/drivers/virtio_balloon/virtio*'
  proof online
  count=1
  for _ in 1 2; do
    "$bin" suspend online
    "$bin" up online
    "$bin" exec online -- cmp before /proc/sys/kernel/random/boot_id
    "$bin" exec online -- python3 -c 'data=bytearray(192*1024**2); del data'
    sleep 12
    count=$((count+1))
    test "$(ask online)" = "${first% *} $count"
    test -f "$ORTAM_HOME/online.log"
    if grep -E 'ram_block_discard_range|Failed to fallocate' "$ORTAM_HOME/online.log"; then exit 1; fi
  done
  "$bin" stop online
fi
echo PASS
