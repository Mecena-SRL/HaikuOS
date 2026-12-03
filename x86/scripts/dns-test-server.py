#!/usr/bin/env python3
"""Server DNS di prova per QEMU: risponde 10.0.2.2 a ogni domanda A.
Modi: udp (porta 53, in chiaro), dot (853, DNS su TLS), doh (443, DNS su HTTPS).
Uso: dns-test-server.py MODO [CERT KEY]"""
import socket, ssl, sys, threading, struct
from http.server import BaseHTTPRequestHandler, HTTPServer

def answer(q):
    i = 12
    while q[i]:
        i += 1 + q[i]
    i += 5
    # Domanda copiata senza i record aggiuntivi (OPT), poi un record A con TTL 60.
    r = q[:2] + b"\x81\x80" + q[4:6] + b"\x00\x01\x00\x00\x00\x00" + q[12:i]
    return r + b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04" + bytes([10, 0, 2, 2])

def ctx():
    c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    c.load_cert_chain(sys.argv[2], sys.argv[3])
    return c

mode = sys.argv[1]
if mode == "udp":
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 53))
    while True:
        q, a = s.recvfrom(512)
        s.sendto(answer(q), a)
elif mode == "dot":
    c = ctx()
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", 853)); s.listen(8)
    def serve(conn):
        try:
            t = c.wrap_socket(conn, server_side=True)
            f = t.makefile("rb")
            n = struct.unpack(">H", f.read(2))[0]
            r = answer(f.read(n))
            t.sendall(struct.pack(">H", len(r)) + r)
            print("dot: risposta inviata", flush=True)
            t.close()
        except Exception as e:
            print("dot:", e, flush=True)
    while True:
        conn, _ = s.accept()
        threading.Thread(target=serve, args=(conn,), daemon=True).start()
elif mode == "doh":
    class H(BaseHTTPRequestHandler):
        def do_POST(self):
            q = self.rfile.read(int(self.headers["Content-Length"]))
            ok = self.path == "/dns-query" and self.headers["Content-Type"] == "application/dns-message"
            r = answer(q) if ok else b""
            self.send_response(200 if ok else 400)
            self.send_header("Content-Type", "application/dns-message")
            self.send_header("Content-Length", str(len(r)))
            self.end_headers()
            self.wfile.write(r)
            print("doh:", self.path, "ua=%r" % self.headers.get("User-Agent"), flush=True)
    srv = HTTPServer(("127.0.0.1", 443), H)
    srv.socket = ctx().wrap_socket(srv.socket, server_side=True)
    srv.serve_forever()
