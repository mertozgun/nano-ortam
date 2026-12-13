import os,sys,subprocess as sp,time,shutil,sqlite3,statistics,json,pathlib
P=pathlib.Path
def timed(label,fn):
    t=time.monotonic()
    value=fn()
    print('step',label,round(time.monotonic()-t,5),flush=True)
    return value
def cmd(command):
    return sp.check_output(command,shell=True,stderr=sp.STDOUT)
def setup():
    timed('clone',lambda:cmd('git clone --quiet code.bundle z'))
    timed('install',lambda:cmd('python3 -m pip install --no-cache-dir --no-index --target packages --find-links=. click==8.1.8'))
    assert cmd('PYTHONPATH=packages python3 -c "import click;print(click.__version__)"').strip()==b'8.1.8'
    timed('configure',lambda:cmd('cd z && ./configure --static'))
    timed('compile',lambda:cmd('cd z && make -j2'))
    timed('test',lambda:cmd('cd z && make test'))
def edit():
    p=P('z/crc32.c')
    p.write_text(p.read_text()+'\n/* verified by rebuild */\n')
    timed('rebuild',lambda:cmd('cd z && make -j2 && make test'))
    files=[f for f in P('z').rglob('*') if f.is_file() and '.git' not in f.parts and b'\x00' not in f.read_bytes() and f.suffix not in ('.a','.o','.gz','.png')]
    def rewrite():
        for f in files:
            f.write_bytes(f.read_bytes()+b'\n')
    print('edited',len(files))
    timed('edit',rewrite)
    timed('diff',lambda:cmd('cd z && git diff --stat'))
    timed('build-after-edit',lambda:cmd('cd z && make -j2 && make test'))
def browser():
    P('demo.html').write_text('<button onclick="this.textContent=3*7">go</button><script>document.querySelector("button").click()</script>')
    c=shutil.which('google-chrome') or shutil.which('chromium')
    assert b'>21</button>' in timed('browser',lambda:sp.check_output([c,'--headless','--disable-gpu','--disable-background-networking','--no-first-run','--dump-dom',P('demo.html').resolve().as_uri()],timeout=35))
def db():
    c=sqlite3.connect('tasks.db')
    c.execute('pragma journal_mode=WAL')
    c.execute('pragma synchronous=FULL')
    c.execute('create table if not exists t(v)')
    for i in range(100):
        c.execute('insert into t values(?)',(i,))
        c.commit()
    assert c.execute('pragma integrity_check').fetchone()==('ok',)
    c.close()
for k in sys.argv[1:]:
    try: timed(k,globals()[k])
    except sp.CalledProcessError as e:
        print(e.output[-1200:] if e.output else e)
        raise
