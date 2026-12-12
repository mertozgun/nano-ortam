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
if not Path('h/seed.template').exists():
    o('up','seed','--resumable','--cpus','1','--memory','768')
    o('exec','seed','--','sh','-ec','echo works >flag; python3 -V')
    o('template','seed')
    o('stop','seed')
for v in ['base','event','event','base']:
    run('cp','bin-'+v,'candidate')
    os.replace('candidate','ortam')
    tag=v+str(time.time_ns()%1000000)
    names=[tag+str(i) for i in range(8)]
    print('GROUP',tag)
    unit(tag,'fork','seed','--from-template',*names)
    c=group(tag)
    burst()
    time.sleep(8)
    watch('quiet',24)
    burst()
    for name in names:
        o('exec',name,'--','python3','-c',"import subprocess;subprocess.Popen(['python3','-c','import time; data=bytearray(64*1024**2)\\nwhile True:time.sleep(.01)'],stdin=-3,stdout=-3,stderr=-3,start_new_session=True)")
    watch('100hz',12)
    os.sync()
    reclaim(c)
    watch('post',10)
    burst()
    for name in names:o('stop',name)
    assert not o('ps')
    print('PASS',tag)
