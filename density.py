from pilot import *
names=[]
for total in [4,8,16,24,32,48,64,80]:
 if stat()[-1]<8500:break
 new=['agent'+str(i) for i in range(len(names),total)]
 for j in range(0,len(new),8):
  t=now()
  vm('fork','seed','--ephemeral',*new[j:j+8])
  names+=new[j:j+8]
  print('fork',len(names),round(now()-t,3),*stat()[2:])
 idle(total)
 wave(names,max(1,math.ceil(total/10)),max(4,math.ceil(20/math.ceil(total/10))))
 wave(names,total,3)
 if stat()[-1]<8000:break
print('END')
