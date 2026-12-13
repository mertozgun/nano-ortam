from footprint import analyze
import os,sys,time,json,pathlib,subprocess as sp,statistics,concurrent.futures as cf,shutil,tempfile,signal,secrets
P=pathlib.Path
root=P(tempfile.mkdtemp(dir='/tmp'))
key=root/'key'
key.write_bytes(secrets.token_hex(32).encode())
store=root/'s'
home=root/'h'
os.environ.update(ORTAM_HOME=str(home),ORTAM_STORE=str(store),ORTAM_KEY_FILE=str(key))
bin='./old'
def stats():
    s={}
    if store.exists():
        for d in store.iterdir():
            if d.is_dir():
                sizes=[x.stat().st_size for x in d.iterdir() if x.is_file()]
                s[d.name]=[len(sizes),sum(sizes)]
    return s
def measure(label,fn):
    t=time.monotonic()
    value=fn()
    elapsed=time.monotonic()-t
    print('elapsed',label,round(elapsed,4))
    with open('results.jsonl','a') as f:f.write(json.dumps([bin,label,elapsed,stats()])+'\n')
    return value
def run(*a,**kw):
    return sp.check_output([bin,*a],timeout=600,**kw)
def ex(n,*a,**kw):return run('exec',n,'--',*a,**kw)
def step(n,*a):print(measure(' '.join(a),lambda:ex(n,'python3','dev.py',*a)).decode())
def mem(label):
    total=0
    for p in P('/proc').glob('[0-9]*'):
        try:
            if (p/'comm').read_text().strip().startswith(('qemu-system','old','new','nbdfuse')) and os.readlink(p/'cwd').startswith(str(root)):
                total+=int((p/'smaps_rollup').read_text().split('Pss:')[1].split()[0])
        except OSError:pass
    print('PSS',label,total,'KiB')
def bench():
    global bin
    measure('import',lambda:run('import','base','debian.qcow2'))
    def up(n,*args):
        print(run('up',n,*args))
        print(ex(n,'uname','-r'))
    measure('boot',lambda:up('setup','--internet','--memory','2048'))
    print(ex('setup','df','-h','/'))
    def install():
        print(ex('setup','sh','-ec','sudo apt-get update -qq && sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends git gcc libc6-dev make python3-pip chromium >/dev/null && sudo apt-get clean;df -h /;which chromium'))
    measure('toolchain',install)
    ex('setup','tar','xf','-',input=P('kit.tar').read_bytes())
    measure('golden',lambda:run('stop','setup','kit'))
    analyze()
    bin='./new'
    measure('scratch-boot',lambda:up('setup2','--internet','--ephemeral','--memory','2048'))
    measure('scratch-toolchain',lambda:print(ex('setup2','sh','-ec','sudo apt-get update -qq && sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends git gcc libc6-dev make python3-pip chromium >/dev/null && sudo apt-get clean;df -h /;which chromium')))
    ex('setup2','tar','xf','-',input=P('kit.tar').read_bytes())
    measure('scratch-golden',lambda:run('stop','setup2','kit2'))
    analyze()
    for b in ['./old','./new']:
        if not P(b).exists():continue
        bin=b
        n=b[2:]
        measure('ready',lambda:up(n,'--from','kit','--memory','1536'))
        q=sp.check_output(['ps','-C','qemu-system-x86_64','-o','args=']).decode(); assert '-accel kvm' in q;print('kvm',q[:250])
        mem('boot')
        step(n,'setup')
        for _ in range(3):step(n,'edit','db')
        step(n,'browser')
        mem('active')
        for _ in range(2):
            ts=[]
            for i in range(25):
                t=time.monotonic()
                assert ex(n,'cat','z/zlib.h').startswith(b'/*')
                ts.append(time.monotonic()-t)
            print('read',statistics.median(ts),max(ts))
            print(measure('suspend',lambda:run('suspend',n)))
            mem('asleep')
            analyze()
            measure('wake',lambda:up(n))
            step(n,'db')
        workers=[n+str(i) for i in range(4)]
        def batch(f):
            with cf.ThreadPoolExecutor(4) as pool:return list(pool.map(f,workers))
        def fork():
            run('fork',n,'--ephemeral',*workers)
            batch(lambda x:ex(x,'cat','z/zlib.h'))
        for _ in range(2):
            measure('fork',fork)
            mem('fork')
            measure('parallel-build',lambda:batch(lambda x:ex(x,'sh','-ec','cd z && touch crc32.c && make -j2 && make test')))
            mem('after-build')
            batch(lambda x:run('stop',x))
        ex(n,'sh','-ec','echo durable > marker; sync')
        proc=sp.check_output(['pgrep','-x','qemu-system-x86']).split()
        assert len(proc)==1
        os.kill(int(proc[0]),signal.SIGKILL)
        time.sleep(2)
        os.environ['ORTAM_HOME']=str(root/('fresh'+n))
        def recover():
            print(run('up',n,'--recover'))
            assert ex(n,'cat','marker')==b'durable\n'
            assert ex(n,'python3','-c','import sqlite3;print(sqlite3.connect("tasks.db").execute("select count(*) from t").fetchone())')==b'(500,)\n'
        measure('recover',recover)
        measure('stop',lambda:run('stop',n))
        os.environ['ORTAM_HOME']=str(home)
        print(stats())
        analyze()
try:
    sp.run(['python3','-u','dev.py','setup','edit','db','edit','db','edit','db','browser'],cwd='kit',check=True)
    bench()
finally:
    print(stats())
    for f in root.glob('*/*.log'):
        print(f.name,f.read_text()[-500:])
