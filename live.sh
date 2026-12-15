#!/bin/sh
finish() {
  chmod 700 "$d/store/blocks" 2>/dev/null || true
  retire a store && retire b store && retire recovery isolate
}
. "$(dirname "$0")/testlib.sh"
export ORTAM_HOME="$d/a" ORTAM_STORE="$d/store"
mkdir "$ORTAM_STORE"
"$bin" server import base "$image"
if "$bin" up dev --memory 513; then exit 1; fi
"$bin" up dev --internet --memory 768 --cpus 1
"$bin" up dev
config() {
  "$@" inspect dev | python3 -c 'import json,sys; assert json.load(sys.stdin)["config"]=={"memory":768,"internet":True,"cpus":1}'
}
identity() {
  "$bin" inspect "$1" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])'
}
config "$bin"
original=$(identity dev)
python3 - <<'PY'
import os, json, socket
from pathlib import Path
directory = json.loads((Path(os.environ["ORTAM_HOME"]) / "dev.live").read_text())["dir"]
for request in [
    b"unknown dev", b'"Unknown"', b'{"Save":', b'"Stop" trailing',
    b'{"Save":"copy"}'.ljust(256) + b"trailing",
]:
    with socket.socket(socket.AF_UNIX) as control:
        control.connect(directory + "/control")
        control.sendall(request)
        control.shutdown(socket.SHUT_WR)
        reply = control.recv(4096)
        if reply:
            raise RuntimeError(f"unknown request acted on live session: {reply}")
PY
session=$("$bin" __connect dev)
test "$session" = "$("$bin" exec dev -- cat /run/ortam-id)"
boot_identity() {
  "$bin" exec "$1" -- sh -ec '
    cat /etc/machine-id /proc/sys/kernel/random/boot_id /run/ortam-id
    for key in $(sudo sshd -T | sed -n "s/^hostkey //p"); do
      if sudo test -f "$key"; then sudo ssh-keygen -lf "$key"; break; fi
    done
    cat /proc/sys/kernel/random/uuid'
}
"$bin" up independent --new --json >"$d/new"
independent=$(identity independent)
python3 -c 'import json,sys; assert json.load(sys.stdin)=={"name":"independent","id":sys.argv[1]}' "$independent" <"$d/new"
"$bin" up "independent@$independent" --json >"$d/existing"
cmp "$d/new" "$d/existing"
if "$bin" up independent --new --json >"$d/duplicate"; then exit 1; fi
test ! -s "$d/duplicate"
"$bin" up independent
boot_identity dev >"$d/first"
boot_identity independent >"$d/second"
paste "$d/first" "$d/second" | awk -F '\t' 'NF != 2 || !$1 || !$2 || $1 == $2 {bad=1} END {exit bad || NR != 5}'
"$bin" delete independent
mkdir "$d/unrelated"
if ORTAM_STORE="$d/unrelated" "$bin" delete dev; then exit 1;fi
if ORTAM_STORE="$d/unrelated" "$bin" up dev; then exit 1;fi
printf 'binary\000data\377' >"$d/bytes"
path="-a user's file"
"$bin" write dev "$path" <"$d/bytes"
"$bin" read dev "$path" | cmp "$d/bytes" -
"$bin" exec dev -- chmod 750 -- "$path"
"$bin" write dev "$path" <"$d/bytes"
test "$("$bin" exec dev -- stat -c %a -- "$path")" = 750
"$bin" exec dev -- chmod 000 -- "$path"
"$bin" write dev "$path" <"$d/bytes"
test "$("$bin" exec dev -- stat -c %a -- "$path")" = 0
"$bin" exec dev -- chmod 750 -- "$path"
"$bin" read dev "$path" | cmp "$d/bytes" -
folder='trailing
'
"$bin" exec dev -- mkdir "$folder"
"$bin" write dev "$folder/file" <"$d/bytes"
"$bin" read dev "$folder/file" | cmp "$d/bytes" -
if "$bin" read dev missing; then exit 1; fi
if "$bin" exec dev -- sh -c 'exit 42'; then exit 1; else test "$?" = 42; fi
test "$("$bin" exec dev -- loginctl show-user debian --property=Linger --value)" = yes
"$bin" exec dev -- systemd-run --user --quiet python3 -m http.server 8123 --protocol HTTP/1.1 --bind 127.0.0.1 --directory /home/debian
python3 - "$bin" "$d/bytes" <<'PYTHON'
import http.client, subprocess, sys, urllib.request
subprocess.run([sys.argv[1], 'exec', 'dev', '--', 'python3', '-c', """
import socket, time
for _ in range(50):
    try:
        socket.create_connection(('127.0.0.1',8123)).close()
        break
    except ConnectionRefusedError:
        time.sleep(.1)
else:
    raise RuntimeError('preview fixture did not start')
"""], check=True)
with subprocess.Popen([sys.argv[1], 'preview', 'dev', '8123'], stdout=subprocess.PIPE) as preview:
    try:
        url = preview.stdout.readline().decode().strip()
        assert url.startswith('http://127.0.0.1:')
        for _ in range(3):
            with urllib.request.urlopen(url + "/-a%20user%27s%20file", timeout=15) as response:
                assert response.read() == open(sys.argv[2], 'rb').read()
        subprocess.run([sys.argv[1], 'suspend', 'dev'], check=True)
        subprocess.run([sys.argv[1], 'up', 'dev'], check=True)
        with urllib.request.urlopen(url + "/-a%20user%27s%20file", timeout=15) as response:
            assert response.read() == open(sys.argv[2], 'rb').read()
        conn = http.client.HTTPConnection(url[7:], timeout=10)
        conn.request('GET', '/')
        assert conn.getresponse().read()
        assert conn.sock
        preview.terminate()
        preview.wait(timeout=5)
        assert conn.sock.recv(1) == b''
        conn.close()
    finally:
        if preview.poll() is None:
            preview.terminate()
PYTHON
test "$session" = "$("$bin" __connect dev)"
if ORTAM_KEY_FILE="$d/missing" "$bin" ps; then exit 1; fi
"$bin" ps >"$d/ps-out"
grep -E '^dev[[:space:]]768[[:space:]]1[[:space:]]running$' "$d/ps-out"
if [ -c /dev/kvm ] && [ "$(uname -s)" = Linux ]; then
  "$bin" exec dev -- sh -ec 'test -d /sys/bus/virtio/drivers/virtio_balloon/virtio*'
fi
"$bin" exec dev -- sh -es <<'GUEST'
echo original > note
sudo cp note /opt/proof
cat /proc/sys/kernel/random/boot_id >boot
GUEST
"$bin" exec dev -- sh -c 'sleep 5; cat note' > "$d/live" &
job=$!
"$bin" exec dev --tty -- sh -c 'echo changed > note'
wait "$job"
test "$(cat "$d/live")" = changed
revisions() {
  find "$ORTAM_STORE" -type f -path '*/env-dev/[0-9]*' | sort | head -1
}
before=$(revisions)
"$bin" exec dev -- sh -ec 'echo committed > durable; sync'
test "$(revisions)" != "$before"
names=$("$bin" ls)
test "$names" = "$(printf 'base\ndev')"
status=0
if ORTAM_HOME="$d/read" "$bin" run dev -- true; then exit 1; fi
mkdir "$d/isolate"
cp "$ORTAM_STORE/identity" "$d/isolate/"
ln -s "$ORTAM_STORE/blocks" "$d/isolate/blocks"
cp -R "$ORTAM_STORE/env-dev" "$d/isolate/"
recovery() {
  ORTAM_STORE="$d/isolate" ORTAM_HOME="$d/recovery" "$bin" "$@"
}
claim=$(recovery inspect dev | python3 -c 'import json,sys; print(json.load(sys.stdin)["recovery"])')
if recovery server recover dev || recovery server recover dev stale; then exit 1;fi
recovery server recover dev "$claim"
recovery inspect dev | python3 -c 'import json,sys; assert json.load(sys.stdin)["state"]=="stopped"'
if recovery server recover dev "$claim"; then exit 1;fi
recovery up dev
config recovery
test "$(recovery exec dev -- cat /opt/proof)" = original
test "$(recovery exec dev -- cat durable)" = committed
recovery stop dev
"$bin" save dev point
"$bin" inspect point | python3 -c 'import json,sys; assert json.load(sys.stdin)["config"]=={"memory":768,"internet":True,"cpus":1}'
marker=$(ORTAM_HOME="$d/read" "$bin" run point --discard -- sh -ec 'cat /opt/proof; exit 42') || status=$?
test "$status" = 42
test "$marker" = original
"$bin" ls >"$d/ls-out"
grep -Fx point "$d/ls-out"
if "$bin" save dev point; then exit 1; fi
if "$bin" stop dev point; then exit 1; fi
"$bin" exec dev -- sh -c 'echo later > note'
"$bin" save dev final
"$bin" stop dev
export ORTAM_HOME="$d/b"
find "$ORTAM_STORE" -type f | sort >"$d/before"
printf 'agent\000input\n' >"$d/input"
"$bin" run point --discard -- python3 -c '
import pathlib, sys
note = pathlib.Path("note")
assert note.read_text().strip() == "changed"
note.write_text("left")
sys.stdout.buffer.write(sys.stdin.buffer.read())
' <"$d/input" >"$d/output" &
left=$!
"$bin" run point --discard -- sh -es -- "agent's result" 2>"$d/error" <<'GUEST' &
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
sessions=$("$bin" ps)
test -z "$sessions"
code=0
"$bin" run missing --discard -- true || code=$?
test "$code" = 125
test -z "$(find "$ORTAM_HOME" -maxdepth 1 -name '.vm-*' -print)"
find "$ORTAM_STORE" -type f | sort | cmp "$d/before" -
if "$bin" up dev --from point; then exit 1; fi
if "$bin" up dev --from final; then exit 1; fi
"$bin" fork point earlier
"$bin" exec earlier -- sh -es <<'GUEST'
test "$(cat note)" = changed
test "$(cat /opt/proof)" = original
test "$(cat boot)" != "$(cat /proc/sys/kernel/random/boot_id)"
echo divergent > note
GUEST
"$bin" save earlier fork
"$bin" stop earlier
"$bin" up dev
config "$bin"
test "$(identity dev)" = "$original"
test "$session" != "$("$bin" __connect dev)"
if "$bin" __connect dev 8123 "$session"; then exit 1;fi
test "$("$bin" exec dev -- nproc)" = 1
test "$("$bin" exec dev -- cat note)" = later
"$bin" stop dev
"$bin" up earlier
test "$("$bin" exec earlier -- cat note)" = divergent
"$bin" exec earlier -- sh -ec 'echo proof > pending; sync'
chmod 500 "$ORTAM_STORE/blocks"
if "$bin" stop earlier 2>"$d/problem"; then exit 1; fi
grep -q 'retry ortam stop earlier' "$d/problem"
"$bin" ps >"$d/ps-out"
grep '^earlier[[:space:]].*unsaved' "$d/ps-out"
test -z "$(find "$ORTAM_HOME" -name memory)"
chmod 700 "$ORTAM_STORE/blocks"
"$bin" stop earlier 2>"$d/receipt"
grep -q '^Committed earlier ' "$d/receipt"
"$bin" run earlier -- sh -ec 'test "$(cat pending)" = proof'
"$bin" save point build
"$bin" run build -- sh -ec 'test "$(cat note)" = changed; echo one > note'
if "$bin" save point build; then exit 1; fi
code=0
ORTAM_HOME="$d/a" "$bin" run build -- sh -ec 'test "$(cat note)" = one; echo bad > note; exit 42' || code=$?
test "$code" = 42
ORTAM_HOME="$d/a" "$bin" run build -- sh -ec 'test "$(cat note)" = one; echo two > note'
test "$(find "$ORTAM_STORE/env-build" -type f | wc -l)" -eq 3
"$bin" up build
test "$("$bin" exec build -- cat note)" = two
python3 - "$bin" <<'PYTHON'
import os, pty, subprocess, sys
master, slave = pty.openpty()
for flags, expected in [(['--tty'], 0), ([], 1)]:
    result = subprocess.run([sys.argv[1], 'exec', 'build', *flags, '--', 'test', '-t', '0'], stdin=slave, timeout=30)
    assert result.returncode == expected
os.close(slave)
os.close(master)
PYTHON
code=0
"$bin" exec build -- sh -ec 'echo partial > note; sync; exit 42' || code=$?
test "$code" = 42
test "$("$bin" exec build -- cat note)" = partial
test "$(find "$ORTAM_STORE/env-build" -type f | wc -l)" -gt 3
"$bin" stop build
ORTAM_HOME="$d/a" "$bin" run build -- sh -ec 'test "$(cat note)" = partial'
for home in "$d/a" "$d/b"; do
  sessions=$(ORTAM_HOME="$home" "$bin" ps)
  test -z "$sessions"
  test -z "$(find "$home" -name '.vm-*' -print)"
done
"$bin" delete "dev@$original"
"$bin" delete "dev@$original"
"$bin" up dev
replacement=$(identity dev)
test "$replacement" != "$original"
if "$bin" delete "dev@$original"; then exit 1; fi
"$bin" exec dev -- true
"$bin" stop dev
if "$bin" delete "dev@$original"; then exit 1; fi
test "$(identity dev)" = "$replacement"
"$bin" delete "dev@$replacement"
echo PASS
