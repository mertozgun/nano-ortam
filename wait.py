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
def trial(name,opts):
    print('START',name)
    c=group(name)
    unit(name,'up',name,'--memory','768','--cpus','1','--internet',*opts)
    idle('settle',c,10)
    idle('quiet',c,20)
    server=socket.socket()
    server.bind(('127.0.0.1',0))
    server.listen(1)
    server.settimeout(35)
    code="""import socket,time,hashlib,os
s=socket.create_connection(('10.0.2.2',PORT))
live=os.urandom(64*1024**2)
tmp=bytearray(256*1024**2)
del tmp
s.sendall(hashlib.sha256(live).digest())
s.settimeout(2)
while True:
    try:
        msg=s.recv(1)
        if not msg:break
        s.sendall(b'P' if msg==b'p' else hashlib.sha256(live).digest())
    except TimeoutError:
        s.sendall(b'T')
""".replace('PORT',str(server.getsockname()[1]))
    o('exec',name,'--','python3','-c',"import subprocess;subprocess.Popen(['python3','-c',"+repr(code)+"],stdin=-3,stdout=-3,stderr=-3,start_new_session=True)")
    sock,_=server.accept()
    sock.settimeout(12)
    stream=sock.makefile('rb')
    digest=stream.read(32)
    assert len(digest)==32
    ticks=[]
    def probe():
        for cmd,expected in [(b'p',b'P'),(b'h',digest)]:
            t=now()
            sock.sendall(cmd)
            first=stream.read(1)
            while first==b'T' and cmd==b'p':
                ticks.append(1)
                first=stream.read(1)
            assert first+stream.read(len(expected)-1)==expected
            print(cmd,'ms',round(1000*(now()-t),2),'ticks',len(ticks))
        mem('used',c)
    idle('timer',c,12)
    probe()
    os.sync()
    for _ in range(3):
        reclaim(c)
        idle('reclaimed',c,7)
        probe()
    assert len(ticks)>=14
    stream.close()
    sock.close()
    server.close()
    o('stop',name)
    print('PASS',name)
if __name__=='__main__':
    for name,args in [('plain',[]),('mapped',['--resumable'])]:
        trial(name,args)
