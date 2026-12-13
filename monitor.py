import os,sys,time,json,re
from pathlib import Path as P

def sample(root):
    def pressure(k):
        return [int(line.split("total=")[-1]) for line in P('/proc/pressure',k).read_text().splitlines()]
    result={'time':time.monotonic(),
        'disks':{t[2]:list(map(int,t[3:])) for t in (l.split() for l in P('/proc/diskstats').read_text().splitlines()) if re.fullmatch('sd[a-z]|nvme[0-9]+n[0-9]+|dm-[0-9]+',t[2])},
        'cpu':list(map(int,P('/proc/stat').read_text().splitlines()[0].split()[1:])),
        'pressure':{k:pressure(k) for k in ['cpu','io','memory']},
        'mem_kib':{l.split(':')[0]:int(l.split()[1]) for l in P('/proc/meminfo').read_text().splitlines() if l.startswith(('MemAvailable','Dirty','Writeback','SwapFree','Cached:'))}}
    for d in ['/tmp','/mnt',str(root)]:
        s=os.statvfs(d)
        result['home' if d==str(root) else d]=[s.f_bavail*s.f_frsize,s.f_ffree]
    files={}
    for path in root.glob('*-home/.vm-*/*'):
        try:
            s=path.stat()
        except OSError:
            continue
        files[path.name]=files.get(path.name,0)+s.st_blocks*512
    result['scratch']=files
    result['log_bytes']=sum(f.stat().st_size for f in root.glob('*-home/*.log') if f.exists())
    return result

def monitor(root):
    start=time.monotonic()
    with open('results-samples.jsonl','a') as f:
        while True:
            try:print(json.dumps(sample(root)),file=f,flush=True)
            except OSError:pass
            start+=1
            time.sleep(max(0,start-time.monotonic()))

def logs(root):
    for log in root.glob('*-home/*.log'):
        lines=log.read_text(errors='replace').splitlines()
        issues={k:sum(k in l.lower() for l in lines) for k in ('error','failed','timeout','panic','no space','i/o','invalid','control:','cannot')}
        print(log.name,len(lines),issues)
