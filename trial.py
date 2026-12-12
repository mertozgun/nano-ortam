from pilot import *

home = Path(os.environ["ORTAM_HOME"])


def worker_sets(names):
    paths = [
        Path(json.loads((home / (n + ".live")).read_text())["dir"]) / "memory"
        for n in names
    ]
    files = {p.stat().st_ino: p.stat().st_blocks * 512 for p in paths}
    return len(files), round(sum(files.values()) / 2**20, 2)


def release(names):
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda n: vm("stop", n), names))


def measure(mode, count):
    names = []
    print("MODE", mode, count)
    for i in range(0, count, 4):
        new = ["job" + str(k) for k in range(i, i + 4)]
        t = now()
        vm("fork", "seed", mode, *new)
        ready = now() - t
        with ThreadPoolExecutor(4) as pool:
            out = list(pool.map(probe, [(n, i + j + 2) for j, n in enumerate(new)]))
        assert len({x[0] for x in out}) == 4
        names.extend(new)
        print(
            "batch",
            mode,
            len(names),
            round(ready, 3),
            round(now() - t, 3),
            *worker_sets(names),
        )
        if len(names) in [4, 16, 32, 64, 80, 96, 112, 128]:
            idle(len(names))
            wave(names, math.ceil(len(names) / 10), 10)
            if len(names) <= 32:
                wave(names, len(names), 3)
        if stat()[-1] < max(3000, initial / 5):
            break
    print("all", mode, len(names), *worker_sets(names))
    if len(names) >= 64:
        wave(names, 8, math.ceil(len(names) / 8))
    release(names)
    idle("released")


if __name__ == "__main__":
    import json

    initial = stat()[-1]
    print("cpu", os.cpu_count(), "available", initial)
    if sys.argv[1] == "both":
        measure("--ephemeral", int(sys.argv[2]))
    t = now()
    vm("template", "seed")
    print("capture", now() - t)
    t = now()
    vm("suspend", "seed", "rest")
    print("park", now() - t)
    assert not vm("ps")
    idle("parked")
    wave_count = int(sys.argv[3])
    measure("--from-template", wave_count)
    assert not vm("ps")
    t = now()
    vm("resume", "seed", "rest")
    probe(("seed", 999))
    print("resume-work", now() - t)
    vm("stop", "seed", "done")
    print("PASS")
