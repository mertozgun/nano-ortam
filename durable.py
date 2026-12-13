import re,socket,statistics
from urllib.parse import urlsplit
import concurrent.futures as cf
import json, os, secrets, shutil, subprocess as sp, sys, tempfile, threading, time
from pathlib import Path as P
import monitor

clock = time.monotonic
order = sys.argv[1]
reverse = order == 'eager-first'
assert order in ('old-first','eager-first') and os.environ['ORTAM_MEMFD'] == '1'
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
    return sp.check_output([binary,*args],timeout=330,**kw).decode().strip()

def guest(n,*args,**kw):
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
        assert not info.get('ephemeral',False) and info['balloon']==online
        assert info['memory']==1024 and info['cpus']==2
        args=nodes[info['dir']]
        assert b'kvm' in args and any((b'restrict=off,' if online else b'restrict=on,') in arg for arg in args)
        path=P(info['dir'])/'memory'
        if source=='asleep' and version!='eager':
            assert os.readlink(path)=='pages/memory'
            kind='demand-paged'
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
                read_mib=sum(v[2] for k,v in s['disks'].items() if not k.startswith('dm-'))/2048,
                write_mib=sum(disks.values())/2048, available_mib=s['mem_kib']['MemAvailable']/1024)

def phase(label,fn):
    before=counters()
    start=clock()
    result=fn()
    wall=clock()-start
    after=counters()
    row=dict(case=case,task=label,start=start,wall=wall,cpu=after['cpu']-before['cpu'],
             read_mib=after['read_mib']-before['read_mib'],write_mib=after['write_mib']-before['write_mib'],available_mib=after['available_mib'],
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

def state(n,expected):
    head=json.loads(cli('inspect',n))
    assert head['state']==expected,(n,head['state'],expected)
    return head['revision']

def prepare():
    cli('import','base','debian.qcow2')
    cli('up','tools','--internet','--memory','1024','--cpus','2')
    backing(['tools'],True,'cold')
    shell('tools','sudo apt-get -o Acquire::Retries=3 update -qq && sudo env DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y --no-install-recommends git gcc libc6-dev make python3-pip >/dev/null && sudo apt-get clean')
    guest('tools','tar','xf','-',input=P('kit.tar').read_bytes())
    proof=shell('tools','dpkg-query -W | LC_ALL=C sort | sha256sum; sha256sum code.bundle dev.py echo.py click*.whl; git --version; python3 -m pip --version; gcc -dumpfullversion')
    cli('stop','tools')
    state('tools','stopped')
    return proof

def launch(parent,flags,names):
    start=clock()
    proc=sp.run([binary,'fork',parent,*flags,*names],capture_output=True,timeout=330)
    elapsed=clock()-start
    if proc.returncode:
        print(proc.stderr.decode()[-1500:])
        proc.check_returncode()
    rows=re.findall(rb'Ready (\S+) in ([\d.]+)s, (\d+) compressed block bytes fetched(?:, (\d+) compressed RAM bytes fetched)?',proc.stderr)
    assert sorted(n.decode() for n,*_ in rows)==sorted(names),(len(rows),len(names))
    restored=parent!='tools' and (version=='eager' or names[0].startswith('asleep'))
    assert all((int(m or 0)>0)==restored for n,w,d,m in rows),rows
    if version=='eager' and restored:
        assert len({m for n,w,d,m in rows})==1,rows
    return dict(ready=elapsed,reads={n.decode():[float(w),int(d),int(m or 0)] for n,w,d,m in rows})

def ping_loop(port,done,events,errors):
    try:
        with socket.create_connection(('127.0.0.1',port),timeout=120) as conn:
            conn.setsockopt(socket.IPPROTO_TCP,socket.TCP_NODELAY,1)
            while not done.is_set():
                request=bytes([len(events)%247])
                start=clock()
                conn.sendall(request)
                if conn.recv(1)!=request:
                    raise RuntimeError('preview echo mismatch')
                events.append((start,clock()))
                done.wait(0.005)
    except Exception as e:
        errors.append(repr(e))

def with_probe(parent,fn):
    events,errors=[],[]
    done=threading.Event()
    preview=sp.Popen([binary,'preview',parent,'17237'],stdin=sp.DEVNULL,stdout=sp.PIPE)
    thread=None
    try:
        port=urlsplit(preview.stdout.readline().decode().strip()).port
        assert port
        thread=threading.Thread(target=ping_loop,args=(port,done,events,errors),daemon=True)
        thread.start()
        deadline=clock()+10
        while len(events)<100 and not errors and clock()<deadline: time.sleep(0.01)
        assert not errors and len(events)>=100,errors
        start=clock()
        result=phase('forktest',fn)
        end=clock()
        time.sleep(0.25)
    finally:
        done.set()
        if thread: thread.join(5)
        preview.terminate()
        preview.wait(timeout=10)
    assert not errors and not thread.is_alive() and events[-1][1]>end,errors
    baseline=[(b-a)*1000 for a,b in events if b<start][2:]
    rtts=[(b-a)*1000 for a,b in events if a<=end and b>=start]
    gaps=[(b-prev)*1000 for (_,prev),(a,b) in zip(events,events[1:]) if prev<end and b>=start]
    summary=dict(case=case,start=start,end=end,control_med_ms=statistics.median(baseline),control_max_ms=max(baseline),
                 max_rtt_ms=max(rtts),max_gap_ms=max(gaps),echoes=len(rtts))
    with open('results-service.jsonl','a') as f: print(json.dumps(dict(**summary,events=events)),file=f)
    print(summary)
    return result

boot='cat /proc/sys/kernel/random/boot_id'

def healthy(n,marker,has_db):
    command=f'test "$(cat marker)" = "{marker}"; python3 echo.py check; '
    command+=('python3 dev.py verify >/dev/null; ' if has_db else 'test ! -e tasks.db; (cd z && make test >/dev/null); ')
    assert shell(n,command+boot)==parent_boot

def wave(source,parent='project'):
    global case
    case=f'{version}-{net}-{source}'
    names=[source+str(i) for i in range(4)]
    nested=source=='nested'
    sleeping=source.startswith('asleep')
    expected=parent if nested else 'root'
    if sleeping:
        assert state(parent,'suspended')==sleep_revision
    else:
        healthy(parent,expected,nested)
    phase('before',os.sync)
    def fork_test():
        started=clock()
        result=launch(parent,[],names)
        def first(n):
            script=f'test "$(cat marker)" = "{expected}"; (cd z && make test >/dev/null); echo {n} > marker; '
            assert shell(n,script+boot)==parent_boot
            return clock()-started
        result['through_test']=parallel(names,first)
        return result
    if sleeping:
        start_data=phase('forktest',fork_test)
    else:
        start_data=with_probe(parent,fork_test)
    backing(names,online,'asleep' if sleeping else 'live')
    if nested:
        def inherited(n):
            healthy(n,n,True)
            shell(n,'mv tasks.db inherited.db')
        phase('inherited',lambda:parallel(names,inherited))
    else:
        parallel(names,lambda n:healthy(n,n,False))
    if sleeping:
        assert state(parent,'suspended')==sleep_revision
    else:
        healthy(parent,expected,nested)
    old=[state(n,'claimed') for n in names]
    for _ in range(3):
        phase('read',lambda:parallel(names,lambda n:len(guest(n,'cat','z/zlib.h'))))
        phase('rebuild',lambda:parallel(names,lambda n:guest(n,'python3','dev.py','rebuild')))
    for _ in range(3):
        phase('wal100',lambda:parallel(names,lambda n:guest(n,'python3','dev.py','db')))
    phase('verify',lambda:parallel(names,lambda n:healthy(n,n,True)))
    assert all(state(n,'claimed')!=h for n,h in zip(names,old))
    phase('drain',os.sync)
    phase('stop',lambda:parallel(names,lambda n:cli('stop',n)))
    clean(set() if sleeping else {'project',parent})
    for n in names: state(n,'stopped')
    if sleeping:
        assert state(parent,'suspended')==sleep_revision
    else:
        healthy(parent,expected,nested)
    phase('after',os.sync)
    print('durable children checked',case)
    return [v[2] for v in start_data['reads'].values()]

def trial():
    global parent_boot,sleep_revision,case
    case=f'{version}-{net}-parent'
    phase('before',os.sync)
    phase('boot',lambda:launch('tools',['--internet' if online else '--offline'],['project']))
    backing(['project'],online,'cold')
    parent_boot=shell('project',boot)
    phase('setup',lambda:guest('project','python3','dev.py','setup'))
    shell('project','echo root > marker; sudo systemd-run --quiet --unit=measure-echo --uid=debian /usr/bin/python3 "$PWD/echo.py"; sync; for i in $(seq 1 50); do if python3 echo.py check 2>/dev/null; then exit 0; fi; sleep .1; done; exit 1')
    healthy('project','root',False)
    wave('live1')
    wave('live2')
    case=f'{version}-{net}-branch'
    phase('branch',lambda:launch('project',[],['branch']))
    backing(['branch'],online,'live')
    healthy('branch','root',False)
    shell('branch','echo branch >marker; python3 dev.py rebuild db db db verify')
    healthy('branch','branch',True)
    wave('nested','branch')
    case=f'{version}-{net}-branch'
    phase('stopbranch',lambda:cli('stop','branch'))
    state('branch','stopped')
    clean({'project'})
    healthy('project','root',False)
    case=f'{version}-{net}-sleep'
    phase('before',os.sync)
    phase('suspend',lambda:cli('suspend','project'))
    clean(set())
    sleep_revision=state('project','suspended')
    first_ram=wave('asleep1')
    second_ram=wave('asleep2')
    case=f'{version}-{net}-wake'
    def wake():
        status=sp.run([binary,'up','project'],capture_output=True,timeout=330)
        if status.returncode: print(status.stderr.decode()[-1500:])
        status.check_returncode()
        ram=int(re.search(rb'(\d+) compressed RAM bytes fetched',status.stderr).group(1))
        assert ram>0
        if version=='eager':
            assert first_ram==second_ram==[ram]*4
        return ram
    phase('wake',wake)
    backing(['project'],online,'asleep')
    healthy('project','root',False)
    phase('stopparent',lambda:cli('stop','project'))
    clean(set())
    state('project','stopped')
    def reopen():
        cli('up','nested0')
        assert shell('nested0','test "$(cat marker)" = nested0; test -s inherited.db; python3 dev.py verify >/dev/null; '+boot)!=parent_boot
        backing(['nested0'],online,'cold')
    phase('reopen',reopen)
    cli('stop','nested0')
    state('nested0','stopped')
    clean(set())
    print('parent and persistence verified',version,net)

def process_samples():
    start=clock()
    hz=os.sysconf('SC_CLK_TCK')
    with open('results-pss.jsonl','a') as f:
        while True:
            procs={}
            before=clock()
            for proc in P('/proc').glob('[0-9]*'):
                try:
                    name=(proc/'comm').read_text().strip()
                    if not name.startswith(('qemu-system','ramvm','nbdfuse')): continue
                    pss=int((proc/'smaps_rollup').read_text().split('Pss:')[1].split()[0])
                    cpu=list(map(int,(proc/'stat').read_text().split()[13:15]))
                    procs[proc.name]=[name,pss,sum(cpu)/hz]
                except (OSError,ValueError,IndexError): pass
            print(json.dumps([before,clock(),time.thread_time(),procs]),file=f,flush=True)
            start+=0.30
            time.sleep(max(0,start-clock()))

threading.Thread(target=process_samples,daemon=True).start()
try:
    packages=None
    for version in (['eager','old'] if reverse else ['old','eager']):
        binary='./ramvm-'+version
        case=version+'-seed'
        use(case)
        signature=phase('prepare',prepare)
        if packages: assert packages==signature,(packages,signature)
        packages=signature
        print(signature)
        clean(set())
        seed=store
        for online in ([True,False] if reverse else [False,True]):
            net='online' if online else 'offline'
            use(version+'-'+net,seed)
            trial()
    assert not qemus() and not list(root.glob('*-home/.vm-*'))
    print('PASS')
finally:
    monitor.logs(root)
