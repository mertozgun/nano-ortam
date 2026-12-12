import json,subprocess,tempfile,time
def start(path,extra):
    p=subprocess.Popen(['qemu-system-x86_64','-machine','pc,accel=tcg','-m','32M','-nodefaults','-display','none','-S','-no-shutdown','-no-reboot','-qmp','stdio',*extra],stdin=subprocess.PIPE,stdout=subprocess.PIPE,cwd=path)
    def call(cmd,**args):
        p.stdin.write(json.dumps(dict(execute=cmd,arguments=args)).encode()+b'\n')
        p.stdin.flush()
        while True:
            x=json.loads(p.stdout.readline())
            if 'return' in x:return x['return']
            if 'error' in x:return x['error']
    call('qmp_capabilities')
    return p,call
def migrate(q,cmd):
    print(cmd,q(cmd,uri='file:devices'))
    for i in range(500):
        st=q('query-migrate').get('status')
        if st=='completed':return
        time.sleep(.01)
    raise RuntimeError(st)
for error in [False,True]:
    with tempfile.TemporaryDirectory() as d:
        a,p=start(d,[])
        b,c=start(d,['-incoming','defer'])
        try:
            p('cont')
            time.sleep(1)
            if error:p('human-monitor-command',**{'command-line':'o /h 0x604 0x2000'})
            time.sleep(.2)
            print('source',p('query-status'),p('stop'),p('query-status'))
            migrate(p,'migrate')
            migrate(c,'migrate-incoming')
            print('parent',p('cont'),p('query-status'))
            print('child',c('query-status'),c('cont'))
        finally:
            a.kill();b.kill();a.wait();b.wait()
