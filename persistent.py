import concurrent.futures as cf
import threading,monitor,atexit
import json, os, secrets, shutil, subprocess as sp, sys, tempfile, time
from pathlib import Path as P

root=P(tempfile.mkdtemp(dir='/tmp'))
scratch=P(os.getenv('SCRATCH',root))
def filesystem(d):
    return sp.check_output(['findmnt','-n','-o','FSTYPE','-T',str(d)]).decode().strip()
assert filesystem(root) in ('ext4','xfs','btrfs')
assert 'SCRATCH' not in os.environ or filesystem(scratch)=='tmpfs'
print('Encrypted store filesystem',filesystem(root),'home filesystem',filesystem(scratch))
threading.Thread(target=monitor.monitor,args=(scratch,),daemon=True).start()
atexit.register(monitor.logs,scratch)
key=root/'key'
key.write_text(secrets.token_hex(32))
os.environ['ORTAM_KEY_FILE']=str(key)
clock=time.monotonic
store=root/'empty'
binary='native'

def use(label,program):
    global store,binary
    binary=program
    store=root/label
    os.environ.update(ORTAM_HOME=str(scratch/(label+'-home')),ORTAM_STORE=str(store))

def run(*a,**kw):
    return sp.check_output([binary,*a],timeout=240,**kw)

def command(n,*a,**kw):
    if binary=='native':
        return sp.check_output(a,cwd=root/n,timeout=240,**kw)
    return run('exec',n,'--',*a,**kw)

def cpu():
    v=list(map(int,P('/proc/stat').read_text().splitlines()[0].split()[1:]))
    return (sum(v[:3])+sum(v[5:8]))/os.sysconf('SC_CLK_TCK')

def footprint():
    pss=0
    for p in P('/proc').glob('[0-9]*'):
        try:
            if (p/'comm').read_text().strip().startswith(('qemu-system','old','new','ramvm','nbdfuse','ortam')):
                pss+=int((p/'smaps_rollup').read_text().split('Pss:')[1].split()[0])
        except OSError:
            pass
    stats={}
    if store.is_dir():
        for d in store.iterdir():
            if d.is_dir():
                sizes=[]
                for f in d.iterdir():
                    try:
                        sizes.append(f.stat())
                    except FileNotFoundError:
                        pass
                stats[d.name]=[len(sizes),sum(s.st_size for s in sizes),sum(s.st_blocks*512 for s in sizes)]
    return dict(pss_kib=pss,available_kib=int(P('/proc/meminfo').read_text().split('MemAvailable:')[1].split()[0]),storage=stats)

def batch(names,label,fn):
    def one(n):
        start=clock()
        output=fn(n)
        return clock()-start,output.decode() if isinstance(output,bytes) else output
    start=clock()
    print('start',binary,len(names),label,start)
    with open('results-times.jsonl','a') as f:
        print(json.dumps([binary,len(names),label,start]),file=f)
    before=cpu()
    with cf.ThreadPoolExecutor(len(names)) as pool:
        results=list(pool.map(one,names))
    wall=clock()-start
    used=cpu()-before
    info=footprint()
    row=dict(program=binary,count=len(names),task=label,wall=wall,cpu=used,results=results,**info)
    with open('results.jsonl','a') as f:
        print(json.dumps(row),file=f)
    print(binary,len(names),label,round(wall,3),'cores',round(used/wall,3),'pssMiB',info['pss_kib']//1024,'storageMiB',sum(x[1] for x in info['storage'].values())//1048576)
    return [v for _,v in results]

def prepare():
    run('import','base','debian.qcow2')
    run('up','prep','--ephemeral','--internet','--memory','1536')
    command('prep','sh','-ec','sudo apt-get update -qq && sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends git gcc libc6-dev make python3-pip >/dev/null && sudo apt-get clean')
    command('prep','tar','xf','-',input=P('kit.tar').read_bytes())
    run('stop','prep','tools')

def memory(count,resumed=False):
    files=list(P(os.environ['ORTAM_HOME']).glob('.vm-*/memory'))
    assert len(files)==count
    for f in files:
        if resumed:
            assert os.readlink(f)=='pages/memory'
            continue
        assert f.is_symlink()==(binary=='./ramvm')
        if f.is_symlink():
            link=os.readlink(f)
            assert link.startswith('/proc/') and '/fd/' in link
            assert os.readlink(link).startswith('/memfd:ortam-ram')
            assert os.path.samefile('/proc/'+link.split('/')[2]+'/exe',binary)
    print(binary,'verified guest memory',count)

def trial(count):
    names=['agent'+str(i) for i in range(count)]
    def task(label,fn):
        return batch(names,label,fn)
    def boot(n):
        run('up',n,'--internet','--from','tools','--memory','1024','--cpus','2')
        return command(n,'cat','/proc/sys/kernel/random/boot_id')
    if binary=='native':
        for n in names:
            shutil.copytree('kit',root/n)
    else:
        ids=task('boot',boot)
        assert len(set(ids))==count
        memory(count)
        assert sp.check_output(['ps','-C','qemu-system-x86_64','-o','args=']).count(b'-accel kvm')==count
    task('setup',lambda n:command(n,'python3','dev.py','setup'))
    for i in range(3):
        task('read',lambda n:len(command(n,'cat','z/zlib.h')))
        task('rebuild',lambda n:command(n,'sh','-ec','cd z && echo >>crc32.c && make -j2 >/dev/null && make test'))
        task('wal100',lambda n:command(n,'python3','dev.py','db'))
    task('idle',lambda n:time.sleep(15))
    if binary=='native':
        for n in names:
            shutil.rmtree(root/n)
        return
    def wake(n):
        run('up',n)
        return command(n,'cat','/proc/sys/kernel/random/boot_id')
    for i in range(3):
        task('suspend',lambda n:run('suspend',n))
        assert task('wake',wake)==ids
        memory(count,resumed=True)
        task('verify',lambda n:command(n,'python3','-c',"import sqlite3; c=sqlite3.connect('tasks.db'); assert c.execute('select count(*) from t').fetchone()==(300,); assert c.execute('pragma integrity_check').fetchone()==('ok',)"))
    task('stop',lambda n:run('stop',n))

use('seed','./old')
batch(['prep'],'prepare',lambda _:prepare())
seed=store
failed=[]
for count in map(int,os.getenv('COUNTS','1,4,8').split(',')):
    use('empty','native')
    trial(count)
    programs=sys.argv[1:]
    for program in (programs if count!=4 else programs[::-1]):
        use(P(program).name+str(count),program)
        shutil.copytree(seed,store,copy_function=os.link)
        try:
            trial(count)
        except Exception:
            import traceback,signal
            traceback.print_exc()
            failed.append(program)
            for proc in P('/proc').glob('[0-9]*'):
                try:
                    if os.path.samefile(proc/'exe',binary) or (proc/'cwd').resolve().is_relative_to(os.environ['ORTAM_HOME']):
                        os.kill(int(proc.name),signal.SIGKILL)
                except OSError:
                    pass
            time.sleep(3)
        else:
            shutil.rmtree(store)
        os.sync()
        time.sleep(5)
assert not failed,failed
