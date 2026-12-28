#!/usr/bin/env python3
"""Ponte per test-web.sh: l'host fa da «Internet» per la VM.
DNS su TLS (127.0.0.1:853, certificato di prova) risponde 10.0.2.2 a ogni nome; il ponte su 127.0.0.1:443 legge
il nome (SNI) dal ClientHello e inoltra i byte, senza toccarli, al sito vero (via HTTPS_PROXY se c'è).
Il kernel quindi verifica il certificato VERO del sito con le radici Mozilla.
Uso: web-bridge.py CERT KEY"""
import os, socket, ssl, struct, subprocess, sys, threading, base64, urllib.parse

def sni(h):
    try:
        p = 44 + h[43]; p += 2 + struct.unpack(">H", h[p:p+2])[0]; p += 1 + h[p]
        e = p + 2 + struct.unpack(">H", h[p:p+2])[0]; p += 2
        while p < e:
            t, l = struct.unpack(">HH", h[p:p+4])
            if t == 0:
                return h[p+9:p+4+l].decode()
            p += 4 + l
    except Exception:
        pass

def pipe(a, b):
    try:
        while (d := a.recv(65536)):
            b.sendall(d)
    except OSError:
        pass
    for s in (a, b):
        try: s.shutdown(socket.SHUT_RDWR)
        except OSError: pass

def upstream(host):
    px = os.environ.get("HTTPS_PROXY") or os.environ.get("https_proxy")
    if not px:
        return socket.create_connection((host, 443), 15)
    u = urllib.parse.urlparse(px)
    s = socket.create_connection((u.hostname, u.port), 15)
    hd = f"CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n"
    if u.username:
        hd += "Proxy-Authorization: Basic " + base64.b64encode(f"{urllib.parse.unquote(u.username)}:{urllib.parse.unquote(u.password or '')}".encode()).decode() + "\r\n"
    s.sendall((hd + "\r\n").encode())
    r = b""
    while b"\r\n\r\n" not in r:
        r += s.recv(1)
    if b" 200" not in r.split(b"\r\n")[0]:
        raise OSError(r.split(b"\r\n")[0].decode())
    return s

def serve443(c):
    try:
        h = c.recv(4096, socket.MSG_PEEK)
        host = sni(h)
        print("ponte:", host, flush=True)
        up = upstream(host)
        threading.Thread(target=pipe, args=(c, up), daemon=True).start()
        pipe(up, c)
    except Exception as e:
        print("ponte: errore", e, flush=True)
        c.close()

def serve80(c):
    """In chiaro (l'archivio di Ubuntu, per le app Linux, e `github.prova`, porta $GITHUB_FINTO): il nome sta nella riga Host."""
    try:
        h = b""
        while b"\r\n\r\n" not in h and (d := c.recv(4096)): h += d
        host = next(l.split(b":")[1].strip().decode() for l in h.split(b"\r\n") if l.lower().startswith(b"host:"))
        print("ponte:", host, flush=True)
        up = socket.create_connection(("127.0.0.1", int(os.environ["GITHUB_FINTO"])) if host == "github.prova" else (host, 80), 15); up.sendall(h)
        threading.Thread(target=pipe, args=(c, up), daemon=True).start()
        pipe(up, c)
    except Exception as e:
        print("ponte: errore", e, flush=True)
        c.close()

def dns(conn, ctx):
    def answer(q):
        i = 12
        while q[i]: i += 1 + q[i]
        i += 5
        return q[:2] + b"\x81\x80" + q[4:6] + b"\x00\x01\x00\x00\x00\x00" + q[12:i] + b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04" + bytes([10, 0, 2, 2])
    try:
        t = ctx.wrap_socket(conn, server_side=True); f = t.makefile("rb")
        while (h := f.read(2)):
            r = answer(f.read(struct.unpack(">H", h)[0])); t.sendall(struct.pack(">H", len(r)) + r)
    except Exception as e:
        print("dns:", e, flush=True)

def listen(port):
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", port)); s.listen(32); return s

ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); ctx.load_cert_chain(sys.argv[1], sys.argv[2])
d, w = listen(853), listen(443)
def loop(s, fn, *a):
    while True:
        c, _ = s.accept(); threading.Thread(target=fn, args=(c, *a), daemon=True).start()
threading.Thread(target=loop, args=(d, dns, ctx), daemon=True).start()
threading.Thread(target=loop, args=(listen(80), serve80), daemon=True).start()
loop(w, serve443)
