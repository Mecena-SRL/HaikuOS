#!/usr/bin/env python3
"""Server DNS su TLS (853) per test-dns-qualita.sh. Comportamento dal primo nome: nx = NXDOMAIN, cn = CNAME poi A,
slow = risponde dopo 2 s, dead = non risponde mai, spoof = risposta con identificativo sbagliato, altro = A 10.0.2.2 TTL 60.
AAAA: sempre senza record (NOERROR vuoto). Ogni domanda finisce nel log. Uso: dns-bench-server.py CERT KEY"""
import socket, ssl, struct, sys, threading, time

def parse(q):
    i = 12; labels = []
    while q[i]:
        labels.append(q[i + 1:i + 1 + q[i]].decode()); i += 1 + q[i]
    return labels, struct.unpack(">H", q[i + 1:i + 3])[0], i + 5

def answer(q):
    labels, t, end = parse(q)
    kind = labels[0]
    head = q[:2] + b"\x81\x80" + q[4:6]
    qs = q[12:end]
    if kind == "nx":
        return head[:3] + b"\x83" + q[4:6] + b"\0\0\0\0\0\0" + qs
    if t == 28:
        return head + b"\0\0\0\0\0\0" + qs
    a = b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04" + bytes([10, 0, 2, 2])
    if kind == "cn":
        cname = b"\xc0\x0c\x00\x05\x00\x01\x00\x00\x00\x3c\x00\x0d\x05" + b"vero\x04" + b"test\x00"[:0]
        target = b"\x04vero\x04test\x00"
        cn = b"\xc0\x0c\x00\x05\x00\x01\x00\x00\x00\x3c" + struct.pack(">H", len(target)) + target
        a2 = target + b"\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04" + bytes([10, 0, 2, 2])
        return head + b"\x00\x02\0\0\0\0" + qs + cn + a2
    return head + b"\x00\x01\0\0\0\0" + qs + a

ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); ctx.load_cert_chain(sys.argv[1], sys.argv[2])
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(("127.0.0.1", 853)); s.listen(16)
def serve(conn):
    try:
        t = ctx.wrap_socket(conn, server_side=True); f = t.makefile("rb")
        while (h := f.read(2)):
            q = f.read(struct.unpack(">H", h)[0])
            labels, ty, _ = parse(q)
            print(f"q {'.'.join(labels)} {ty}", flush=True)
            if labels[0] == "dead": time.sleep(60); break
            if labels[0] == "slow": time.sleep(2)
            r = answer(q)
            if labels[0] == "spoof": r = bytes([r[0] ^ 1]) + r[1:]
            t.sendall(struct.pack(">H", len(r)) + r)
    except Exception as e:
        print("err", e, flush=True)
while True:
    c, _ = s.accept(); threading.Thread(target=serve, args=(c,), daemon=True).start()
