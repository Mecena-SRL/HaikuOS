# Un programma con una finestra, che parla Wayland da solo: lo usa `way.rs`. Dice quello che gli succede.
import array, os, socket, struct
s = socket.socket(socket.AF_UNIX)
s.connect(os.environ["XDG_RUNTIME_DIR"] + "/" + os.environ["WAYLAND_DISPLAY"])
buf, fds, nomi, prima = b"", [], {}, []


def testo(t):
    b = t.encode() + b"\0"
    return struct.pack("<I", len(b)) + b + bytes(-len(b) % 4)


def di(chi, op, *a, fd=None):
    b = b"".join(testo(x) if isinstance(x, str) else struct.pack("<i", x) for x in a)
    m = struct.pack("<IHH", chi & 0xFFFFFFFF, op, 8 + len(b)) + b
    socket.send_fds(s, [m], [fd]) if fd is not None else s.sendall(m)


def senti():
    """Il prossimo messaggio: chi, che cosa, il resto."""
    global buf
    while len(buf) < 8 or len(buf) < struct.unpack_from("<H", buf, 6)[0]:
        d, f, _, _ = socket.recv_fds(s, 4096, 8)
        if not d:
            raise SystemExit("chiuso")
        buf += d
        fds.extend(f)
    chi, op, n = struct.unpack_from("<IHH", buf)
    m, buf = buf[8:n], buf[n:]
    return chi, op, m


def aspetta(chi, op):
    """Il primo messaggio così, anche se è arrivato mentre se ne aspettava un altro."""
    while not (v := [m for m in prima if m[:2] == (chi, op)]):
        prima.append(senti())
        if prima[-1][:2] == (1, 0):
            raise SystemExit(f"errore: {prima[-1][2]}")
    prima.remove(v[0])
    return v[0][2]


def leggi(b, at=0):
    n = struct.unpack_from("<I", b, at)[0]
    return b[at + 4 : at + 3 + n].decode()


def numeri(b):
    return struct.unpack(f"<{len(b) // 4}i", b)


REG, FINE, COMP, SHM, SEAT, DATI, WM, SUP, XSUP, TOP, POOL, BUF, TAST, TOPO, DEV, SORG, FERMI, FERMO, SPINTE, SPINTA = range(2, 22)
di(1, 1, REG)
di(1, 0, FINE)
while (m := senti())[0] != FINE:
    if m[0] == REG:
        nomi[leggi(m[2], 4)] = numeri(m[2][:4])[0]
for n, chi, v in [("wl_compositor", COMP, 4), ("wl_shm", SHM, 1), ("wl_seat", SEAT, 5), ("wl_data_device_manager", DATI, 3), ("xdg_wm_base", WM, 1), ("zwp_pointer_constraints_v1", FERMI, 1), ("zwp_relative_pointer_manager_v1", SPINTE, 1)]:
    di(REG, 0, nomi[n], n, v, chi)
di(SEAT, 1, TAST)
di(SEAT, 0, TOPO)
di(DATI, 1, DEV, SEAT)
mappa = aspetta(TAST, 0)
f = fds.pop(0)
print("tastiera", numeri(mappa)[0], os.pread(f, 10, 0), os.fstat(f).st_size == numeri(mappa)[1])
di(COMP, 0, SUP)
di(WM, 2, XSUP, SUP)
di(XSUP, 1, TOP)
di(TOP, 2, "Prova è")
di(SUP, 6)
print("misura", numeri(aspetta(TOP, 0))[:2])
di(XSUP, 4, numeri(aspetta(XSUP, 0))[0])
L, A = 40, 30
m = os.memfd_create("punti")
os.write(m, array.array("I", [0xFF102030 if x < 20 else 0x80800000 for _ in range(A) for x in range(L)]).tobytes())
di(SHM, 0, POOL, L * A * 4, fd=m)
di(POOL, 0, BUF, 0, L, A, L * 4, 0)
di(SUP, 1, BUF, 0, 0)
di(SUP, 2, 0, 0, L, A)
di(SUP, 6)
aspetta(BUF, 0)
aspetta(TAST, 1)
# Incolla quello che c'è negli appunti, poi ci mette il suo.
off = numeri(aspetta(DEV, 5))[0]
r, w = os.pipe()
di(off, 1, "text/plain;charset=utf-8", fd=w)
os.close(w)
print("incolla", os.fdopen(r, "rb").read().decode())
x = numeri(aspetta(TOPO, 0))[2:]
print("entra", [v / 256 for v in x], "preme", numeri(aspetta(TOPO, 3))[2:])
k = numeri(aspetta(TAST, 3))
di(DATI, 0, SORG)
di(SORG, 0, "image/png")
di(SORG, 0, "text/plain")
di(DEV, 1, SORG, k[0])
t = leggi(aspetta(SORG, 1))
os.write(fds[0], "copiato è".encode())
os.close(fds.pop(0))
print("tasto", k[2:], "copia", t)
# Come un gioco: tutto lo schermo e il puntatore fermo; un tasto resta giù finché la persona non lo lascia.
prima.clear()
di(TOP, 11, 0)
m = aspetta(TOP, 0)
print("intera", numeri(m)[:2], numeri(m)[3:])
di(SPINTE, 1, SPINTA, TOPO)
di(FERMI, 1, FERMO, SUP, TOPO, 0, 1)
aspetta(FERMO, 0)
di(SUP, 2, 0, 0, L, A)
di(SUP, 1, BUF, 0, 0)
di(SUP, 6)
print("spinta", [v / 256 for v in numeri(aspetta(SPINTA, 0))[2:4]])
print("giù e su", *[numeri(aspetta(TAST, 3))[2:] for _ in range(4)])
di(FERMO, 0)
di(TOP, 12)
m = aspetta(TOP, 0)
print("com'era", numeri(m)[:2], numeri(m)[3:])
di(SUP, 1, BUF, 0, 0)
di(SUP, 6)
aspetta(TOP, 1)
print("chiude")
