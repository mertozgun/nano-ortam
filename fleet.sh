#!/bin/sh
set -eu
bin=$(command -v "${BIN:-target/release/ortam}")
image=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
case "$bin" in /*) ;; *) bin=$PWD/$bin;; esac
export LAB=$d ORTAM_HOME=$d/controller ORTAM_STORE=$d/store ORTAM_KEY_FILE=$d/key
unset ORTAM_CONTROLLER ORTAM_POOL ORTAM_RUNNER ORTAM_FLEET_STORE
export TRACE=$d/trace
: >"$TRACE"
chmod 700 "$d"
openssl rand -hex 32 >"$d/key"
preview=
cleanup() {
  result=$?
  if [ -n "${preview:-}" ];then kill "$preview" 2>/dev/null || true;fi
  unset ORTAM_POOL ORTAM_CONTROLLER DOWN AFTER INCOMPATIBLE
  for h in a b; do
    rows=$(ORTAM_HOME="$d/$h" "$bin" ps) || { echo "Cannot list $h, kept $d" >&2; exit 1; }
    for vm in $(printf '%s\n' "$rows" | cut -f1); do
      ORTAM_HOME="$d/$h" "$bin" delete "$vm" || { echo "Cannot delete $vm on $h, kept $d" >&2; exit 1; }
    done
  done
  if [ "$result" -ne 0 ]; then tail -30 "$TRACE"; find "$d" -name '*.log' -exec tail -12 {} \; ; fi
  rm -rf "$d"
}
trap cleanup EXIT
"$bin" import base "$image"
"$bin" pack "$d/other"
mkdir "$d/bin"
ln -s "$bin" "$d/bin/ortam"
cat >"$d/bin/ssh" <<'SSH'
#!/bin/sh
if [ "$1" != -oForwardAgent=no ]; then exec /usr/bin/ssh "$@";fi
while [ "$1" != -- ]; do shift;done
host=$2
printf '%s %s\n' "$host" "$3" >>"$TRACE"
export ORTAM_HOME=$LAB/$host ORTAM_KEY_FILE=$LAB/key
unset ORTAM_CONTROLLER
if [ "$host" != controller ];then unset ORTAM_POOL;fi
if [ "$host" = "${DOWN:-}" ];then exit 255;fi
if [ "$host" = "${WRONG:-}" ];then export ORTAM_STORE=$LAB/other;fi
if [ -n "${DRAIN:-}" ]; then cat >/dev/null;fi
case "$3" in
 *__probe*) if [ "$host" = "${INCOMPATIBLE:-}" ];then echo unknown;exit 0;fi ;;
esac
if [ "$host" = "${AFTER:-}" ];then sh -c "$3";exit 255;fi
exec sh -c "$3"
SSH
chmod 700 "$d/bin/ssh"
export PATH="$d/bin:$PATH" ORTAM_POOL=a,b
printf 'base\nbase\n' >"$d/names"
while read -r name;do
  DRAIN=1 ORTAM_CONTROLLER=controller "$bin" inspect "$name" >/dev/null
  echo "$name"
done <"$d/names" >"$d/seen"
cmp "$d/names" "$d/seen"
owner() { "$bin" inspect "$1" | python3 -c 'import json,sys; print(json.load(sys.stdin)["runner"])'; }
id() { "$bin" inspect "$1" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])'; }
if ORTAM_POOL=bad/host "$bin" up dev; then exit 1;fi
if "$bin" up Dev; then exit 1;fi
if ORTAM_CONTROLLER=controller "$bin" --pool a,b up bypass; then exit 1;fi
if ORTAM_CONTROLLER=controller "$bin" --host a up bypass; then exit 1;fi
if (unset ORTAM_POOL; "$bin" --controller up missing);then exit 1;fi
names=$(ORTAM_CONTROLLER=standalone "$bin" ls)
test "$names" = base
if "$bin" --controller __run dev;then exit 1;fi
if WRONG=b "$bin" ps;then exit 1;fi
if ORTAM_POOL=b WRONG=b "$bin" fork base misplaced;then exit 1;fi
if "$bin" inspect misplaced;then exit 1;fi
if ORTAM_POOL=a DOWN=a "$bin" up nohost;then exit 1;fi
if "$bin" inspect nohost;then exit 1;fi
ORTAM_POOL=a "$bin" up dev --memory 768 --internet
test "$(owner dev)" = a
"$bin" up dev --internet --memory 768
if "$bin" up dev --offline;then exit 1;fi
dev=$(id dev)
test "$("$bin" exec "dev@$dev" -- echo "a'b")" = "a'b"
"$bin" exec dev -- sh -ec 'echo state > proof; echo live >/dev/shm/t; sync'
if DOWN=a "$bin" up dev;then exit 1;fi
if DOWN=a "$bin" stop dev;then exit 1;fi
if DOWN=a "$bin" delete dev;then exit 1;fi
if DOWN=a "$bin" ps;then exit 1;fi
if ORTAM_POOL=b "$bin" exec dev -- true;then exit 1;fi
if "$bin" fork dev Left;then exit 1;fi
test "$(owner dev)" = a
test ! -e "$d/controller/owners"
mv "$d/controller" "$d/old"
test "$("$bin" exec dev -- cat proof)" = state
test "$(ORTAM_CONTROLLER=controller "$bin" exec dev -- cat proof)" = state
"$bin" fork dev --offline left middle right
test "$(for vm in left middle right;do owner "$vm";done|sort -u|wc -l)" -eq 2
for vm in left middle right;do
  test "$("$bin" exec "$vm" -- cat /dev/shm/t)" = live
  "$bin" inspect "$vm"|python3 -c 'import sys,json; assert not json.load(sys.stdin)["config"]["internet"]'
done
if "$bin" fork dev left;then exit 1;fi
after=$(owner left)
left=$(id left)
if AFTER=$after "$bin" delete "left@$left";then exit 1;fi
"$bin" delete "left@$left"
"$bin" delete middle right
start_app() {
  "$bin" exec dev -- systemd-run --user --quiet python3 -m http.server 8123 --bind 127.0.0.1 --directory /home/debian
  "$bin" exec dev -- python3 - <<'PYTHON'
import time, urllib.error, urllib.request
for _ in range(50):
    try:
        assert urllib.request.urlopen("http://127.0.0.1:8123/proof", timeout=2).read()==b"state\n"
        break
    except urllib.error.URLError:
        time.sleep(.1)
else:
    raise RuntimeError("preview fixture did not start")
PYTHON
}
start_app
mkfifo "$d/link"
ORTAM_CONTROLLER=controller "$bin" preview dev 8123 >"$d/link" &
preview=$!
read -r link <"$d/link"
fetch() { curl --noproxy '*' --fail --silent --max-time 15 "$link/proof"; }
test "$(fetch)" = state
if AFTER=a "$bin" suspend dev;then exit 1;fi
"$bin" suspend dev
test "$(owner dev)" = None
"$bin" save dev disk
if INCOMPATIBLE=a ORTAM_POOL=a "$bin" up dev;then exit 1;fi
INCOMPATIBLE=a "$bin" up dev
test "$(owner dev)" = b
test "$(fetch)" = state
test "$("$bin" exec dev -- cat /dev/shm/t)" = live
"$bin" fork dev left
if "$bin" delete "left@$left";then exit 1;fi
if "$bin" exec "left@$left" -- true;then exit 1;fi
"$bin" fork left second
test "$("$bin" exec second -- cat proof)" = state
"$bin" delete second left
"$bin" stop dev
"$bin" stop dev
test "$(owner dev)" = None
DOWN=a "$bin" up dev
test "$(owner dev)" = b
test "$("$bin" exec dev -- cat proof)" = state
start_app
if fetch; then exit 1;fi
kill "$preview"
wait "$preview" || true
preview=
ORTAM_POOL=$(python3 -c 'print(",".join(["a","b"]+[f"h{i}" for i in range(98)]))')
: >"$TRACE"
pids=""
for _ in 1 2 3 4 5 6 7 8;do
  "$bin" up dev &
  pids="$pids $!"
done
for pid in $pids;do wait "$pid";done
test "$(grep -c "'up' 'dev'" "$TRACE")" -eq 8
test "$(cut -d' ' -f1 "$TRACE"|sort -u|wc -l)" -eq 1
export ORTAM_POOL=a,b
"$bin" delete dev disk
names=$("$bin" ls)
test "$names" = base
sessions=$("$bin" ps)
test -z "$sessions"
echo PASS
