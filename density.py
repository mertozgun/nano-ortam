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
    bin='./new'
    measure('import',lambda:run('import','base','debian.qcow2'))
    print(run('up','prep','--ephemeral','--internet','--memory','1024'))
    ex('prep','sh','-ec','sudo apt-get update -qq && sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends git gcc libc6-dev make python3-pip >/dev/null && sudo apt-get clean')
    ex('prep','tar','xf','-',input=P('kit.tar').read_bytes())
    step('prep','setup')
    measure('save',lambda:run('stop','prep','ready'))
    print(measure('boot',lambda:run('up','dev','--from','ready','--memory','768','--cpus','1')))
    assert '-accel kvm' in sp.check_output(['ps','-C','qemu-system-x86_64','-o','args=']).decode()
    print(ex('dev','sh','-ec','cd z;make test;cat zlib.h >/dev/null')[-120:])
    measure('template',lambda:run('template','dev'))
    measure('stop',lambda:run('stop','dev'))
    analyze()
    def usage():
        times=list(map(int,P('/proc/stat').read_text().splitlines()[0].split()[1:]))
        return (sum(times[:3])+sum(times[5:8]))/os.sysconf('SC_CLK_TCK')
    def room():
        return int(P('/proc/meminfo').read_text().split('MemAvailable:')[1].split()[0])
    def measureall(label,func):
        st=time.monotonic()
        cpu=usage()
        def attempt(x):
            start=time.monotonic()
            func(x)
            return time.monotonic()-start
        with cf.ThreadPoolExecutor(len(workers)) as pool:
            elapsed=list(pool.map(attempt,workers))
        print('batch',label,len(workers),round(time.monotonic()-st,4),'cpu',round(usage()-cpu,4),'available',room(),'latencies',*elapsed)
    for count in (1,4,8,12,16,24):
        workers=['trial'+str(i) for i in range(count)]
        measure('start-'+str(count),lambda:run('fork','dev','--from-template',*workers))
        mem('warm'+str(count))
        measureall('read',lambda x:ex(x,'cat','z/zlib.h'))
        idle=usage()
        time.sleep(8)
        print('idle cores',count,(usage()-idle)/8)
        for trial in range(3):
            measureall('edit-build-test',lambda x:ex(x,'sh','-ec','cd z && echo >>crc32.c && make -j1 && make test'))
        mem('active'+str(count))
        if count<=4:
            measureall('db',lambda x:ex(x,'python3','dev.py','db'))
        free=room()
        measureall('discard',lambda x:run('stop',x))
        if free<2*1024*1024:break
    print(stats())

try:
    sp.run(['python3','-u','dev.py','setup','edit','db','edit','db','edit','db'],cwd='kit',check=True)
    bench()
finally:
    print(stats())
    for f in root.glob('*/*.log'):
        print(f.name,f.read_text()[-500:])
