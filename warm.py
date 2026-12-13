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
    measure('warm-boot',lambda:print(run('up','warm','--from','ready','--memory','768','--cpus','1')))
    measure('prepare-once',lambda:ex('warm','sh','-ec','cd z && touch crc32.c && make -j1 && make test'))
    measure('warm-template',lambda:run('template','warm'))
    measure('stop-warm',lambda:run('stop','warm'))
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
    for source in ['dev','warm','warm','dev']:
        print('source',source)
        count=12
        workers=['trial'+str(i) for i in range(count)]
        measure('start-'+source,lambda:run('fork',source,'--from-template',*workers))
        mem('warm'+str(count))
        measureall('read',lambda x:ex(x,'cat','z/zlib.h'))
        def task(x):
            print(ex(x,'python3','-c',"""import time,subprocess
t=time.monotonic()
subprocess.run("cd z && echo >>crc32.c && make -j1 && make test", shell=True,stdout=subprocess.DEVNULL,check=True)
print(time.monotonic()-t)""").decode().strip())
        for trial in range(2):
            measureall('edit-build-test',task)
        mem('after'+str(count))
        measureall('discard',lambda x:run('stop',x))
    print(stats())

try:
    sp.run(['python3','-u','dev.py','setup','edit','db','edit','db','edit','db'],cwd='kit',check=True)
    bench()
finally:
    print(stats())
    for f in root.glob('*/*.log'):
        print(f.name,f.read_text()[-500:])
