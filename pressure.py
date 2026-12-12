from wait import *
import mmap,ctypes,json
name='elastic'
c=group(name)
unit(name,'up',name,'--resumable','--memory','768','--cpus','1','--internet')
file=Path(json.loads(Path('h/elastic.live').read_text())['dir'])/'memory'
def resident():
    with file.open('r+b') as f,mmap.mmap(f.fileno(),0) as mapping:
        n=len(mapping)
        vec=(ctypes.c_ubyte*(n//4096))()
        assert ctypes.CDLL(None).mincore(ctypes.c_void_p(ctypes.addressof(ctypes.c_char.from_buffer(mapping))),ctypes.c_size_t(n),vec)==0
        print('RAM resident MiB',round(sum(x&1 for x in vec)/256,2))
server=socket.socket()
server.bind(('127.0.0.1',0))
server.listen(1)
server.settimeout(30)
code="""import socket,hashlib,os,threading,time
s=socket.create_connection(('10.0.2.2',PORT))
live=os.urandom(64*1024**2)
tmp=bytearray(256*1024**2)
del tmp
times=[]
def clock():
    while True:
        times.append(time.monotonic())
        time.sleep(.25)
threading.Thread(target=clock,daemon=True).start()
while True:
    msg=s.recv(1)
    if not msg:break
    if msg==b't':
        s.sendall(('%d %.4f'%(len(times),max([b-a for a,b in zip(times,times[1:])] or [0]))).encode().ljust(32))
    else:s.sendall(hashlib.sha256(live).digest())
""".replace('PORT',str(server.getsockname()[1]))
o('exec',name,'--','python3','-c',"import subprocess;subprocess.Popen(['python3','-c',"+repr(code)+"],stdin=-3,stdout=-3,stderr=-3,start_new_session=True)")
sock,_=server.accept()
sock.settimeout(15)
stream=sock.makefile('rb')
def sample(letter):
    t=now()
    sock.sendall(letter)
    r=stream.read(32)
    assert len(r)==32
    return r,round((now()-t)*1000,1)
digest,_=sample(b'h')
def limit(x):
    sp.run(['sudo','tee',str(c/'memory.high')],input=x.encode(),stdout=sp.DEVNULL,check=True)
try:
    for x in ['max','384M','192M','128M','max']:
        print('LIMIT',x)
        start=now()
        limit(x)
        print('adjust s',round(now()-start,2))
        idle('waiting',c,15)
        resident()
        lat=[]
        for _ in range(5):
            out,ms=sample(b'h')
            assert out==digest
            lat.append(ms)
        print('hash ms',lat,'timer ticks and worst gap',sample(b't'))
        mem('hot',c)
        resident()
        print('pressure',fields(c/'memory.events'))
finally:
    limit('max')
    stream.close()
    sock.close()
    server.close()
o('stop',name)
print('PRESSURE_PASS')
