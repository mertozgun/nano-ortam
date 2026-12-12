from pilot import *
import random,threading,json
lock=threading.Lock()
active=0
slots=threading.Semaphore(6)
peak=0
def agent(i):
    global active,peak
    rng=random.Random(i+9203)
    name='wait'+str(i)
    sleep(rng.uniform(0,5))
    results=[]
    for step in range(6):
        if step:sleep(rng.uniform(3,7))
        with lock:
            active+=1
            peak=max(active,peak)
        arrival=now()
        with slots: ident,_=probe((name,1000*i+step))
        t=now()-arrival
        with lock:active-=1
        results.append((ident,t))
    assert len({x[0] for x in results})==1
    return results
def test(n):
    global peak
    peak=0
    start=now()
    with ThreadPoolExecutor(n) as pool:
        out=list(pool.map(agent,range(n)))
    elapsed=now()-start
    assert len({row[0][0] for row in out})==n
    times=sorted(t for row in out for _,t in row)
    print(json.dumps(dict(workers=n,n=len(times),seconds=elapsed,peak=peak,active=sum(times)/elapsed,p50=statistics.median(times),p95=times[math.ceil(.95*len(times))-1],p99=times[math.ceil(.99*len(times))-1],slow=sum(t>1 for t in times),raw=[round(x,4) for x in times])))
names=[]
for cap in [64,80]:
    for k in range(len(names),cap,8):
        batch=['wait'+str(i) for i in range(k,k+8)]
        vm('fork','seed','--from-template',*batch)
        names+=batch
    idle(cap,10)
    test(cap)
with ThreadPoolExecutor(8) as pool:list(pool.map(lambda n:vm('stop',n),names))
assert not vm('ps')
idle(0,10)
print('PASS')
