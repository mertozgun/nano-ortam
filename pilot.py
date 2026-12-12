from concurrent.futures import ThreadPoolExecutor
from time import monotonic as now, sleep
from pathlib import Path
import os, subprocess, sys, statistics, math


def vm(*args, body=None):
    r = subprocess.run(
        ["ortam", *args], input=body or b"", stdout=subprocess.PIPE, timeout=420
    )
    r.check_returncode()
    return r.stdout.strip()


def guest(n, *args, body=None):
    return vm("exec", n, "--", *args, body=body)


def stat():
    fields = Path("/proc/stat").read_text().splitlines()[0].split()[1:]
    cpu = sum(int(fields[i]) for i in [0, 1, 2, 5, 6]) / os.sysconf("SC_CLK_TCK")
    m = {
        r.split(":")[0]: int(r.split()[1]) // 1024
        for r in Path("/proc/meminfo").read_text().splitlines()
    }
    pss = private = tasks = 0
    for p in Path("/proc").glob("[0-9]*/comm"):
        try:
            if not p.read_text().startswith("qemu-system-"):
                continue
            v = (p.parent / "smaps_rollup").read_text()
            tasks += 1
            for line in v.splitlines():
                if line.startswith("Pss:"):
                    pss += int(line.split()[1])
                if line.startswith("Private_Dirty:"):
                    private += int(line.split()[1])
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            pass
    return now(), cpu, tasks, pss // 1024, private // 1024, m["MemAvailable"]


def idle(label, t=5):
    a = stat()
    sleep(t)
    b = stat()
    print(
        "idle",
        label,
        "cores",
        round((b[1] - a[1]) / (b[0] - a[0]), 3),
        "qemus pss private avail",
        *b[2:],
        flush=True,
    )


setup = b"""set -eu
mkdir -p code
cd code
for i in $(seq 1 128); do printf 'def scale(x):\\n    return x * %s\\n' "$i" > m$i.py; done
printf 'import m73,sys\\nassert m73.scale(12)==12*int(sys.argv[1])\\n' >test.py
sync
"""
work = """set -eu
cd code
test "$(grep -l 'def scale' m*.py | wc -l)" = 128
printf 'def scale(x):\\n    return x * %s\\n' "$1" >m73.py
rm -f __pycache__/m73*.pyc
python3 test.py "$1"
cat /run/ortam-id
"""


def probe(x):
    n, i = x
    t = now()
    id = guest(n, "sh", "-c", work, "_", str(i))
    assert len(id) == 32
    return id, now() - t


def wave(names, count, rounds):
    times = []
    seen = {}
    with ThreadPoolExecutor(count) as pool:
        for k in range(rounds):
            t = now()
            group = [names[(k * count + i) % len(names)] for i in range(count)]
            out = list(
                pool.map(probe, [(n, 100 * k + i + 1) for i, n in enumerate(group)])
            )
            for n, (ident, lat) in zip(group, out):
                assert seen.setdefault(n, ident) == ident
                times.append(lat)
            assert len(set(seen.values())) == len(seen)
            print(
                "wave",
                len(names),
                count,
                k,
                round(now() - t, 3),
                [round(x, 3) for _, x in out],
                flush=True,
            )
    print(
        "summary",
        len(names),
        count,
        len(times),
        round(statistics.median(times), 3),
        round(sorted(times)[math.ceil(0.95 * len(times)) - 1], 3),
        flush=True,
    )


if __name__ == "__main__":
    guest("seed", "sh", "-s", body=setup)
    idle("seed")
    wave(["seed"], 1, 5)
