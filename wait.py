import os,subprocess as sp,time,socket,statistics,sys
from pathlib import Path
now=time.monotonic
def run(*a,**kw):
    return sp.check_output(a,timeout=200,**kw).decode().strip()
def o(*a,**kw):
    return run('./ortam',*a,**kw)
def unit(name,*args):
    path=os.path.abspath('report')+':/usr/bin:/bin' if os.getenv('ORTAM_EXPERIMENT') else '/usr/bin:/bin'
    run('sudo','systemd-run','--quiet','--setenv=PATH='+path,'--service-type=oneshot','--uid='+str(os.getuid()),'--working-directory='+os.getcwd(),'--unit=cost-'+name,'--property=RemainAfterExit=yes',*['--setenv='+k+'='+v for k,v in os.environ.items() if k.startswith('ORTAM_')],os.path.abspath('./ortam'),*args)
def fields(p):
    return {k:int(v) for k,v in (s.split() for s in p.read_text().splitlines())}
def mem(label,c):
    m=fields(c/'memory.stat')
    print(label,'MiB total anon file kernel dirty',*[round(v/1048576,1) for v in [int((c/'memory.current').read_text()),*[m[k] for k in ('anon','file','kernel','file_dirty')]]],'major',m['pgmajfault'])
def idle(label,c,secs):
    t=now()
    cpu=lambda:fields(c/'cpu.stat')['usage_usec']
    a=cpu()
    time.sleep(secs)
    print(label,'cpu ms/s',round((cpu()-a)/1000/(now()-t),3))
    mem(label,c)
def reclaim(c):
    t=now()
    res=sp.run(['sudo','tee',str(c/'memory.reclaim')],input=b'1024M',stdout=sp.DEVNULL)
    print('reclaim rc',res.returncode,'seconds',round(now()-t,3))
    mem('after reclaim',c)
def group(name):
    return Path('/sys/fs/cgroup/system.slice/cost-'+name+'.service')
