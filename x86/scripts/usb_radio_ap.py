"""L'aria intorno alla chiavetta finta di `usb-radio-finta.py`: tre access point, scritti dalle norme (IEEE
802.11-2020) e non dal crate `wifi`, così uno controlla l'altro. Vuole il pacchetto Python `cryptography`.

Ogni rete sente e parla solo sul suo canale. Alle reti protette le chiavi si rinnovano mentre passano i dati."""
import hashlib, hmac, os, struct, time
from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers import algorithms
from cryptography.hazmat.primitives.ciphers.aead import AESCCM
from cryptography.hazmat.primitives.cmac import CMAC
from cryptography.hazmat.primitives.keywrap import aes_key_wrap

ALL = b"\xff" * 6
LLC = b"\xaa\xaa\x03\0\0\0"
P = 2**256 - 2**224 + 2**192 + 2**96 - 1
B = 0x5AC635D8AA3A93E7B3EBBD55769886BC651D06B0CC53B0F63BCE3C3E27D2604B
R = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551

def h256(k, m): return hmac.new(k, m, hashlib.sha256).digest()

def kdf(key, label, ctx, n):
    out = b"".join(h256(key, struct.pack("<H", i + 1) + label + ctx + struct.pack("<H", n * 8)) for i in range((n + 31) // 32))
    return out[:n]

def add(p, q):
    if p is None or q is None: return p or q
    if p[0] == q[0]:
        if (p[1] + q[1]) % P == 0: return None
        l = (3 * p[0] ** 2 - 3) * pow(2 * p[1], -1, P)
    else: l = (q[1] - p[1]) * pow(q[0] - p[0], -1, P)
    x = (l * l - p[0] - q[0]) % P
    return x, (l * (p[0] - x) - p[1]) % P

def mul(k, p):
    r = None
    while k:
        if k & 1: r = add(r, p)
        p = add(p, p); k >>= 1
    return r

class Sae:
    """SAE su P-256, hunting and pecking (12.4)."""
    def __init__(s, pw, a, b):
        for c in range(1, 41):
            seed = h256(max(a, b) + min(a, b), pw + bytes([c]))
            x = int.from_bytes(kdf(seed, b"SAE Hunting and Pecking", P.to_bytes(32, "big"), 32), "big")
            yy = (x**3 - 3 * x + B) % P
            y = pow(yy, (P + 1) // 4, P)
            if x < P and y * y % P == yy: break
        s.pwe = (x, y if y & 1 == seed[31] & 1 else P - y)
        s.rand, mask = (int.from_bytes(os.urandom(32), "big") % (R - 2) + 2 for _ in "ab")
        s.scalar = (s.rand + mask) % R
        e = mul(mask, s.pwe)
        s.own = s.scalar.to_bytes(32, "big") + e[0].to_bytes(32, "big") + (P - e[1]).to_bytes(32, "big")

    def peer(s, m):
        s.other = m[2:98]
        n = [int.from_bytes(s.other[i:i + 32], "big") for i in (0, 32, 64)]
        k = mul(s.rand, add(mul(n[0], s.pwe), (n[1], n[2])))[0].to_bytes(32, "big")
        t = kdf(h256(bytes(32), k), b"SAE KCK and PMK", ((s.scalar + n[0]) % R).to_bytes(32, "big"), 64)
        s.kck, s.pmk = t[:32], t[32:]

    def confirm(s, n, ours=True):
        n = struct.pack("<H", n)
        return n + h256(s.kck, n + (s.own + s.other if ours else s.other + s.own))

class Net:
    def __init__(s, air, name, ch, sec, pw, mac):
        s.air, s.name, s.ch, s.sec, s.pw, s.mac = air, name, ch, sec, pw, mac
        s.seq = 0
        akm = {2: 2, 3: 8}.get(sec)
        s.rsn = b"" if not sec else bytes([48, 20, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, akm]) + (b"\xc0\0" if sec == 3 else b"\0\0")
        s.gtk, s.gid, s.gpn = os.urandom(16), 1, 0
        s.reset()

    def reset(s):
        s.on = s.up = s.away = False
        s.sae = s.pmk = s.ptk = s.new = s.wait = None
        s.replay, s.pn, s.seen, s.count, s.queue, s.asked, s.kick_at = 0, 0, {}, 0, [], False, None

    # Trame dell'AP.
    def frame(s, fc, to, body, src=None, seal=False, qos=False):
        s.seq = s.seq + 1 & 0xFFF
        h = bytes([fc[0] | (0x80 if qos else 0), fc[1] | (0x40 if seal else 0), 0, 0]) + to + s.mac + (src or s.mac) + struct.pack("<H", s.seq << 4)
        if qos: h += b"\5\0"
        if not seal: return s.air.hear(h + body)
        if to[0] & 1: s.gpn += 1; key, id, pn = s.gtk, s.gid, s.gpn
        else: s.pn += 1; key, id, pn = s.ptk[32:], 0, s.pn
        p = pn.to_bytes(6, "little")
        # Il chip non ha chiavi: a volte dà la colpa alla decifratura.
        s.air.hear(h + bytes([p[0], p[1], 0, 0x20 | id << 6]) + p[2:] + s.crypt(key, h, pn, body), 0x28 if pn % 3 == 0 else 0)

    def crypt(s, key, h, pn, body, open=False):
        manage, qos = h[0] & 0xC == 0, h[0] & 0x8C == 0x88
        tid = h[24] & 15 if qos else 0
        aad = bytes([h[0] if manage else h[0] & 0x8F, h[1] & 0xC7]) + h[4:22] + bytes([h[22] & 15, 0]) + (bytes([tid, 0]) if qos else b"")
        nonce = bytes([tid | (16 if manage else 0)]) + h[10:16] + pn.to_bytes(6, "big")
        c = AESCCM(key, tag_length=8)
        return c.decrypt(nonce, body, aad) if open else c.encrypt(nonce, body, aad)

    def beacon(s, kind, to):
        s.frame([kind, 0], to, bytes(8) + struct.pack("<HH", 100, 0x11 if s.sec else 1) + bytes([0, len(s.name)]) + s.name + bytes([1, 4, 2, 4, 11, 22, 3, 1, s.ch]) + s.rsn)

    def mic(s, m, ptk):
        if s.sec == 2: return hmac.new(ptk[:16], m, hashlib.sha1).digest()[:16]
        c = CMAC(algorithms.AES(ptk[:16])); c.update(m); return c.finalize()

    def key(s, info, nonce=bytes(32), data=b"", ptk=None, rsc=0):
        """EAPOL-Key (12.7.2)."""
        s.replay += 1
        if data:
            if len(data) % 8: data += b"\xdd" + bytes(-len(data) % 8 - 1)
            data = aes_key_wrap(ptk[16:32], data)
        b = bytes([2]) + struct.pack(">HHQ", info | (2 if s.sec == 2 else 0), 16, s.replay) + nonce + bytes(16) + rsc.to_bytes(8, "little") + bytes(8)
        m = lambda mic: bytes([2, 3]) + struct.pack(">H", len(b) + 18 + len(data)) + b + mic + struct.pack(">H", len(data)) + data
        f = m(s.mic(m(bytes(16)), ptk) if ptk else bytes(16))
        s.frame([8, 2], s.air.sta, LLC + b"\x88\x8e" + f, seal=s.up)

    def groups(s):
        k = b"\xdd\x16\0\x0f\xac\1" + bytes([s.gid, 0]) + s.gtk
        return k + (b"\xdd\x1c\0\x0f\xac\x09\4\0" + bytes(6) + b"\x55" * 16 if s.sec == 3 else b"")

    def msg1(s):
        s.anonce = os.urandom(32)
        s.key(0x88, s.anonce)
        s.wait = (time.time() + 0.5, (s.wait[1] if s.wait else 0) + 1)

    def eapol(s, m, sealed):
        info, = struct.unpack(">H", m[5:7])
        if struct.unpack(">Q", m[9:17])[0] != s.replay: return
        if info & 8 and info & 0x200 == 0:  # messaggio 2
            sn, a, b = m[17:49], *sorted([s.mac, s.air.sta])
            d = a + b + min(sn, s.anonce) + max(sn, s.anonce)
            l = b"Pairwise key expansion"
            s.new = kdf(s.pmk, l, d, 48) if s.sec == 3 else b"".join(hmac.new(s.pmk, l + b"\0" + d + bytes([i]), hashlib.sha1).digest() for i in range(3))[:48]
        ptk = s.new or s.ptk
        if s.mic(m[:81] + bytes(16) + m[97:], ptk) != m[81:97]:
            s.new = None
            return s.air.say(s.name.decode(), "firma sbagliata dalla chiavetta")
        if info & 8 and info & 0x200 == 0:
            if m[99:99 + len(s.rsn)] != s.rsn: s.air.die("RSN del messaggio 2")
            s.wait = None
            s.key(0x13C8, s.anonce, s.rsn + s.groups(), ptk, s.gpn)
        elif info & 8:
            s.ptk, s.new, s.pn, s.seen = ptk, None, 0, {}
            s.air.say(s.name.decode(), "chiavi rinnovate" if s.up else "chiavi date")
            s.up = True
            s.flush()
        else:
            s.air.say(s.name.decode(), "chiave di gruppo rinnovata"); s.flush()

    def flush(s):
        q, s.queue = s.queue, []
        for f in q: s.down(f)

    def down(s, eth):
        """Dalla rete di QEMU alla chiavetta."""
        if not s.up or not (eth[:6] == s.air.sta or eth[0] & 1): return
        if s.away or s.new is not None or s.wait: return s.queue.append(eth)
        s.count += 1
        # Una sì e una no con priorità: il chip aggiunge il suo riempimento.
        s.frame([8, 2], eth[:6], LLC + eth[12:], src=eth[6:12], seal=bool(s.sec), qos=s.count % 2 == 0 and not eth[0] & 1)
        if s.sec and s.count == 150:
            s.gtk, s.gid, s.gpn = os.urandom(16), 3 - s.gid, 0
            s.key(0x1380, data=s.groups(), ptk=s.ptk)
        if s.sec and s.count == 500: s.wait = None; s.msg1()

    def sent(s, f):
        """Dalla chiavetta."""
        t, body, sealed = f[0] & 0xFC, f[24:], f[1] & 0x40 != 0
        air = s.air
        if sealed:
            if not s.ptk or body[3] != 0x20: air.die("trama cifrata senza chiavi")
            pn = int.from_bytes(body[:2] + body[4:8], "little")
            if pn <= s.seen.get(t & 0xC, 0): air.die("numero di pacchetto già usato")
            try: body = s.crypt(s.ptk[32:], f[:24], pn, body[8:], open=True)
            except InvalidTag: air.die("trama non decifrabile")
            s.seen[t & 0xC] = pn
        if t == 0xB0:
            if not air.lost:
                air.lost = True; return air.say("persa la prima autenticazione")
            alg, n = struct.unpack("<HH", body[:4])
            if alg != (3 if s.sec == 3 else 0): air.die("autenticazione")
            if n == 1 or alg == 0: s.reset()
            if alg == 0: return s.frame([0xB0, 0], air.sta, struct.pack("<HHH", 0, 2, 0))
            if n == 1:
                s.sae = Sae(s.pw, s.mac, air.sta); s.sae.peer(body[6:])
                return s.frame([0xB0, 0], air.sta, struct.pack("<HHHH", 3, 1, 0, 19) + s.sae.own)
            if body[6:] != s.sae.confirm(struct.unpack("<H", body[6:8])[0], False): return air.say("SAE: conferma sbagliata")
            s.pmk = s.sae.pmk
            return s.frame([0xB0, 0], air.sta, struct.pack("<HHH", 3, 2, 0) + s.sae.confirm(1))
        if t == 0x00:
            if s.rsn not in body or s.name not in body: air.die("associazione")
            air.say(s.name.decode(), "associazione chiesta")
            s.on, s.up = True, not s.sec
            s.frame([0x10, 0], air.sta, struct.pack("<HHH", 1, 0, 0xC001) + bytes([1, 4, 2, 4, 11, 22]))
            if s.sec == 2: s.pmk = hashlib.pbkdf2_hmac("sha1", s.pw, s.name, 4096, 32)
            if s.sec: s.msg1()
            return
        if t == 0xC0:
            if s.sec == 3 and not sealed and s.up: air.die("addio non firmato")
            if s.on: air.say(s.name.decode(), "salutata")
            return s.reset()
        if not s.on: return
        if t == 0xD0:
            if not sealed: air.die("SA Query in chiaro")
            if body[:2] == b"\x08\0" and not s.asked:
                s.asked = True; air.say("SA Query: siamo ancora noi")
            if body[:2] == b"\x08\0": s.frame([0xD0, 0], air.sta, b"\x08\1" + body[2:4], seal=True)
            return
        if t & 0xC != 8 or f[1] & 3 != 1: air.die(f"trama {t:02x}")
        s.away = f[1] & 0x10 != 0
        if t == 0x48:
            if not s.away: s.flush()
            return
        if body[:6] != LLC: air.die("LLC")
        if body[6:8] == b"\x88\x8e": return s.eapol(body[8:], sealed)
        if s.sec and not sealed: air.die("dati in chiaro")
        if s.up: air.net(f[16:22] + f[10:16] + body[6:])

    def tick(s, now):
        if s.wait and now > s.wait[0]:
            if s.wait[1] < 3: return s.msg1()
            air = s.air; s.reset(); s.frame([0xC0, 0], air.sta, b"\x0f\0"); air.say(s.name.decode(), "staccata: niente chiavi")
        if s.kick_at and now > s.kick_at:
            s.frame([0xC0, 0], s.air.sta, b"\3\0", seal=bool(s.sec == 3)); s.reset(); s.air.say(s.name.decode(), "ci ha staccati")

class Air:
    def __init__(s, sta, hear, net, say, die):
        s.sta, s.hear, s.net, s.say, s.die = sta, hear, net, say, die
        s.freq, s.next, s.lost = 0, 0, False
        s.nets = [Net(s, b"Casa", 6, 0, b"", b"\2\x11\x22\x33\x44\x55"), Net(s, b"Officina", 11, 2, b"segreta99", b"\2\0\0\0\0\x09"), Net(s, b"Studio", 1, 3, b"segreta99", b"\2\0\0\0\0\x0a")]

    def tune(s, mhz): s.freq = mhz
    def here(s): return [n for n in s.nets if 2407 + 5 * n.ch == s.freq]

    def sent(s, f):
        if f[10:16] != s.sta: s.die("mittente")
        if f[0] == 0x40:
            for n in s.here(): n.beacon(0x50, s.sta)
            return
        n = next((n for n in s.nets if n.mac == f[4:10]), None) or s.die("destinatario")
        if n not in s.here(): s.die("trama fuori canale")
        n.sent(f)

    def down(s, eth):
        for n in s.nets:
            if n in s.here() or n.away: n.down(eth)

    def tick(s):
        now = time.time()
        if now > s.next:
            s.next = now + 0.5
            for n in s.here(): n.beacon(0x80, ALL)
        for n in s.here(): n.tick(now)

    def kick(s):
        for n in s.nets:
            if n.up:
                n.frame([0xC0, 0], s.sta, b"\3\0"); s.say("addio falso"); n.kick_at = time.time() + 1.5
