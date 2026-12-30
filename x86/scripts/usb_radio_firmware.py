"""Un controller Bluetooth che si accende senza programma: finché non lo riceve intero e giusto non è un controller.
Quello dei Mac il programma ce l'ha dentro: di diverso ha come si presenta."""
import lzma, struct, tarfile


def file(archive, name):
    with lzma.open(f"../firmware/bluetooth/{archive}.tar.lzma") as f: return tarfile.open(fileobj=f).extractfile(name).read()


class Intel:
    """AX201: risponde sulla pipe dei dati, e riscontra ogni pezzo."""
    VID, PID = 0x8087, 0x0026

    def __init__(s, event, bulk, say, die):
        s.event, s.bulk, s.say, s.die = event, bulk, say, die
        s.sfi, s.ddc = file("intel-ax200", "ibt-20-1-3.sfi"), file("intel-ax200", "ibt-20-1-3.ddc")
        s.reset()

    def reset(s): s.got, s.conf, s.run, s.up = {k: b"" for k in range(4)}, b"", False, False

    def done(s, op, ret, to=None): (to or s.bulk)(0x0E, struct.pack("<BH", 1, op) + ret)

    def data(s, b):
        op, n, kind = struct.unpack("<HBB", b[:4])
        if op != 0xFC09 or n != len(b) - 3 or s.run: s.die("pezzo di firmware")
        s.got[kind] += b[4:]
        f, g = s.sfi, s.got
        whole = (g[0], g[3], g[2], g[1]) == (f[:128], f[128:384], f[388:644], f[644:])
        if len(g[1]) > len(f) - 644 or len(g[1]) == len(f) - 644 and not whole: s.die("firmware diverso")
        s.done(op, b"\0")
        if whole:
            s.say("firmware intero,", len(f), "byte"); s.run = True
            s.bulk(0xFF, bytes([6, 0, 9, 0xFC, 0]))

    def command(s, op, p):
        """Vero se il comando è per il controller già acceso."""
        if op == 0xFC05: s.done(op, bytes([0, 0x37, 0x14, 1, 6, 3, 0, 1, 20, 0]))
        elif op == 0xFC0D and not s.up: s.done(op, bytes(22))
        elif op == 0xFC01 and s.run and p[:4] == b"\0\1\0\1":
            s.up = True; s.event(0xFF, bytes([2] + [0] * 6))
        elif op == 0xFC8B and s.up: s.conf += p; s.done(op, b"\0", s.event)
        elif s.up and s.conf == s.ddc: return True
        else: s.die(f"comando {op:04x} senza firmware")


class Lunar(Intel):
    """AX211 dei portatili Lunar Lake: due programmi, il primo sa solo prendere il secondo. Dal pacco di sistema."""
    PID = 0x0037
    NAMES = ["ibt-0190-0041-iml", "ibt-0190-0041-usb"]

    def __init__(s, *a):
        s.files = [file("pacco/intel-0190", n + ".sfi") for n in Lunar.NAMES]
        super().__init__(*a)
        s.ddc = file("pacco/intel-0190", Lunar.NAMES[1] + ".ddc")

    def reset(s):
        super().reset(); s.stage = 0

    def data(s, b):
        op, n, kind = struct.unpack("<HBB", b[:4])
        if op != 0xFC09 or n != len(b) - 3 or s.run: s.die("pezzo di firmware")
        s.got[kind] += b[4:]
        f, g = s.files[s.stage], s.got
        whole = (g[0], g[3], g[2], g[1]) == (f[644:772], f[772:868], f[868:964], f[964:])
        if len(g[1]) > len(f) - 964 or len(g[1]) == len(f) - 964 and not whole: s.die("firmware diverso")
        s.done(op, b"\0")
        if whole:
            s.say("firmware intero,", len(f), "byte"); s.run = True
            s.bulk(0xFF, bytes([6, 0, 9, 0xFC, 0]))

    def command(s, op, p):
        if op == 0xFC05 and p == b"\xFF":
            fields = {0x10: struct.pack("<I", 0x1000900), 0x11: struct.pack("<I", 0x410), 0x12: struct.pack("<I", 0x223700),
                      0x1C: bytes([3 if s.up else s.stage + 1]), 0x2F: b"\1", 0x50: b"usb\0" if s.stage else b""}
            s.done(op, b"\0" + b"".join(bytes([k, len(v)]) + v for k, v in fields.items()))
        elif op == 0xFC01 and s.run and p[:4] == b"\0\1\0\1" and s.stage == 0:
            s.stage, s.run, s.got = 1, False, {k: b"" for k in range(4)}
            s.event(0xFF, bytes([2] + [0] * 6))
        elif op == 0xFC0D: s.die("comando dei vecchi Intel")
        else: return super().command(op, p)


class Realtek:
    """RTL8761B, quello delle chiavette più comuni."""
    VID, PID = 0x0BDA, 0x8771

    def __init__(s, event, bulk, say, die):
        s.event, s.say, s.die = event, say, die
        f, c = file("realtek", "rtl8761bu_fw.bin"), file("realtek", "rtl8761bu_config.bin")
        n = struct.unpack_from("<H", f, 12)[0]
        k = struct.unpack_from(f"<{n}H", f, 14).index(2)
        size, at = struct.unpack_from("<H", f, 14 + 2 * (n + k))[0], struct.unpack_from("<I", f, 14 + 4 * (n + k))[0]
        s.want = f[at:at + size - 4] + f[8:12] + c
        s.reset()

    def reset(s): s.got, s.n, s.up = b"", 0, False

    def data(s, b): s.die("dati senza firmware")

    def command(s, op, p):
        done = lambda ret: s.event(0x0E, struct.pack("<BH", 1, op) + ret)
        if s.up: return True
        if op == 0x0C03: done(b"\0")
        elif op == 0x1001: done(struct.pack("<BBHBHH", 0, 10, 0x0B, 10, 0x5D, 0x8761))
        elif op == 0xFC6D: done(b"\0\1")
        elif op == 0xFC20:
            if p[0] & 127 != s.n: s.die("pezzo di firmware fuori posto")
            s.got += p[1:]; s.n += 1
            if p[0] & 128:
                if s.got != s.want: s.die("firmware diverso")
                s.say("firmware intero,", len(s.got), "byte"); s.up = True
            done(bytes([0, p[0]]))
        else: s.die(f"comando {op:04x} senza firmware")


class Apple:
    """BCM20702 dei MacBook Pro del 2013 (05ac:8289): il controller e la sua interfaccia si dicono «del produttore», e
    ce ne sono altre due (diagnosi e aggiornamento) da lasciare stare. È Bluetooth 4.0: rifiuta i comandi venuti dopo."""
    VID, PID, CLASS = 0x05AC, 0x8289, (0xFF, 1, 1)
    # Classe ed endpoint delle interfacce dopo quella della voce.
    MORE = [((0xFF, 0xFF, 0xFF), [(0x84, 2, 0, 32), (0x04, 2, 0, 32)]), ((0xFE, 1, 1), [])]

    def __init__(s, event, bulk, say, die): s.event, s.die, s.up = event, die, True

    def reset(s): pass

    def data(s, b): s.die("dati senza firmware")

    def command(s, op, p):
        done = lambda ret: s.event(0x0E, struct.pack("<BH", 1, op) + ret)
        if op >> 10 == 63: s.die(f"comando {op:04x} di un altro produttore")
        elif op == 0x1001: done(struct.pack("<BBHBHH", 0, 6, 0x1467, 6, 15, 0x410E))
        elif op in (0x0C7A, 0x0C63, 0x100B) or 0x2020 <= op < 0x2100: done(b"\1")
        else: return True
