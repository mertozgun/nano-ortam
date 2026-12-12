from pathlib import Path
import shutil,time,subprocess
home=Path(__import__('os').environ['ORTAM_HOME'])
for binary in ('old','new','new','old')*3:
 def run(*a):
    return subprocess.check_output(['./'+binary,*a],timeout=150).strip()
 assert not run('ps')
 assert shutil.disk_usage(home).free>1400*2**20
 t=time.monotonic()
 try:
    run('fork','seed','--from-template','worker')
    ready=time.monotonic()
    assert run('exec','worker','--','sh','-ec','test -f project; echo done')==b'done'
    first=time.monotonic()
    assert run('exec','worker','--','sha256sum','-c','digest')==b'project: OK'
    print('sample',binary,*[round(x,5) for x in (ready-t,first-t,time.monotonic()-first)])
 finally:
    if b'worker' in run('ps'):run('stop','worker')
 time.sleep(.5)
print('PASS')
