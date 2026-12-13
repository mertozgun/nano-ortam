import sys,subprocess as sp,time,sqlite3,pathlib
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
def rebuild():
    p=P('z/crc32.c')
    p.write_text(p.read_text()+'\n')
    cmd('cd z && make -j2 && make test')
def db():
    c=sqlite3.connect('tasks.db')
    assert c.execute('pragma journal_mode=WAL').fetchone()==('wal',)
    c.execute('pragma synchronous=FULL')
    assert c.execute('pragma synchronous').fetchone()==(2,)
    c.execute('create table if not exists t(v)')
    for i in range(100):
        c.execute('insert into t values(?)',(i,))
        c.commit()
    assert c.execute('pragma integrity_check').fetchone()==('ok',)
    c.close()
def verify():
    c=sqlite3.connect('file:tasks.db?mode=ro',uri=True)
    assert c.execute('pragma integrity_check').fetchone()==('ok',)
    assert c.execute('select count(*),sum(v) from t').fetchone()==(300,14850)
    c.close()
    assert cmd('PYTHONPATH=packages python3 -c "import click;print(click.__version__)"').strip()==b'8.1.8'
    cmd('cd z && make test')
for k in sys.argv[1:]:
    try: timed(k,globals()[k])
    except sp.CalledProcessError as e:
        print(e.output[-1200:] if e.output else e)
        raise
