from pilot import *
names=['agent'+str(i) for i in range(128)]
def cpu():
 a={}
 for p in Path('/proc').glob('[0-9]*/stat'):
  try:
   f=p.read_text().split()
   if f[1].startswith(('(qemu-system','(ortam)')): a[f[0]]=(f[1],int(f[13])+int(f[14]))
  except (FileNotFoundError,PermissionError,ProcessLookupError):pass
 return a
def pause():
 start=now();a=cpu();idle(len(names),10);b=cpu()
 for k in ('(qemu','(ortam'):
  print(k,'cores',sum(t-a[i][1] for i,(tag,t) in b.items() if tag.startswith(k) and i in a)/os.sysconf('SC_CLK_TCK')/(now()-start))
for cap in [128,96,88,80,64,16,0]:
 with ThreadPoolExecutor(8) as pool:list(pool.map(lambda n:vm('stop',n),names[cap:]))
 names=names[:cap]
 pause()
 if cap in (96,88,80,64):wave(names,math.ceil(cap/10),12)
 if cap==16:wave(names,16,5)
print('END')
