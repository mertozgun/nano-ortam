from threading import Lock
from pilot import *
import random, json
from observe import observe

n = int(sys.argv[1])
names = ["worker" + str(i) for i in range(n)]
output_lock = Lock()
workload = """import json,sqlite3,sys
agent,turn=map(int,sys.argv[1:])
db=sqlite3.connect('journal.db')
db.execute("create table if not exists turns (step integer primary key, agent integer, body text)")
assert db.execute("select count(*) from turns").fetchone()==(turn,)
assert db.execute("select count(*) from turns where agent<>?",(agent,)).fetchone()==(0,)
db.execute("insert into turns values (?,?,?)",(turn,agent,json.dumps(list(range(1024)))))
db.commit()
assert db.execute("pragma quick_check").fetchone()==("ok",)
"""
guest("seed", "sh", "-c", "cat >journal.py", body=workload.encode())
vm("template", "seed")
vm("suspend", "seed", "rest")
assert not vm("ps")
idle("parked")
for k in range(0, n, 4):
    vm("fork", "seed", "--from-template", *names[k : k + 4])
idle("warm", 20)


def agent(i):
    rng = random.Random(i)
    name = names[i]
    ident = None
    for step in range(72):
        if step:
            sleep(rng.uniform(3, 7))
        t = now()
        try:
            code = 'set -e; python3 journal.py "$2" "$3"; ' + work
            out = guest(
                name, "sh", "-c", code, "_", str(1000 * i + step), str(i), str(step)
            )
            assert len(out) == 32
            if ident is None:
                ident = out
            assert ident == out
            latency = round(now() - t, 5)
            with output_lock:
                print("turn", i, step, latency, flush=True)
        except Exception:
            observe(name)
            raise
    return ident


t = now()
with ThreadPoolExecutor(n) as pool:
    ids = list(pool.map(agent, range(n)))
assert len(set(ids)) == n
print("elapsed", now() - t)
idle("after")
wave(names, n, 5)
with ThreadPoolExecutor(4) as pool:
    list(pool.map(lambda name: vm("stop", name), names))
assert not vm("ps")
idle("done")
print("SOAK PASS")
