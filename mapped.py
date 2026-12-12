from wait import *
import hashlib,json,mmap,ctypes
def footprint(name):
    file=Path(json.loads(Path('h',name+'.live').read_text())['dir'])/'memory'
    with file.open('r+b') as f,mmap.mmap(f.fileno(),0) as mapping:
        n=len(mapping)
        vec=(ctypes.c_ubyte*(n//4096))()
        assert ctypes.CDLL(None).mincore(ctypes.c_void_p(ctypes.addressof(ctypes.c_char.from_buffer(mapping))),ctypes.c_size_t(n),vec)==0
        print(name,'backed MiB',round(file.stat().st_blocks/2048,1),'resident MiB',round(sum(x&1 for x in vec)/256,1))
def task(name,device):
    if device:os.environ['ORTAM_EXPERIMENT']='report'
    else:os.environ.pop('ORTAM_EXPERIMENT',None)
    unit(name,'up',name,'--resumable','--memory','768','--cpus','1')
    def g(*a):return o('exec',name,'--',*a)
    driver=g('sh','-c','ls -d /sys/bus/virtio/drivers/virtio_balloon/virtio* || true')
    print(name,driver)
    assert bool(driver)==device
    boot=g('cat','/proc/sys/kernel/random/boot_id')
    code="""import os,time,hashlib
data=os.urandom(64*1024**2)
def signal(path):
    open(path,'w').write(hashlib.sha256(data).hexdigest())
def awaitfile(path):
    while not os.path.exists(path):time.sleep(.2)
for i in range(3):
    tmp=bytearray(256*1024**2)
    signal('peak'+str(i))
    awaitfile('drop'+str(i))
    del tmp
    signal('gone'+str(i))
awaitfile('check')
signal('verified')
"""
    g('python3','-c',"import subprocess;subprocess.Popen(['python3','-c',"+repr(code)+"],stdin=-3,stdout=-3,stderr=-3,start_new_session=True)")
    def read(path):
        result=g('sh','-ec','for i in $(seq 1 80); do if test -s '+path+'; then cat '+path+'; exit 0; fi; sleep .1; done; exit 1')
        assert len(result)==64
        return result
    expected=read('peak0')
    for i in range(3):
        assert read('peak'+str(i))==expected
        print('peak',i)
        footprint(name)
        g('touch','drop'+str(i))
        assert read('gone'+str(i))==expected
        if i<2:assert read('peak'+str(i+1))==expected
    idle(name,group(name),20)
    print('freed')
    footprint(name)
    start=now()
    o('suspend',name,name+'save')
    assert not o('ps')
    print('suspend',now()-start)
    start=now()
    unit(name+'r','resume',name,name+'save')
    print('resume',now()-start)
    assert g('cat','/proc/sys/kernel/random/boot_id')==boot
    g('touch','check')
    assert read('verified')==expected
    footprint(name)
    print('PASS',name)
    o('stop',name)
for name in ['off','on','onagain','offagain']:task(name,name.startswith('on'))
