#!/usr/bin/env python3
"""Server NBD minimo per le prove: serve un file e, da SIGUSR1 in poi, ritarda le risposte.

Uso: nbd-lento.py socket immagine RITARDO_S QUANTE   (QUANTE richieste lente; 0 = tutte)
Il protocollo è quello "fixed newstyle", solo ciò che usa QEMU.
"""
import os
import signal
import socket
import struct
import sys
import threading
import time

path, image, delay, many = sys.argv[1], sys.argv[2], float(sys.argv[3]), int(sys.argv[4])
fd = os.open(image, os.O_RDWR)
size = os.fstat(fd).st_size
FLAGS = 1 | 4  # HAS_FLAGS, SEND_FLUSH
slow = {"on": False, "left": many}
signal.signal(signal.SIGUSR1, lambda *_: slow.update(on=True))
lock = threading.Lock()


def rx(c, n):
    b = b""
    while len(b) < n:
        p = c.recv(n - len(b))
        if not p:
            raise EOFError
        b += p
    return b


def answer(c, wait, handle, typ, off, n, data):
    time.sleep(wait)
    out = b""
    if typ == 0:
        out = os.pread(fd, n, off)
    elif typ == 1:
        os.pwrite(fd, data, off)
    with lock:
        c.sendall(struct.pack(">IIQ", 0x67446698, 0, handle) + out)


def serve(c):
    c.sendall(b"NBDMAGICIHAVEOPT" + struct.pack(">H", 3))
    rx(c, 4)
    while True:
        _, opt, n = struct.unpack(">8sII", rx(c, 16))
        rx(c, n)
        rep = lambda t, d=b"": c.sendall(struct.pack(">QIII", 0x3E889045565A9, opt, t, len(d)) + d)
        if opt == 7:  # GO
            rep(3, struct.pack(">HQH", 0, size, FLAGS))
            rep(1)
            break
        if opt == 1:  # EXPORT_NAME
            c.sendall(struct.pack(">QH", size, FLAGS))
            break
        rep(0x80000001)  # non supportata
    while True:
        _, _, typ, handle, off, n = struct.unpack(">IHHQQI", rx(c, 28))
        if typ == 2:
            return
        data = rx(c, n) if typ == 1 else b""
        wait = 0
        if slow["on"] and (many == 0 or slow["left"] > 0):
            slow["left"] -= 1
            wait = delay
        if wait:
            threading.Thread(target=answer, args=(c, wait, handle, typ, off, n, data), daemon=True).start()
        else:
            answer(c, 0, handle, typ, off, n, data)


s = socket.socket(socket.AF_UNIX)
s.bind(path)
s.listen()
while True:
    conn, _ = s.accept()
    try:
        serve(conn)
    except (EOFError, OSError):
        pass
