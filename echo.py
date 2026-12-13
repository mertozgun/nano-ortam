import socket,socketserver,sys

endpoint=('127.0.0.1',17237)
class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.setsockopt(socket.IPPROTO_TCP,socket.TCP_NODELAY,1)
        while data:=self.request.recv(128):
            self.request.sendall(data)

if len(sys.argv)>1:
    with socket.create_connection(endpoint,timeout=5) as conn:
        conn.sendall(b'x')
        assert conn.recv(1)==b'x'
else:
    with socketserver.ThreadingTCPServer(endpoint,Handler) as server:
        server.serve_forever()
