from wait import *
from concurrent.futures import ThreadPoolExecutor
def load(name):
    if name.startswith('reported'):os.environ['ORTAM_EXPERIMENT']='report'
    else:os.environ.pop('ORTAM_EXPERIMENT',None)
    unit(name,'up',name,'--memory','768','--cpus','1',*(['--resumable'] if name=='mapped' else []))
    devices=o('exec',name,'--','sh','-c','ls /sys/bus/virtio/drivers/virtio_balloon/virtio* -d || true')
    print(name,'balloon',devices)
    assert bool(devices)==name.startswith('reported')
def exercise(name):
    c=group(name)
    idle(name+' quiet',c,15)
    code="""import os,time,hashlib
data=os.urandom(64*1024**2)
tmp=bytearray(256*1024**2)
expected=hashlib.sha256(data).digest()
time.sleep(8)
del tmp
time.sleep(22)
assert hashlib.sha256(data).digest()==expected
open('verified','w').write('OK')
"""
    o('exec',name,'--','python3','-c',"import subprocess;subprocess.Popen(['python3','-c',"+repr(code)+"],stdin=-3,stdout=-3,stderr=-3,start_new_session=True)")
    time.sleep(5)
    mem(name+' allocated',c)
    time.sleep(11)
    mem(name+' released',c)
    idle(name+' after',c,18)
    assert o('exec',name,'--','cat','verified')=='OK'
    print('PASS',name)
names=['plain','reported','mapped']
for name in names:load(name)
with ThreadPoolExecutor(3) as pool:list(pool.map(exercise,names))
for name in names:o('stop',name)
