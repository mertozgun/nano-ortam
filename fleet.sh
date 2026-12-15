#!/bin/sh
finish() {
  if [ -n "${preview:-}" ]; then kill "$preview" 2>/dev/null || true; fi
  retire a store && retire b store && retire controller store
}
. "$(dirname "$0")/testlib.sh"
export LAB=$d ORTAM_HOME=$d/controller ORTAM_STORE=$d/store TRACE=$d/trace
: >"$TRACE"
preview=
"$bin" import base "$image"
"$bin" pack "$d/other"
mkdir "$d/bin"
client=${CLIENT:-$(dirname "$bin")/ortam}
export HOST_BIN=$bin
cat > "$d/bin/ortam" <<'WRAPPER'
#!/bin/sh
exec "$HOST_BIN" __client "$@"
WRAPPER
chmod 700 "$d/bin/ortam"
cat >"$d/bin/ssh" <<'SSH'
#!/bin/sh
if [ "$1" != -oForwardAgent=no ]; then exec /usr/bin/ssh "$@";fi
while [ "$1" != -- ]; do shift;done
host=$2
printf '%s %s\n' "$host" "$3" >>"$TRACE"
export ORTAM_HOME=$LAB/$host ORTAM_KEY_FILE=$LAB/key ORTAM_STORE=$LAB/store
unset ORTAM_CONTROLLER
if [ "$host" != controller ];then unset ORTAM_POOL;fi
if [ "$host" = empty ];then echo '{"name":"base","id":""}';exit 0;fi
if [ "$host" = "${DOWN:-}" ];then exit 255;fi
if [ "$host" = "${WRONG:-}" ];then export ORTAM_STORE=$LAB/other;fi
if [ -n "${DRAIN:-}" ]; then cat >/dev/null;fi
case "$3" in
 *"'up' '${FAIL_UP:-}@"*) exit 255 ;;
 *__probe*) if [ "$host" = "${INCOMPATIBLE:-}" ];then echo unknown;exit 0;fi ;;
esac
if [ "$host" = "${AFTER:-}" ];then sh -c "$3";exit 255;fi
exec sh -c "$3"
SSH
chmod 700 "$d/bin/ssh"
export PATH="$d/bin:$PATH" ORTAM_POOL=a,b
laptop() (
  unset ORTAM_HOME ORTAM_STORE ORTAM_KEY_FILE
  export HOME=$LAB/laptop
  exec "$client" "$@"
)
mkdir "$d/laptop"
if laptop ps 2>"$d/error"; then exit 1;fi
grep -q 'ortam connect' "$d/error"
if echo '{"computer":"base"}' | laptop api inspect >"$d/reply";then exit 1;fi
grep -Fxq '{"error":"unconfirmed"}' "$d/reply"
laptop connect controller
if (DOWN=other laptop connect other); then exit 1;fi
if laptop connect empty || laptop connect -oBad || laptop disconnect other; then exit 1;fi
test "$(laptop connect)" = controller
test "$(laptop ls)" = base
: >"$TRACE"
for op in server install serve import status recover pack __image __client __run; do
  if laptop "$op" || "$bin" __client "$op"; then exit 1;fi
done
for args in '__run dev' '__probe' '__capture dev'; do
  if (unset ORTAM_POOL; ORTAM_HOME=/dev/null "$bin" __client $args) 2>"$d/error"; then exit 1;fi
  grep -q 'ortam up NAME' "$d/error"
done
if (ORTAM_REMOTE=1 laptop ls) || (ORTAM_FLEET_STORE=other laptop ls); then exit 1;fi
if ORTAM_CONTROLLER=controller "$bin" status; then exit 1;fi
test ! -s "$TRACE"
if (DOWN=controller laptop ls); then exit 1;fi
test "$(DOWN=controller ORTAM_CONTROLLER=standalone laptop ls)" = base
test ! -e "$d/laptop/.nano-ortam"
printf 'base\nbase\n' >"$d/names"
while read -r name;do
  DRAIN=1 ORTAM_CONTROLLER=controller "$client" inspect "$name" >/dev/null
  echo "$name"
done <"$d/names" >"$d/seen"
cmp "$d/names" "$d/seen"
owner() { "$bin" inspect "$1" | python3 -c 'import json,sys; print(json.load(sys.stdin)["runner"])'; }
id() { "$bin" inspect "$1" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])'; }
"$bin" save base starter
base=starter@$(id starter)
if AFTER=controller ORTAM_CONTROLLER=controller "$client" save "$base" article --request edit-1 --json >/dev/null; then exit 1;fi
article=$(id article)
"$bin" delete "$base"
ORTAM_CONTROLLER=controller "$client" save "$base" article --request edit-1 --json | python3 -c '
import json,sys
assert json.load(sys.stdin)=={"name":"article","id":sys.argv[1]}
' "$article"
if "$bin" save "$base" article --request edit-2 --json;then exit 1;fi
"$bin" delete "article@$article"
if "$bin" save "$base" article --request edit-1 --json;then exit 1;fi
if ORTAM_POOL=bad/host "$bin" up dev; then exit 1;fi
if "$bin" up Dev; then exit 1;fi
if ORTAM_CONTROLLER=controller "$client" --pool a,b up bypass; then exit 1;fi
if ORTAM_CONTROLLER=controller "$client" --host a up bypass; then exit 1;fi
if (unset ORTAM_POOL; "$bin" --controller up missing);then exit 1;fi
names=$(ORTAM_CONTROLLER=standalone "$client" ls)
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
: >"$TRACE"
ORTAM_CONTROLLER=controller "$client" inspect "dev@$dev" --live | python3 -c 'import json,sys; assert json.load(sys.stdin)["live"]=="running"'
if grep '^b ' "$TRACE";then exit 1;fi
DOWN=a "$bin" inspect dev --live | python3 -c 'import json,sys; assert json.load(sys.stdin)["live"]=="unknown"'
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
test "$(ORTAM_CONTROLLER=controller "$client" exec dev -- cat proof)" = state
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
env -u ORTAM_HOME -u ORTAM_STORE -u ORTAM_KEY_FILE HOME="$d/laptop" "$client" preview dev 8123 >"$d/link" &
preview=$!
read -r link <"$d/link"
laptop disconnect
if laptop ls; then exit 1;fi
fetch() { curl --noproxy '*' --fail --silent --max-time 15 "$link/proof"; }
test "$(fetch)" = state
(bin=$client ORTAM_CONTROLLER=controller check_save dev "$dev" running-copy)
"$bin" delete running-copy
if AFTER=a "$bin" suspend dev;then exit 1;fi
"$bin" suspend dev
test "$(owner dev)" = None
"$bin" inspect dev --live | python3 -c 'import json,sys; assert json.load(sys.stdin)["live"] is None'
(bin=$client ORTAM_CONTROLLER=controller check_save dev "$dev" disk)
if INCOMPATIBLE=a ORTAM_POOL=a "$bin" up dev;then exit 1;fi
INCOMPATIBLE=a "$bin" up dev
test "$(owner dev)" = b
test "$(fetch)" = state
test "$("$bin" exec dev -- cat /dev/shm/t)" = live
if ORTAM_CONTROLLER=controller "$client" fork "dev@$dev" left base --json >"$d/children";then exit 1;fi
python3 -c '
import json,sys
rows = list(map(json.loads, sys.stdin))
assert sorted(r["name"] for r in rows) == ["base","left"]
assert all(r["error"] and "id" not in r for r in rows)
' <"$d/children"
if "$bin" inspect left;then exit 1;fi
if FAIL_UP=lost ORTAM_CONTROLLER=controller "$client" fork "dev@$dev" left lost --json >"$d/children";then exit 1;fi
python3 -c '
import json,sys
rows = list(map(json.loads, sys.stdin))
assert len(rows) == 2
children = {r["name"]:r for r in rows}
assert children["left"] == {"name":"left","id":sys.argv[1]}
assert children["lost"]["error"] and children["lost"]["id"] == sys.argv[2]
' "$(id left)" "$(id lost)" <"$d/children"
"$bin" delete lost
if "$bin" inspect "left@$left" --live >"$d/error";then exit 1;fi
python3 -c 'import json,sys; assert json.load(sys.stdin)=={"name":"left","error":"replaced"}' <"$d/error"
if "$bin" delete "left@$left";then exit 1;fi
if "$bin" exec "left@$left" -- true;then exit 1;fi
"$bin" fork left second
test "$("$bin" exec second -- cat proof)" = state
"$bin" delete second left
if "$bin" inspect left --live >"$d/error";then exit 1;fi
python3 -c 'import json,sys; assert json.load(sys.stdin)=={"name":"left","error":"missing"}' <"$d/error"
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
unset ORTAM_POOL
export ORTAM_RUNNER=.
"$bin" up first --memory 768
first=$(id first)
boot=$("$bin" exec first -- cat /proc/sys/kernel/random/boot_id)
export ORTAM_POOL=.,b
test "$(owner first)" = .
test "$("$bin" exec "first@$first" -- cat /proc/sys/kernel/random/boot_id)" = "$boot"
"$bin" fork first another
test "$(owner another)" = b
"$bin" delete first another
sessions=$("$bin" ps)
test -z "$sessions"
echo PASS
