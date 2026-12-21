#!/usr/bin/env python3
"""Rete di prova per IPv6 in QEMU (scripts/test-ipv6.sh).
- DNS su 127.0.0.1:53 (10.0.2.2 per l'ospite): A 10.0.2.2 per tutti; AAAA fec0::2 per doppio.*,
  AAAA 2001:db8::1 (irraggiungibile) per rotto6.*, nessun AAAA per gli altri.
- HTTP IPv4 su 127.0.0.1:8086 (10.0.2.2:8086 per l'ospite): «ciao da <client> via ipv4».
- Con PORTA: router e host IPv6 a livello 2 su un hub di QEMU (netdev dgram verso 127.0.0.1:PORTA,
  QEMU ascolta su PORTA-1). L'host di questa macchina non ha IPv6, quindi l'IPv6 lo fa questo
  script: annuncio del router fe80::2 con il prefisso fec0::/64 (come QEMU), risposte NDP per
  fe80::2 e fec0::2, un TCP minimo su fec0::2:8086 che risponde «ciao da <client> via ipv6».
Uso: ipv6-test-net.py [PORTA]"""
import socket, struct, sys, threading, time

def dns():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 53))
    while True:
        q, a = s.recvfrom(512)
        i = 12
        while q[i]:
            i += 1 + q[i]
        name, t = q[12:i].lower(), q[i + 1:i + 3]
        i += 5
        rr = None
        if t == b"\x00\x01":
            rr = bytes([10, 0, 2, 2])
        elif t == b"\x00\x1c" and b"doppio" in name:
            rr = bytes.fromhex("fec00000000000000000000000000002")
        elif t == b"\x00\x1c" and b"rotto6" in name:
            rr = bytes.fromhex("20010db8000000000000000000000001")
        r = q[:2] + b"\x81\x80" + q[4:6] + (b"\x00\x01" if rr else b"\x00\x00") + b"\x00\x00\x00\x00" + q[12:i]
        if rr:
            r += b"\xc0\x0c" + t + b"\x00\x01\x00\x00\x00\x3c" + len(rr).to_bytes(2, "big") + rr
        s.sendto(r, a)
        print("dns", name, "AAAA" if t == b"\x00\x1c" else "A", flush=True)

def page(who, fam):
    body = f"ciao da {who} via {fam}\n".encode()
    return b"HTTP/1.1 200 OK\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % len(body) + body

def http4():
    h = socket.socket()
    h.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    h.bind(("127.0.0.1", 8086)); h.listen(8)
    while True:
        c, a = h.accept()
        c.recv(4096)
        c.sendall(page(a[0], "ipv4"))
        c.close()
        print("http ipv4", a[0], flush=True)

MAC = bytes.fromhex("5254000000fe")
LL = bytes.fromhex("fe800000000000000000000000000002")
HOST = bytes.fromhex("fec00000000000000000000000000002")

def csum(b):
    if len(b) % 2:
        b += b"\0"
    s = sum(struct.unpack(">%dH" % (len(b) // 2), b))
    while s >> 16:
        s = (s & 0xFFFF) + (s >> 16)
    return ~s & 0xFFFF

def ip6(dmac, src, dst, nh, pl, hop=64):
    c = csum(src + dst + struct.pack(">IxxxB", len(pl), nh) + pl)
    off = 2 if nh == 58 else 16
    pl = pl[:off] + struct.pack(">H", c) + pl[off + 2:]
    return dmac + MAC + b"\x86\xdd" + struct.pack(">IHBB", 0x60000000, len(pl), nh, hop) + src + dst + pl

def l2(port):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", port)); s.settimeout(1)
    peer = ("127.0.0.1", port - 1)
    def ra():
        pl = struct.pack(">BBHBBHII", 134, 0, 0, 64, 0, 1800, 0, 0)
        pl += struct.pack(">BBBBIII", 3, 4, 64, 0xC0, 86400, 14400, 0) + HOST[:8] + b"\0" * 8
        pl += b"\x01\x01" + MAC
        s.sendto(ip6(bytes.fromhex("333300000001"), LL, bytes.fromhex("ff020000000000000000000000000001"), 58, pl, 255), peer)
    conns = {}
    last = 0
    while True:
        if time.time() - last > 3:
            ra(); last = time.time()
        try:
            f, _ = s.recvfrom(2048)
        except socket.timeout:
            continue
        if f[12:14] != b"\x86\xdd" or len(f) < 54:
            continue
        smac, nh, src, dst, pl = f[6:12], f[20], f[22:38], f[38:54], f[54:]
        if nh == 58 and pl[0] == 133:
            ra(); last = time.time()
        elif nh == 58 and pl[0] == 135 and pl[8:24] in (LL, HOST) and src != b"\0" * 16:
            na = struct.pack(">BBHI", 136, 0, 0, 0x60000000) + pl[8:24] + b"\x02\x01" + MAC
            s.sendto(ip6(smac, pl[8:24], src, 58, na, 255), peer)
        elif nh == 6 and dst == HOST and struct.unpack(">H", pl[2:4])[0] == 8086:
            sp = struct.unpack(">H", pl[0:2])[0]
            seq, ack = struct.unpack(">II", pl[4:12])
            fl, data = pl[13], pl[(pl[12] >> 4) * 4:]
            key = (src, sp)
            def tx(seq_, ack_, flags, data=b""):
                seg = struct.pack(">HHIIBBHHH", 8086, sp, seq_, ack_, 0x50, flags, 65535, 0, 0) + data
                s.sendto(ip6(smac, HOST, src, 6, seg), peer)
            if fl & 0x02:  # SYN
                conns[key] = [1000, seq + 1, b""]
                tx(1000, seq + 1, 0x12)
                continue
            c = conns.get(key)
            if not c:
                continue
            if fl & 0x04:  # RST
                conns.pop(key, None)
                continue
            if data and seq == c[1]:
                c[1] += len(data); c[2] += data
                if b"\r\n\r\n" in c[2]:
                    who = socket.inet_ntop(socket.AF_INET6, src) if hasattr(socket, "inet_ntop") else src.hex()
                    resp = page(who, "ipv6")
                    tx(1001, c[1], 0x19, resp)  # FIN|PSH|ACK
                    c[0] = 1001 + len(resp) + 1
                    print("http ipv6", who, flush=True)
                else:
                    tx(1001, c[1], 0x10)
            if fl & 0x01:  # FIN
                c[1] = seq + len(data) + 1
                tx(c[0], c[1], 0x10)
                conns.pop(key, None)

threading.Thread(target=dns, daemon=True).start()
threading.Thread(target=http4, daemon=True).start()
if len(sys.argv) > 1:
    l2(int(sys.argv[1]))
else:
    threading.Event().wait()
