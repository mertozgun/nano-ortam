./old import base debian.qcow2
./old up seed --resumable --memory 768 --cpus 1
./old exec seed -- sh -ec 'python3 - <<PY
import random
r=random.Random(1971)
with open("project","wb") as f:
 for i in range(256):f.write(r.randbytes(1024*1024))
PY
sha256sum project > digest; sync; echo 3 | sudo tee /proc/sys/vm/drop_caches; cat digest'
./old template seed
du -k "$ORTAM_HOME/seed.template/overlay"
./old stop seed prepared
df -h .
