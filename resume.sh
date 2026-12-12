#!/bin/sh
set -eu
bin=${BIN:-target/release/ortam}
image=${1:?pass a Debian genericcloud qcow2}
d=$(mktemp -d)
export ORTAM_HOME="$d/h" ORTAM_STORE="$d/store" ORTAM_KEY_FILE="$d/key"
cleanup() {
  result=$?
  "$bin" stop dev >/dev/null 2>&1 || true
  if [ "$result" -ne 0 ]; then find "$d" -name '*.log' -exec tail -20 {} \; ; fi
  rm -rf "$d"
}
trap cleanup EXIT
openssl rand -hex 32 >"$ORTAM_KEY_FILE"
"$bin" import base "$image"
"$bin" up dev --resumable
"$bin" exec dev -- sh -es <<'GUEST'
cat /proc/sys/kernel/random/boot_id > before
sudo systemd-run --quiet --unit=proof python3 -c 'import os,socket
s=socket.socket()
s.bind(("127.0.0.1",4242))
s.listen()
n=os.urandom(16).hex()
i=0
while True:
 c,_=s.accept()
 i+=1
 c.sendall(f"{os.getpid()} {n} {i}".encode())
 c.close()'
GUEST
ask() {
  "$bin" exec dev -- python3 -c 'import socket; print(socket.create_connection(("127.0.0.1",4242)).recv(100).decode())'
}
for i in $(seq 1 10); do
  if first=$(ask); then break; fi
  test "$i" -lt 10
  sleep 1
done
test "${first##* }" = 1
if "$bin" suspend dev base; then exit 1; fi
check_clock() {
  guest=$("$bin" exec dev -- date +%s)
  diff=$(($(date +%s) - guest))
  test "$diff" -lt 3 && test "$diff" -gt -3 || exit 1
}
"$bin" exec dev -- sudo date -u -s '20 seconds ago' >/dev/null
"$bin" exec dev -- sync
mv "$ORTAM_STORE/blocks" "$d/held"
touch "$ORTAM_STORE/blocks"
if "$bin" suspend dev failed; then exit 1; fi
unlink "$ORTAM_STORE/blocks"
mv "$d/held" "$ORTAM_STORE/blocks"
test ! -e "$ORTAM_STORE/saves/failed"
check_clock
"$bin" exec dev -- cmp before /proc/sys/kernel/random/boot_id
for n in 2 3; do
  "$bin" exec dev -- sh -c "echo $n > sequence"
  "$bin" suspend dev "point$n"
  test -z "$("$bin" ps)"
  if "$bin" exec dev -- true; then exit 1; fi
  if [ "$n" = 2 ]; then
    openssl rand -hex 32 >"$d/wrong"
    if ORTAM_KEY_FILE="$d/wrong" "$bin" resume dev point2; then exit 1; fi
    sleep 4
  fi
  "$bin" resume dev "point$n"
  test "$(ask)" = "${first% *} $n"
  test "$("$bin" exec dev -- cat sequence)" = "$n"
  "$bin" exec dev -- cmp before /proc/sys/kernel/random/boot_id
  check_clock
done
"$bin" stop dev final
if "$bin" resume dev point2; then exit 1; fi
"$bin" up dev --from point2
test "$("$bin" exec dev -- cat sequence)" = 2
if "$bin" exec dev -- cmp before /proc/sys/kernel/random/boot_id; then exit 1; fi
"$bin" stop dev
echo PASS
