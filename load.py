import os
from concurrent.futures import ThreadPoolExecutor
from pilot import guest, idle, probe, stat, vm, wave
from trial import release
from time import monotonic as now

print("CPUs", os.cpu_count(), stat())
vm("template", "seed")
vm("suspend", "seed", "rest")
assert not vm("ps")
idle("dormant")
names = []
for i in range(0, 160, 8):
    if stat()[-1] < 4200:
        print("memory guard", stat())
        break
    batch = ["active" + str(j) for j in range(i, i + 8)]
    t = now()
    vm("fork", "seed", "--from-template", *batch)
    names.extend(batch)
    with ThreadPoolExecutor(8) as pool:
        out = list(pool.map(probe, [(n, i + j + 2) for j, n in enumerate(batch)]))
    assert len({x[0] for x in out}) == 8
    print("work", len(names), now() - t, stat())
    n = len(names)
    if n in [32, 48, 64, 80, 96, 128, 160]:
        idle(n)
        wave(names, (n + 9) // 10, 10)
        if n <= 96:
            wave(names, n, 3)
release(names[64:])
names = names[:64]
idle("before_private")


def allocate(n):
    guest(
        n,
        "sudo",
        "systemd-run",
        "--quiet",
        "--unit=scratch",
        "python3",
        "-c",
        'import time; x=b"a"*(64<<20); time.sleep(300)',
    )
    guest(
        n,
        "sh",
        "-ec",
        'for i in $(seq 1 50); do if [ "$(systemctl show scratch.service --value -p MemoryCurrent)" -ge 67108864 ]; then exit 0; fi; sleep .1; done; exit 1',
    )


with ThreadPoolExecutor(4) as pool:
    list(pool.map(allocate, names))
idle("private")
wave(names, 7, 10)
release(names)
assert not vm("ps")
idle("done")
print("PASS")
