import os,json,socket,time
from pathlib import Path

def observe(name):
    home=Path(os.environ["ORTAM_HOME"])
    d=Path(json.loads((home/(name+'.live')).read_text())['dir'])
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(4)
        s.connect(str(d/'qmp'))
        f=s.makefile('rb')
        f.readline()
        def q(cmd,**args):
            s.sendall(json.dumps(dict(execute=cmd,arguments=args)).encode()+b'\n')
            while True:
                v=json.loads(f.readline())
                if 'event' not in v:return v.get('return',v)
        q("qmp_capabilities")
        for _ in range(2):
            print("health",name,q("query-status"),q('query-cpus-fast')[0]['thread-id'])
            for info in ['info irq','info network','info usernet','info blockstats']:
                print(name,info,str(q("human-monitor-command",**{"command-line":info}))[:600])
            print(name,'serial', (d/'boot.log').stat().st_size)
            time.sleep(2)
