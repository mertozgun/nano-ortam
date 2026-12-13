import concurrent.futures as cf
import json, os, secrets, shutil, subprocess as sp, sys, tempfile, threading, time
from pathlib import Path as P
import monitor

clock = time.monotonic
order = sys.argv[1]
reverse = order == 'ephemeral-first'
assert order in ('persistent-first', 'ephemeral-first', 'calibrate') and os.environ['ORTAM_MEMFD'] == '1'
root = P(tempfile.mkdtemp(dir='/tmp'))
assert sp.check_output(['findmnt','-n','-o','FSTYPE','-T',root]).strip() in (b'ext4',b'xfs',b'btrfs')
key = root/'key'
key.write_text(secrets.token_hex(32))
os.environ['ORTAM_KEY_FILE'] = str(key)
threading.Thread(target=monitor.monitor,args=(root,),daemon=True).start()

def use(label, seed=None):
    global store,home
    home,store = root/(label+'-home'),root/(label+'-store')
    os.environ.update(ORTAM_HOME=str(home), ORTAM_STORE=str(store))
    if seed:
        shutil.copytree(seed,store,copy_function=os.link)

def cli(*args, **kw):
    return sp.check_output(['./ramvm',*args],timeout=240,**kw).decode().strip()

def guest(n,*args,**kw):
    if mode=='native':
        return sp.check_output(args,cwd=root/n,timeout=240,**kw).decode().strip()
    return cli('exec',n,'--',*args,**kw)

def shell(n,script):
    return guest(n,'sh','-ec',script)

def live(n):
    return json.loads((home/(n+'.live')).read_text())

def qemus():
    result={}
    for p in P('/proc').glob('[0-9]*'):
        try:
            if (p/'comm').read_text().startswith('qemu-system'):
                result[os.readlink(p/'cwd')]=(p/'cmdline').read_bytes().split(b'\0')
        except OSError:
            pass
    return result

def backing(names,online,source):
    nodes=qemus()
    seen=set()
    for n in names:
        info=live(n)
        assert info['ephemeral']==(mode!='persistent') and info['balloon']==online
        assert info['memory']==1024 and info['cpus']==2
        args=nodes[info['dir']]
        assert b'kvm' in args and any((b'restrict=off,' if online else b'restrict=on,') in arg for arg in args)
        path=P(info['dir'])/'memory'
        if source=='cold' and mode=='ephemeral':
            assert not path.exists()
            kind='anonymous'
        elif source=='asleep':
            assert os.readlink(path)=='pages/memory'
            kind='demand-paged'
        elif not online and mode!='persistent':
            assert any(b'share=off,readonly=on,rom=off' in arg for arg in args)
            assert path.stat().st_nlink>=len(names)
            if mode=='template':
                assert path.samefile(home/'project.template'/'memory')
            kind='private'
        else:
            assert os.readlink(os.readlink(path)).startswith('/memfd:ortam-ram')
            kind='memfd'
        seen.add(kind)
    assert len(seen)==1
    print('KVM verified',case,kind)

def allocated(folder):
    objects=logical=physical=0
    visited=set()
    for directory,_,files in os.walk(folder):
        for name in files:
            try: s=(P(directory)/name).lstat()
            except OSError: continue
            if (s.st_dev,s.st_ino) in visited: continue
            visited.add((s.st_dev,s.st_ino))
            objects+=1
            logical+=s.st_size
            physical+=s.st_blocks*512
    return [objects,logical,physical]

def footprint():
    processes={}
    for proc in P('/proc').glob('[0-9]*'):
        try:
            name=(proc/'comm').read_text().strip()
            if name.startswith(('qemu-system','ramvm','nbdfuse')):
                kib=int((proc/'smaps_rollup').read_text().split('Pss:')[1].split()[0])
                processes[name]=processes.get(name,0)+kib
        except OSError: pass
    return dict(pss=processes,store=allocated(store),scratch=allocated(home))

def counters():
    s=monitor.sample(root)
    cpu=s['cpu']
    disks={k:v[6] for k,v in s['disks'].items() if not k.startswith('dm-')}
    assert disks
    return dict(cpu=(sum(cpu[:3])+sum(cpu[5:8]))/os.sysconf('SC_CLK_TCK'),
                write_mib=sum(disks.values())/2048, available_mib=s['mem_kib']['MemAvailable']/1024)

def phase(label,fn):
    before=counters()
    start=clock()
    result=fn()
    wall=clock()-start
    after=counters()
    row=dict(case=case,task=label,start=start,wall=wall,cpu=after['cpu']-before['cpu'],
             write_mib=after['write_mib']-before['write_mib'],available_mib=after['available_mib'],
             **footprint(),results=result)
    with open('results.jsonl','a') as f: print(json.dumps(row),file=f)
    print(case,label,round(wall,3),'cpu',round(row['cpu'],2),'writeMiB',round(row['write_mib'],1),
          'pssMiB',sum(row['pss'].values())//1024,'storeMiB',row['store'][2]//1048576)
    return result

def parallel(names,fn):
    def one(name):
        start=clock()
        value=fn(name)
        return [clock()-start,value]
    with cf.ThreadPoolExecutor(len(names)) as pool:
        return list(pool.map(one,names))

def prepare():
    cli('import','base','debian.qcow2')
    cli('up','prep','--ephemeral','--internet','--memory','1536')
    shell('prep','sudo apt-get -o Acquire::Retries=3 update -qq && sudo env DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y --no-install-recommends git gcc libc6-dev make python3-pip >/dev/null && sudo apt-get clean')
    guest('prep','tar','xf','-',input=P('kit.tar').read_bytes())
    print('Debian',shell('prep','git --version; python3 -m pip --version; gcc -dumpfullversion; python3 -c "import sqlite3;print(sqlite3.sqlite_version)"'))
    cli('stop','prep','tools')

def clean(expected):
    def verify():
        names={line.split('\t')[0] for line in cli('ps').splitlines()}
        assert names==expected,(names,expected)
        dirs={str(d) for d in home.glob('.vm-*')}
        assert dirs=={live(n)['dir'] for n in names},(len(dirs),len(names))
        assert not list(home.glob('.fork-*'))
        assert len(qemus())==len(expected)
    def observe():
        start=clock()
        checks=0
        while True:
            try: verify()
            except AssertionError:
                checks+=1
                if clock()-start>=10: raise
                time.sleep(0.02)
            else:
                print('live only',sorted(expected),'extra cleanup checks',checks)
                return checks
    phase('cleanup',observe)

def checkpoint(names):
    listed=set(cli('ls').splitlines())
    if mode=='persistent':
        heads=[json.loads(cli('inspect',n)) for n in names]
        assert all('computer\t'+n in listed for n in names)
        return [h['revision'] for h in heads]
    assert all('computer\t'+n not in listed for n in names)

def work(names):
    def batch(label,fn):
        return phase(label,lambda:parallel(names,fn))
    original=None if mode=='native' else checkpoint(names)
    for _ in range(3):
        batch('read',lambda n:len(guest(n,'cat','z/zlib.h')))
        batch('rebuild',lambda n:guest(n,'python3','dev.py','rebuild'))
    for _ in range(3):
        batch('wal100',lambda n:guest(n,'python3','dev.py','db'))
    batch('verify',lambda n:guest(n,'python3','dev.py','verify'))
    if mode!='native':
        current=checkpoint(names)
        if mode=='persistent':
            assert all(a!=b for a,b in zip(original,current))
        print('checked durable head presence',mode=='persistent')
    phase('drain',os.sync)

boot='cat /proc/sys/kernel/random/boot_id'
def cold(count,program):
    global case,mode
    mode=program
    case=f'cold-{count}-{mode}'
    use(case,seed if mode!='native' else None)
    names=['dev'+str(i) for i in range(count)]
    if mode=='native':
        for n in names: shutil.copytree('kit',root/n)
        print('Ubuntu',shell(names[0],'git --version; python3 -m pip --version; gcc -dumpfullversion; python3 -c "import sqlite3;print(sqlite3.sqlite_version)"'))
    phase('before',os.sync)
    if mode!='native':
        def up(n):
            cli('up',n,'--internet','--from','tools','--memory','1024','--cpus','2',*(['--ephemeral'] if mode=='ephemeral' else []))
            return shell(n,boot)
        ids=phase('boot',lambda:parallel(names,up))
        assert len(set(v for _,v in ids))==count
        backing(names,True,'cold')
    phase('setup',lambda:parallel(names,lambda n:guest(n,'python3','dev.py','setup')))
    work(names)
    if mode=='native':
        for n in names: shutil.rmtree(root/n)
        return
    phase('keep',lambda:parallel(names,lambda n:cli('stop',n,*([n+'files'] if mode=='ephemeral' else []))))
    clean(set())
    phase('kept',os.sync)
    listed=set(cli('ls').splitlines())
    assert all(('save\t'+n+'files' if mode=='ephemeral' else 'computer\t'+n) in listed for n in names)
    if count==1:
        os.environ['ORTAM_HOME']=str(root/(case+'-reopen-home'))
        def reopen():
            cli('up','again','--from','dev0files') if mode=='ephemeral' else cli('up','dev0')
            name='again' if mode=='ephemeral' else 'dev0'
            assert shell(name,boot)!=ids[0][1]
            return guest(name,'python3','dev.py','verify')
        phase('reopen',reopen)
        cli('stop','again' if mode=='ephemeral' else 'dev0')
        assert not cli('ps') and not qemus()
        os.environ['ORTAM_HOME']=str(home)

def ordered(seq):
    return seq[::-1] if reverse else seq

def forks(online):
    global case,mode
    net='online' if online else 'offline'
    use(net,seed)
    mode='persistent'
    case=net+'-parent'
    def parent():
        cli('up','project','--from','tools','--internet' if online else '--offline')
        guest('project','python3','dev.py','setup')
        return shell('project','sync; '+boot)
    parent_boot=phase('project',parent)
    backing(['project'],online,'cold')
    phase('capture',lambda:cli('template','project'))
    for source in ['live','asleep']:
        case=net+'-parent'
        if source=='asleep':
            phase('suspend',lambda:cli('suspend','project'))
            clean(set())
        for mode in ordered(['persistent','ephemeral']+(['template'] if source=='live' else [])):
            flags={'persistent':[],'ephemeral':['--ephemeral'],'template':['--from-template']}[mode]
            for count in [1,4]:
                names=[f'{source}-{mode}-{count}-{i}' for i in range(count)]
                case=f'{net}-{source}-{count}-{mode}'
                phase('before',os.sync)
                def launch():
                    start=clock()
                    cli('fork','project',*flags,*names)
                    ready=clock()-start
                    def first(n):
                        script='test ! -e marker; test ! -e tasks.db; (cd z && make test >/dev/null); echo '+n+' >marker; '+boot
                        result=shell(n,script)
                        assert result==parent_boot
                        return 'ok'
                    return dict(ready=ready,first=parallel(names,first))
                phase('forktest',launch)
                backing(names,online,source)
                if count==4: work(names)
                assert [v for _,v in parallel(names,lambda n:guest(n,'cat','marker'))]==names
                phase('commit' if mode=='persistent' else 'discard',lambda:parallel(names,lambda n:cli('stop',n)))
                clean({'project'} if source=='live' else set())
                phase('after',os.sync)
                checkpoint(names)
    case=net+'-parent'
    mode='persistent'
    cli('up','project')
    assert shell('project','test ! -e marker; test ! -e tasks.db; '+boot)==parent_boot
    cli('stop','project')
    clean(set())

def calibrate(program):
    global mode,case
    mode=program
    case='repeat-'+mode
    use(case,seed if mode!='native' else None)
    if mode=='native':
        shutil.copytree('kit',root/'dev')
    else:
        phase('boot',lambda:cli('up','dev','--internet','--from','tools',*(['--ephemeral'] if mode=='ephemeral' else [])))
        backing(['dev'],True,'cold')
    for i in range(1,5):
        d=f'round{i}'
        shell('dev',f'mkdir {d} && cp code.bundle click*.whl dev.py {d}/')
        phase('before',os.sync)
        result=phase('setup'+str(i),lambda:shell('dev',f'cd {d}; MEASURE=1 python3 dev.py setup'))
        print(result)
        print(shell('dev',f'cd {d} && grep -E "^(CC|CFLAGS) *=" z/Makefile'))
    if mode!='native':
        phase('stop',lambda:cli('stop','dev',*(['retained'] if mode=='ephemeral' else [])))
        clean(set())
    else:
        shutil.rmtree(root/'dev')

try:
    use('seed')
    case,mode='seed','ephemeral'
    phase('prepare',prepare)
    clean(set())
    seed=store
    if order=='calibrate':
        for program in ['persistent','native','ephemeral']:
            calibrate(program)
    else:
        for count in [1,4]:
            for program in ordered(['persistent','native','ephemeral']):
                cold(count,program)
        for online in ordered([False,True]):
            forks(online)
    assert not qemus() and not list(root.glob('*-home/.vm-*'))
    print('PASS')
finally:
    monitor.logs(root)
