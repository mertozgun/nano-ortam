set -euo pipefail
bin=$PWD/$1/ortam
d=$(mktemp -d)
export ORTAM_HOME=$d/h ORTAM_STORE=$d/store ORTAM_KEY_FILE=$d/key
openssl rand -hex 32 >"$ORTAM_KEY_FILE"
trap 'find "$d" -name "*.log" -exec tail -8 {} \;' ERR
"$bin" import base debian.qcow2
check_clean() {
  for i in {1..50}; do
    if ! sudo find /proc/[0-9]*/fd -lname '/memfd:ortam-ram*' -print 2>/dev/null | grep . && ! grep -F "$d" /proc/self/mountinfo && ! pgrep -u "$USER" -f '^qemu-system|^nbdfuse'; then
      echo 'RAM descriptors, QEMU, nbdfuse and mounts clean'
      return
    fi
    sleep .2
  done
  return 1
}
check_ram() {
  local expected=$1
  local files=("$ORTAM_HOME"/.vm-*/memory)
  test "${#files[@]}" = "$expected"
  for f in "${files[@]}"; do
    if [[ ${ORTAM_MEMFD-unset} == 1 ]]; then
      test "$(readlink "$(readlink "$f")")" = '/memfd:ortam-ram (deleted)'
    else
      test "${ORTAM_MEMFD-unset}" = unset
      test ! -L "$f"
      test -f "$f"
    fi
  done
  echo "checked $expected RAM files with ORTAM_MEMFD=${ORTAM_MEMFD-unset}"
}
if [[ $# == 2 ]]; then
  sudo systemd-run --unit=ramvictim --scope -p MemoryMax=1500M -p MemorySwapMax=0 sudo -u "$USER" env ORTAM_MEMFD="$ORTAM_MEMFD" ORTAM_HOME="$ORTAM_HOME" ORTAM_STORE="$ORTAM_STORE" ORTAM_KEY_FILE="$ORTAM_KEY_FILE" "$bin" up dev --memory 768 --internet --cpus 1
  check_ram 1
  "$bin" exec dev -- sh -ec 'echo committed > durable; sync'
  cg=/sys/fs/cgroup/system.slice/ramvictim.scope
  cat "$cg/memory.current"
  sudo sh -c 'echo 1 > "$1/memory.oom.group"; echo 67108864 > "$1/memory.max"' sh "$cg"
  for i in {1..50}; do
    if [[ ! -e $cg/memory.events ]]; then break; fi
    cat "$cg/memory.events"
    sleep .2
  done
  sudo journalctl -k | grep -i 'oom.*ramvictim'
  check_clean
  export ORTAM_HOME=$d/recovery
  sudo systemd-run --scope -p MemoryMax=1500M -p MemorySwapMax=0 sudo -u "$USER" env ORTAM_MEMFD="$ORTAM_MEMFD" ORTAM_HOME="$ORTAM_HOME" ORTAM_STORE="$ORTAM_STORE" ORTAM_KEY_FILE="$ORTAM_KEY_FILE" "$bin" up dev --recover
  check_ram 1
  test "$("$bin" exec dev -- cat durable)" = committed
  echo 'Recovered synced write after cgroup OOM'
  "$bin" stop dev
  check_clean
  exit
fi
cg=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
sample() {
  echo "$1 $cg"
  cat "$cg"/memory.{current,peak,max,high,events,pressure}
  grep -E '^(anon|file|shmem|file_dirty) ' "$cg/memory.stat"
}
sample "$1"
test "$(cat "$cg/memory.max")" = 3221225472
"$bin" up dev --memory 768 --internet --cpus 1
"$bin" exec dev -- sh -ec 'echo start > branch; cat /proc/sys/kernel/random/boot_id > before; sync'
"$bin" fork dev --internet one two three
find "$ORTAM_HOME" -name memory -ls
check_ram 4
for vm in dev one two three; do
  "$bin" exec "$vm" -- sh -ec 'test "$(cat branch)" = start; echo "$0" > branch; sync; python3 -c "import time; data=bytearray(192<<20); time.sleep(3)"' "$vm" &
  jobs_list+=("$!")
done
for pid in "${jobs_list[@]}"; do wait "$pid"; done
sample fanout
for vm in one two three dev; do
  "$bin" suspend "$vm"
  "$bin" up "$vm"
  "$bin" exec "$vm" -- cmp before /proc/sys/kernel/random/boot_id
  test "$("$bin" exec "$vm" -- cat branch)" = "$vm"
  "$bin" stop "$vm"
done
test -z "$("$bin" ps)"
check_clean
sample stopped
grep -qx 'oom_kill 0' "$cg/memory.events"
