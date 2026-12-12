from pilot import *
import shutil
guest('seed','sh','-s',body=setup)
vm('template','seed')
vm('stop','seed','prepared')
assert not vm('ps')
names=[]
for i in [0,4]:
 if shutil.disk_usage(os.environ['ORTAM_HOME']).free < 1800000000: break
 batch=['mac'+str(k) for k in range(i,i+4)]
 t=now()
 vm('fork','seed','--from-template',*batch)
 names+=batch
 print('start',len(names),now()-t)
 wave(names,1,10)
 wave(names,len(names),5)
assert names
for n in names: vm('stop',n)
assert not vm('ps')
print('PASS')
