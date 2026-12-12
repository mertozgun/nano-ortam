from pilot import *
import shutil
h=Path(os.environ['ORTAM_HOME'])
store=Path(os.environ['ORTAM_STORE'])
def size(d):
    return sum(p.stat().st_blocks*512 for p in d.rglob('*') if p.is_file())
base=size(store)
guest('seed','sh','-s',body=setup)
boot=guest('seed','cat','/proc/sys/kernel/random/boot_id')
ident=probe(('seed',0))[0]
for i in range(20):
    assert shutil.disk_usage(h).free>1800000000
    k='z'+str(i)
    t=now()
    vm('suspend','seed',k)
    s=now()-t
    assert not vm('ps')
    p=size(h/(k+'.sleep'))
    sleep(1)
    t=now()
    vm('resume','seed',k)
    r=now()-t
    guest('seed','sh','-ec',f'cd code; python3 test.py {i}')
    w=now()-t
    assert guest('seed','cat','/proc/sys/kernel/random/boot_id')==boot
    assert probe(('seed',i+1))[0]==ident
    print('cycle',i,round(s,4),round(r,4),round(w,4),p,size(store)-base)
t=now()
vm('stop','seed','final')
print('disk',now()-t,size(store)-base)
assert not vm('ps')
t=now()
vm('up','seed','--from','final','--cpus','1','--memory','768')
guest('seed','sh','-ec','cd code; python3 test.py 20')
print('cold',now()-t)
assert guest('seed','cat','/proc/sys/kernel/random/boot_id')!=boot
vm('stop','seed','end')
print('PASS')
