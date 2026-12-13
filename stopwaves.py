import os,time,json,threading,subprocess as sp,tempfile,concurrent.futures as cf,collections
from pathlib import Path as P
import monitor
root=P(tempfile.mkdtemp())
home=root/'stop-home'
os.environ['ORTAM_HOME']=str(home)
if os.environ['ORTAM_MEMFD']=='0':del os.environ['ORTAM_MEMFD']
threading.Thread(target=monitor.monitor,args=(root,),daemon=True).start()

def run(*a,timeout=240):
    return sp.check_output(['./ramvm',*a],timeout=timeout).decode().strip()

def guest(n,script):
    return run('exec',n,'--','sh','-ec',script)

def live(n):
    return json.loads((home/(n+'.live')).read_text())

def track(names,dirs,done,start):
    marks=['shutdown','power off','power-off','power down','stopping','failed','timed out','blocked for more','watchdog','panic','deactivated','reboot:']
    with open('results-stop.jsonl','a') as log:
        while not done.is_set():
            states={}
            for n in names:
                try:
                    state=live(n)['state']
                except (OSError,ValueError):
                    continue
                try:
                    raw=(dirs[n]/'boot.log').read_text(errors='replace').lower()
                    states[n]=[state,len(raw),{m:raw.count(m) for m in marks if m in raw},(home/(n+'.log')).stat().st_size]
                except OSError:
                    pass
            waits={}
            for p in P('/proc').glob('[0-9]*'):
                try:
                    proc=(p/'comm').read_text().strip()
                    if not proc.startswith(('ramvm','qemu-system','nbdfuse','ssh')):continue
                    cwd=(p/'cwd').resolve()
                    label=next((n for n,d in dirs.items() if cwd==d),'other')
                    cmd=(p/'cmdline').read_bytes().split(b'\0')
                    if label=='other':
                        label=next((n for n in names if n.encode() in cmd),'other')
                    w=collections.Counter()
                    for thread in (p/'task').iterdir():
                        w[(thread/'wchan').read_text().strip()]+=1
                    cpu=(p/'stat').read_text().split()[13:15]
                    waits[p.name]=[proc,label,w,cpu]
                except OSError:
                    pass
            row=[names[0],round(time.monotonic()-start,2),states,waits]
            print(json.dumps(row),file=log,flush=True)
            if row[1]>25:print('at',row[1],states)
            done.wait(3)

def wave(i):
    names=['w'+str(i)+'a'+str(j) for j in range(8)]
    def batch(label,fn):
        start=time.monotonic()
        def execute(n):
            t=time.monotonic()
            result=fn(n)
            print(i,label,n,round(time.monotonic()-t,3))
            return result
        with cf.ThreadPoolExecutor(8) as pool:
            result=list(pool.map(execute,names))
        print('batch',i,label,round(time.monotonic()-start,3))
        return result
    batch('fork',lambda n:run('fork','parent',n))
    def check(n):
        assert live(n)['balloon']
        assert guest(n,'cat /proc/sys/kernel/random/boot_id')==boot
        assert os.readlink(P(live(n)['dir'])/'memory')=='pages/memory'
        assert guest(n,'cat marker')==n
    batch('write',lambda n:guest(n,'echo '+n+' >marker; sync'))
    for cycle in range(2):
        batch('suspend',lambda n:run('suspend',n))
        batch('wake',lambda n:run('up',n))
        batch('verify',check)
    dirs={n:P(live(n)['dir']) for n in names}
    done=threading.Event()
    thread=threading.Thread(target=track,args=(names,dirs,done,time.monotonic()))
    thread.start()
    try:
        batch('stop',lambda n:run('stop',n))
    finally:
        done.set()
        thread.join()
    assert not run('ps')
    assert all(not d.exists() for d in dirs.values())

try:
    run('import','base','debian.qcow2')
    run('up','parent','--internet','--memory','1024','--cpus','2')
    assert (P(live('parent')['dir'])/'memory').is_symlink()==('ORTAM_MEMFD' in os.environ)
    boot=guest('parent','cat /proc/sys/kernel/random/boot_id')
    run('suspend','parent')
    for i in range(3):wave(i)
    print('PASS')
finally:
    monitor.logs(root)
