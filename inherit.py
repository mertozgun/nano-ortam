import os,subprocess as sp,tempfile,socket,json
from pathlib import Path
home=Path(tempfile.mkdtemp())/'test'
os.environ['ORTAM_HOME']=str(home)
sock=socket.socket()
sock.bind(('127.0.0.1',0))
sock.listen()
port=sock.getsockname()[1]
def run(*a):
    print(*a,flush=True)
    return sp.check_output(['./new',*a],timeout=150).decode().strip()
def check(name,online,balloon):
    live=json.loads((home/(name+'.live')).read_text())
    assert live['memory']==832 and live['cpus']==1 and live['balloon']==balloon
    for p in Path('/proc').glob('[0-9]*'):
        try:
            if (p/'comm').read_text().startswith('qemu-system') and os.readlink(p/'cwd')==live['dir']:
                cmd=(p/'cmdline').read_bytes().split(b'\0')
                assert b'kvm' in cmd
                assert (b'virtio-balloon-pci,free-page-reporting=on' in cmd)==balloon
                assert any((b'restrict=off,' if online else b'restrict=on,') in arg for arg in cmd)
                break
        except OSError:
            pass
    else:
        raise AssertionError('missing qemu')
    result=run('exec',name,'--','python3','-c',f'''
import socket,glob
assert bool(glob.glob('/sys/bus/virtio/drivers/virtio_balloon/virtio*'))=={balloon}
s=socket.socket()
s.settimeout(3)
assert (s.connect_ex(('10.0.2.2',{port}))==0)=={online}
print(open('/proc/sys/kernel/random/boot_id').read().strip())
''')
    print(name,online,balloon,result)
    return result
run('import','base','debian.qcow2')
run('up','parent','--internet','--memory','832','--cpus','1')
boot=check('parent',True,True)
run('fork','parent','--offline','child')
assert check('child',False,True)==boot
run('fork','child','--internet','grandchild')
assert check('grandchild',True,True)==boot
run('suspend','parent')
run('fork','parent','copy')
assert check('copy',True,True)==boot
run('fork','parent','--offline','isolated')
assert check('isolated',False,True)==boot
run('up','parent')
assert check('parent',True,True)==boot
for n,online in [('parent',True),('copy',True),('child',False),('grandchild',True),('isolated',False)]:
    run('stop',n)
    run('up',n)
    assert check(n,online,online)!=boot
    run('stop',n)
print('PASS')
