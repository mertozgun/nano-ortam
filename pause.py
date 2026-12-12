from wait import *
from concurrent.futures import ThreadPoolExecutor
def detail(c):
    summary={}
    for pid in (c/'cgroup.procs').read_text().split():
        d=Path('/proc')/pid
        name=(d/'comm').read_text().strip()
        if 'ortam' in name:name='ortam'
        a=summary.setdefault(name,[0,0,0,0])
        a[0]+=1
        a[1]+=int((d/'schedstat').read_text().split()[0])
        a[2]+=int((d/'schedstat').read_text().split()[2])
        a[3]+=int(next(x.split()[1] for x in (d/'smaps_rollup').read_text().splitlines() if x.startswith('Pss:')))
    return summary
def watch(label,duration):
    before=detail(c)
    start=now()
    idle(label,c,duration)
    after=detail(c)
    elapsed=now()-start
    for name,(n,ns,runs,kib) in after.items():
        print(label,name,n,'main thread ms/s, schedules/s, process PSS MiB',round((ns-before[name][1])/1e6/elapsed,3),round((runs-before[name][2])/elapsed,1),round(kib/1024,1))
def call(name):
    t=now()
    assert o('exec',name,'--','cat','flag')=='works'
    return round(1000*(now()-t),2)
def burst():
    with ThreadPoolExecutor(8) as pool:
        print('burst ms',sorted(pool.map(call,names)))
for version in ['shared','copy','copy','shared']:
    run('cp','bin-'+version,'candidate')
    os.replace('candidate','ortam')
    tag=version+str(time.time_ns()%1000000)
    names=[tag+str(i) for i in range(6)]
    print('GROUP',tag)
    o('up',tag,'--cpus','1','--memory','768')
    o('exec',tag,'--','sh','-ec','echo works >flag; python3 -V')
    o('template',tag)
    o('stop',tag)
    t=now()
    unit(tag,'fork',tag,'--from-template',*names)
    c=group(tag)
    burst()
    print('first all',now()-t)
    watch('quiet',16)
    def work(name):
        o('exec',name,'--','python3','-c','import hashlib; b=bytearray(192*1024*1024); assert len(hashlib.sha256(b).digest())==32; open("mine","w").write("'+name+'")')
    with ThreadPoolExecutor(6) as pool:list(pool.map(work,names))
    time.sleep(10)
    watch('after',18)
    for i in range(4):burst()
    for name in names:
        assert o('exec',name,'--','cat','mine')==name
        o('stop',name)
    assert not o('ps')
    print('PASS',tag)
