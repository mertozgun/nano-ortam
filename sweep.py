from pilot import *
names=['agent'+str(i) for i in range(80)]
for total in [96,112,128]:
 if stat()[-1]<9000:break
 for i in range(len(names),total,8):
  batch=['agent'+str(k) for k in range(i,i+8)]
  vm('fork','seed','--ephemeral',*batch)
  names.extend(batch)
 idle(total)
 wave(names,math.ceil(total/10),10)
 if stat()[-1]<6500:break
wave(names,8,math.ceil(len(names)/8))
print('END',len(names))
