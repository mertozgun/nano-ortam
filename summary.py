import json,sys,statistics,collections
data=collections.defaultdict(list)
previous={}
def mib(row):
    return sum(s[1] for s in row['storage'].values())/1048576
for line in open(sys.argv[1]):
    row=json.loads(line)
    b,n,t=row['program'],row['count'],row['task']
    row['growth']=mib(row)-mib(previous.get((b,n),row))
    previous[b,n]=row
    data[b,n,t].append(row)
print('binary agents task batches wall_s_median max_client_s avg_busy_cores median_pss_mib store_mib_last growth_mib_total')
for (b,n,t),rows in data.items():
    wall=statistics.median(r['wall'] for r in rows)
    slowest=max(s for r in rows for s,v in r['results'])
    cores=sum(r['cpu'] for r in rows)/sum(r['wall'] for r in rows)
    print(b,n,t,len(rows),*(round(v,3) for v in (wall,slowest,cores,statistics.median(r['pss_kib'] for r in rows)/1024,mib(rows[-1]),sum(r['growth'] for r in rows))))
