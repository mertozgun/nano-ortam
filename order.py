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
    global bin,store
    bin='./new'
    measure('import',lambda:run('import','base','debian.qcow2'))
    packages='git gcc libc6-dev make python3-pip chromium'
    print(run('up','fetch','--ephemeral','--internet','--memory','2048'))
    ex('fetch','sh','-ec','sudo apt-get update -qq && sudo apt-get -y --no-install-recommends --download-only install '+packages+' >/dev/null')
    ex('fetch','tar','xf','-',input=P('kit.tar').read_bytes())
    print(run('stop','fetch','cache'))
    seed=store
    analyze()
    for i,temporary in enumerate([False,True,True,False]):
        store=root/str(i)
        shutil.copytree(seed,store,copy_function=os.link)
        os.environ['ORTAM_STORE']=str(store)
        os.environ['ORTAM_HOME']=str(root/('home'+str(i)))
        bin='./new' if temporary else './old'
        mode=['--ephemeral'] if temporary else []
        def start():
            print(run('up','prep','--from','cache','--memory','2048',*mode))
            assert '-accel kvm' in sp.check_output(['ps','-C','qemu-system-x86_64','-o','args=']).decode()
            return ex('prep','uname','-r')
        total=time.monotonic()
        measure('boot',start)
        print(measure('install',lambda:ex('prep','sh','-ec','sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-download --no-install-recommends '+packages+' >/dev/null && sudo apt-get clean && git --version && chromium --version')))
        measure('publish',lambda:run('stop','prep','tools'))
        print('total',i,temporary,time.monotonic()-total,stats())
        analyze()
        print(measure('verify',lambda:run('run','--from','tools','--','python3','dev.py','setup','edit','db','browser')))

try:
    bench()
finally:
    print(stats())
    for f in root.glob('*/*.log'):
        print(f.name,f.read_text()[-500:])
