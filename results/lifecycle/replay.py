from pilot import *
import shutil
gaps=list(map(float,Path("waits.txt").read_text().split()))
names=['mac'+str(i) for i in range(8)]
guest('seed','sh','-s',body=setup)
vm('template','seed')
vm('stop','seed','prepared')
assert not vm('ps')
for i in [0,4]:
    assert shutil.disk_usage(os.environ['ORTAM_HOME']).free>1800000000
    vm('fork','seed','--from-template',*names[i:i+4])
def usage():
    r=subprocess.check_output(['ps','-axo','comm=,time=']).decode()
    def total(s):
        return sum(sum(float(x)*60**i for i,x in enumerate(reversed(line.split()[-1].split(':')))) for line in r.splitlines() if s in line)
    return total('qemu-system'),total('/ortam')
def agent(i):
    name=names[i]
    ident=probe((name,0))[0]
    prev=0
    times=[]
    for step in range(32):
        gap=gaps[i*32+step]
        sleep(gap)
        n=100*i+step+1
        t=now()
        out=guest(name,'sh','-c','set -e; (cd code && python3 test.py "$2"); '+work,'_',str(n),str(prev))
        lat=now()-t
        assert out==ident
        prev=n
        times.append(lat)
        print("turn",i,step,gap,round(lat,5),flush=True)
    return ident,times
print("idle",now(),usage())
sleep(20)
print("active",now(),usage())
with ThreadPoolExecutor(8) as pool:
    out=list(pool.map(agent,range(8)))
print("end",now(),usage())
assert len({x[0] for x in out})==8
times=sorted(x for _,ts in out for x in ts)
print('result',len(times),statistics.median(times),times[math.ceil(.95*len(times))-1],max(times))
for n in names: vm('stop',n)
assert not vm('ps')
print('PASS')
