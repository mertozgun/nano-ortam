import os,tempfile,resource,socket,select,errno,time
with tempfile.TemporaryDirectory() as d:
    listener=socket.socket(socket.AF_UNIX)
    listener.bind(d+'/control')
    listener.listen()
    listener.setblocking(False)
    client=socket.socket(socket.AF_UNIX)
    client.connect(d+'/control')
    poll=select.poll()
    poll.register(listener,select.POLLIN)
    limits=resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE,(32,limits[1]))
    fds=[]
    try:
        while True:
            fds.append(os.open('/dev/null',os.O_RDONLY))
    except OSError as e: assert e.errno==errno.EMFILE
    for wait in [0,.025]:
        start=time.monotonic()
        for i in range(10):
            try: listener.accept();raise AssertionError()
            except OSError as e: assert e.errno==errno.EMFILE
            if wait: time.sleep(wait)
            assert poll.poll(250)[0][1] & select.POLLIN
        print('10 queued failures',wait,'elapsed ms',round(1000*(time.monotonic()-start),3))
    for f in fds: os.close(f)
    conn,_=listener.accept()
    conn.close()
    print('accepted after release')
