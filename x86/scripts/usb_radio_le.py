"""Controller Bluetooth e dispositivi in aria, per `usb-radio-finta.py`: una tastiera LE (Secure Connections,
numero da scrivere), un mouse LE (modo vecchio, indirizzo che cambia a ogni ritorno), e di classici una tastiera
(`usb_radio_classico.py`) e delle cuffie (`usb_radio_cuffie.py`).
La crittografia è quella di `cryptography`: niente in comune con quella del sistema."""
import json, os, re, struct, time
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from cryptography.hazmat.primitives.cmac import CMAC
from usb_radio_classico import Tastiera
from usb_radio_cuffie import Cuffie

ME = bytes([6, 5, 4, 3, 2, 0xA0])
rev = lambda b: b[::-1]
xor = lambda a, b: bytes(x ^ y for x, y in zip(a, b))
def e(k, b): return Cipher(algorithms.AES(k), modes.ECB()).encryptor().update(b)
def cmac(k, m): c = CMAC(algorithms.AES(k)); c.update(m); return c.finalize()
def f5(w, n1, n2, a1, a2):
    t = cmac(bytes.fromhex("6C888391AAF5A53860370BDB5A6083BE"), w)
    return [cmac(t, bytes([i]) + b"btle" + n1 + n2 + a1 + a2 + b"\x01\x00") for i in (0, 1)]
def c1(k, r, preq, pres, ia, ra):
    p1 = pres + preq + ra[:1] + ia[:1]
    return e(k, xor(e(k, xor(r, p1)), bytes(4) + ia[1:] + ra[1:]))

KEYS = bytes.fromhex("05010906a101850105 0719e029e71500250175019508 8102 950175088101 95057501050819012905 9102 95017503 9101 0507190029651500256575089506 8100c0".replace(" ", ""))
MOVES = bytes.fromhex("05010902a1010901a100 0509190129081500250195087501 8102 05010930093116018026ff7f75109502 8106 0938 1581257f 75089501 8106 c0c0".replace(" ", ""))

class Peer:
    def __init__(s, le, name, handle, modern, desc, report):
        s.le, s.name, s.h, s.modern, s.map, s.report = le, name, handle, modern, desc, report
        s.id = bytes([handle, 2, 3, 4, 5, 0xC6 if modern else 0x10])
        s.irk = bytes(range(16)) if not modern else None
        s.ltk = None; s.up = False; s.drop()

    def drop(s):
        s.up = s.crypt = False; s.stk = s.his = None; s.sent = 0; s.part = b""
        s.kind, s.addr = 1, s.id
        if s.irk:
            p = bytes([0x40 | os.urandom(1)[0] & 0x3F]) + os.urandom(2)
            s.addr = rev(p + e(rev(s.irk), bytes(13) + p)[13:])

    full = lambda s: bytes([s.kind]) + rev(s.addr)

    def say(s, cid, m): s.le.radio(s.h, struct.pack("<HH", len(m), cid) + m)

    def smp(s, m):
        op, m = m[0], m[1:]
        ia, ra = b"\0" + rev(ME), s.full()
        r = lambda x, m=b"": s.say(6, bytes([x]) + m)
        if op == 1:
            s.req = m; s.round = 0; s.code = None
            s.res = bytes([2 if s.modern else 3, 0, 0x0D if s.modern else 1, 16, 0, 1 if s.modern else 3]); r(2, s.res)
        elif op == 5: s.le.say(s.name, "abbinamento annullato", m.hex())
        elif op == 0x0C:
            k = ec.generate_private_key(ec.SECP256R1()); n = k.public_key().public_numbers()
            x, y = rev(m[:32]), rev(m[32:])
            s.x, s.his = n.x.to_bytes(32, "big"), x
            s.dh = k.exchange(ec.ECDH(), ec.EllipticCurvePublicNumbers(int.from_bytes(x, "big"), int.from_bytes(y, "big"), ec.SECP256R1()).public_key())
            r(0x0C, rev(s.x) + rev(n.y.to_bytes(32, "big")))
        elif op == 3 and s.modern:
            if s.code is None: s.code = s.le.typed()
            s.bit = bytes([0x80 | s.code >> s.round & 1]); s.conf = rev(m); s.nb = os.urandom(16)
            r(3, rev(cmac(s.nb, s.x + s.his + s.bit)))
        elif op == 4 and s.modern:
            s.na = rev(m)
            if cmac(s.na, s.his + s.x + s.bit) != s.conf: s.le.die("conferma della tastiera")
            s.round += 1; r(4, rev(s.nb))
        elif op == 0x0D:
            if s.round != 20: s.le.die("giri del codice")
            tk = s.code.to_bytes(16, "big"); mac, ltk = f5(s.dh, s.na, s.nb, ia, ra)
            if cmac(mac, s.na + s.nb + tk + bytes([s.req[2], s.req[1], s.req[0]]) + ia + ra) != rev(m): s.le.die("controllo DHKey")
            r(0x0D, rev(cmac(mac, s.nb + s.na + tk + bytes([s.res[2], s.res[1], s.res[0]]) + ra + ia)))
            s.stk = bytes(10) + rev(ltk); s.ltk = s.stk
        elif op in (3, 4):
            preq, pres = rev(b"\x01" + s.req), rev(b"\x02" + s.res)
            if op == 3:
                s.conf = rev(m); s.nb = os.urandom(16)
                return r(3, rev(c1(bytes(16), s.nb, preq, pres, ia, ra)))
            if c1(bytes(16), rev(m), preq, pres, ia, ra) != s.conf: s.le.die("conferma del mouse")
            r(4, rev(s.nb)); s.stk = bytes(10) + rev(e(bytes(16), s.nb[8:] + rev(m)[8:]))
        else: s.le.die(f"SMP {op:x}")

    def encrypt(s, k):
        first = s.stk is not None and k == s.stk
        if not first and k != s.ltk: return False
        s.crypt, s.stk = True, None
        s.le.say(s.name, "cifrato", "(abbinamento)" if first else "(ritorno)")
        return True

    def keys(s):
        """Dopo la prima cifratura: nel modo vecchio la chiave per le prossime volte e chi è."""
        if not s.modern:
            s.ltk = os.urandom(26)
            s.say(6, b"\x06" + s.ltk[10:]); s.say(6, b"\x07" + s.ltk[8:10] + s.ltk[:8])
            s.say(6, b"\x08" + s.irk); s.say(6, b"\x09\x01" + s.id)
        s.le.save()

    def att(s, m):
        if not s.crypt: s.le.die("GATT senza cifratura")
        op = m[0]; h = struct.unpack("<H", m[1:3])[0] if len(m) > 2 else 0
        rid = 1 if s.modern else 0
        u = m[5:]
        if op == 2: a = b"\x03\x40\x00"
        elif op == 6 and h <= 10: a = bytes([7, 10, 0, 20, 0])
        elif op == 8 and u == b"\x03\x28" and h <= 11: a = bytes([9, 7, 11, 0, 2, 12, 0, 0x4B, 0x2A, 14, 0, 0x12, 15, 0, 0x4D, 0x2A])
        elif op == 8 and u == b"\x19\x2A": a = bytes([9, 3, 40, 0, 77 if s.modern else 55])
        elif op == 4 and h <= 16: a = bytes([5, 1, 16, 0, 2, 0x29, 17, 0, 8, 0x29])
        elif op == 0x0A and h == 12: a = b"\x0B" + s.map[:63]
        elif op == 0x0C and h == 12: a = b"\x0D" + s.map[struct.unpack("<H", m[3:5])[0]:][:63]
        elif op == 0x0A and h == 17: a = bytes([0x0B, rid, 1])
        elif op == 0x12 and h == 16: a = b"\x13"; s.sent = time.time() + 0.6
        else: a = bytes([1, op]) + m[1:3] + b"\x0A"
        s.say(4, a)

    def data(s, m):
        """Un messaggio L2CAP intero."""
        n, cid = struct.unpack("<HH", m[:4]); m = m[4:]
        if cid == 6: s.smp(m)
        elif cid == 4: s.att(m)

    def tick(s):
        if s.sent and time.time() > s.sent:
            s.sent = 0; [s.say(4, b"\x1B\x0F\x00" + r) for r in s.report]
            s.le.say(s.name, "rapporti mandati")

class Le:
    def __init__(s, event, acl, say, die, log, store, aac):
        s.event, s.acl, s.say, s.die, s.log, s.store = event, acl, say, die, log, store; s.life = 0  # quante volte la si è attaccata
        s.peers = [Peer(s, "Tastiera finta", 0x40, True, KEYS, [bytes([0, 0, 5, 0, 0, 0, 0, 0]), bytes(8)]),
                   Peer(s, "Mouse finto", 0x41, False, MOVES, [struct.pack("<Bhhb", 0, 300, -3, 0)])]
        s.cuffie = Cuffie(s, os.path.splitext(log)[0], aac); s.tasti = Tastiera(s); c = t = None
        if os.path.exists(store):
            *v, t, c = [bytes.fromhex(k) if k else None for k in json.load(open(store))]
            for p, k in zip(s.peers, v): p.ltk = k
        s.cuffie.key, s.tasti.key = c, t
        s.quiet = None; s.reset()

    def reset(s):
        s.scan = s.trying = None; s.next = 0
        for p in s.peers + [s.tasti, s.cuffie]: p.drop()

    def save(s): json.dump([k.hex() if k else None for k in [p.ltk for p in s.peers] + [s.tasti.key, s.cuffie.key]], open(s.store, "w"))

    def typed(s):
        """Il numero che il sistema ha mostrato: la persona ci mette un attimo."""
        for _ in range(100):
            v = re.findall(rb"prova scrivi (\d{6})", open(s.log, "rb").read())
            if v: return int(v[-1])
            time.sleep(0.05)
        s.die("nessun numero sulla seriale")

    def radio(s, h, m, n=27):
        for i in range(0, len(m), n):
            x = m[i:i + n]; s.acl(struct.pack("<HH", h | (1 if i else 2) << 12, len(x)) + x)

    def command(s, op, p):
        meta = lambda b: s.event(0x3E, b)
        if s.cuffie.command(op, p) or s.tasti.command(op, p): return
        if op in (0x200D, 0x2019, 0x0406, 0x0401, 0x2013): s.event(0x0F, struct.pack("<BBH", 0, 1, op))
        else:
            ret = {0x1001: bytes([12, 0, 0, 12, 0x0A, 0, 1, 0]), 0x1009: ME, 0x1005: struct.pack("<HBHH", 1021, 64, 8, 8), 0x2002: bytes([27, 0, 4])}.get(op, b"")
            s.event(0x0E, struct.pack("<BHB", 1, op, 0) + ret)
        if op == 0x0C03: s.reset()
        elif op == 0x200B:
            if s.scan is not None: s.die("parametri a ricerca accesa")
            s.active = p[0]
        elif op == 0x200C: s.scan = s.active if p[0] else None
        elif op == 0x0401:
            eir = b"\x07\x09Cuffie"
            s.event(0x2F, bytes([1, 9, 9, 9, 9, 9, 9, 1, 0, 4, 4, 0x24, 0, 0, 0xC0]) + eir.ljust(240, b"\0"))
            s.event(0x2F, b"\x01" + s.tasti.addr + bytes([1, 0, 0x40, 0x25, 0, 0, 0, 0xC0]) + b"\x12\x09Tastiera classica".ljust(240, b"\0"))
            s.event(0x22, b"\x01" + bytes([8] * 6) + bytes([1, 0, 0x80, 6, 4, 0, 0, 0xC0])); s.event(1, b"\0")
        elif op == 0x200D:
            if s.scan is not None or s.trying: s.die("collegamento a radio occupata")
            s.trying = p[6:12]
        elif op == 0x200E and s.trying: s.trying = None; meta(bytes([1, 2]) + bytes(17))
        elif op == 0x2019:
            h = struct.unpack("<H", p[:2])[0]; q = next(q for q in s.peers if q.h == h)
            first = q.stk is not None; ok = q.encrypt(p[2:])
            s.event(8, struct.pack("<BHB", 0 if ok else 6, h, ok))
            if first and ok: q.keys()
        elif op == 0x0406:
            for q in s.peers:
                if q.h == struct.unpack("<H", p[:2])[0] and q.up: q.drop(); s.event(5, struct.pack("<BHB", 0, q.h, 0x16))

    def data(s, b):
        h, n = struct.unpack("<HH", b[:4]); first, h = h >> 12 != 1, h & 0xFFF
        if h == 0x50:
            s.event(0x13, struct.pack("<BHH", 1, h, 1))
            return s.cuffie.data(first, b[4:]) if s.cuffie.up else None
        if n != len(b) - 4 or n > (1021 if h == s.tasti.h else 27): s.die("pacchetto ACL")
        s.event(0x13, struct.pack("<BHH", 1, h, 1))
        for q in s.peers + [s.tasti]:
            if q.h == h and q.up:
                q.part = b[4:] if first else q.part + b[4:]
                if len(q.part) == 4 + struct.unpack("<H", q.part[:2])[0]: q.data(q.part)

    def tick(s):
        now = time.time()
        busy = s.scan is not None or s.trying or any(p.up for p in s.peers + [s.tasti, s.cuffie])
        if busy and s.quiet: s.say("zitta per", round(now - s.quiet, 1), "s")
        s.quiet = None if busy else s.quiet or now
        for p in s.peers + [s.tasti, s.cuffie]: p.tick()
        if now < s.next: return
        s.next = now + 0.1
        for p in s.peers:
            if p.up: continue
            if s.trying == p.addr:
                s.trying, p.up = None, True
                s.event(0x3E, bytes([1, 0, p.h, 0, 0, p.kind]) + p.addr + bytes([24, 0, 0, 0, 0xF4, 1, 0])); s.say(p.name, "collegato")
            elif s.scan is not None:
                adv = b"\x03\x03\x12\x18" + (b"\x03\x19\xC1\x03" if p.modern else b"\x03\x19\xC2\x03")
                nm = p.name.encode(); nm = bytes([len(nm) + 1, 9]) + nm
                s.event(0x3E, bytes([2, 1, 0, p.kind]) + p.addr + bytes([len(adv)]) + adv + b"\xC4")
                if s.scan: s.event(0x3E, bytes([2, 1, 4, p.kind]) + p.addr + bytes([len(nm)]) + nm + b"\xC4")
