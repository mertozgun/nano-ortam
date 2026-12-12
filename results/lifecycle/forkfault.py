from pilot import *
import socket,json
h=Path(os.environ['ORTAM_HOME'])
d=Path(json.loads((h/'seed.live').read_text())['dir'])
def q(cmd,**args):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(8)
        s.connect(str(d/'qmp'))
        f=s.makefile('rb')
        f.readline()
        for request in [dict(execute="qmp_capabilities"),dict(execute=cmd,arguments=args)]:
            s.sendall(json.dumps(request).encode()+b'\n')
            while True:
                v=json.loads(f.readline())
                if 'event' not in v: break
            assert 'return' in v,v
        return v['return']
print("before",q('query-status'))
q("set-action",shutdown="pause")
try:
    guest("seed","sudo","systemd-run","--on-active=2s","--timer-property=AccuracySec=100ms","--quiet","systemctl","poweroff")
    for _ in range(120):
        st=q('query-status')['status']
        if st=='shutdown':break
        sleep(.25)
    print("trigger",st)
    assert st=='shutdown'
    r=subprocess.run(['ortam','fork','seed','--ephemeral','mac0','mac1'],stderr=subprocess.PIPE,timeout=45)
    print("capture",r.returncode,r.stderr.decode().replace(str(h),'HOME'))
    print("after",q("query-status"))
    print('child launches',len(list(h.glob('mac*.log'))))
    assert r.returncode!=0 and not list(h.glob('mac*.log'))
    assert b'shutdown' in r.stderr
    print("PASS")
finally:
    try:q('quit')
    except (ValueError,OSError):pass
    for _ in range(150):
        if not vm("ps"):break
        sleep(.2)
