set -eu
sudo systemd-run --scope --unit=ramprobe -p MemoryMax=3G -p MemoryHigh=1250M -p MemorySwapMax=0 sudo -u "$USER" bash limits.sh candidate &
pid=$!
cg=/sys/fs/cgroup/system.slice/ramprobe.scope
for i in {1..18}; do
  sleep 5
  if ! test -d "$cg"; then break; fi
  date -u
  cat "$cg"/memory.{current,peak,max,high,events,pressure}
  grep -E '^(anon|file|shmem|file_dirty) ' "$cg/memory.stat"
done
if test -d "$cg"; then
  sudo systemctl set-property --runtime ramprobe.scope MemoryHigh=2G
  cat "$cg/memory.high"
fi
wait "$pid"
