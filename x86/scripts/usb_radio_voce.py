"""Il microfono delle cuffie finte di `usb_radio_cuffie.py` (HFP): una porta seriale (RFCOMM) con i comandi AT, e la voce
nei due sensi sui pacchetti isocroni del controller. Dal microfono esce una nota (`microfono.*`, la fa
`haudio/examples/cuffie.rs`); ciò che le cuffie sentono finisce in un file, e si dice quanto e con che buchi.
Dopo uno stacco sono cuffie di una volta: voce a 8 kHz, senza accordi sul codec."""
import os, struct, time

w = lambda *x: struct.pack(f"<{len(x)}H", *x)
H = 0x0101
PORT = 5
# Il cartellino: un servizio, col protocollo RFCOMM sulla sua porta.
CARD = bytes([0x35, 0x13, 0x35, 0x11, 9, 0, 4, 0x35, 12, 0x35, 3, 0x19, 1, 0, 0x35, 5, 0x19, 0, 3, 8, PORT])
# Alternative dell'interfaccia della voce: byte per pacchetto.
ALTS = [0, 9, 17, 25, 33, 49, 63]

def crc(b):
    c = 0xFF
    for x in b:
        c ^= x
        for _ in range(8): c = c >> 1 ^ (0xE0 if c & 1 else 0)
    return 0xFF - c

class Voce:
    def __init__(s, c, base):
        s.c, s.base, s.wide = c, base, True
        # Le fa solo `test-usb-radio.sh`: le altre prove non aprono la voce.
        note = [os.path.join(os.path.dirname(base), f"microfono.{k}") for k in ("sbc", "pcm")]
        s.note = [open(f, "rb").read() for f in note if os.path.exists(f)]
        s.drop()

    def drop(s):
        s.ours = None; s.open = s.wait = s.call = False; s.line = b""; s.codec = 0; s.sco = None; s.setup = 0; s.script = None; s.alt = 0

    # La porta seriale: lei risponde soltanto.
    def frame(s, dlci, kind, command, data=b"", credit=None):
        m = bytes([dlci << 2 | (0 if command else 2) | 1, kind]) + (bytes([len(data) << 1 | 1]) if len(data) < 128 else w(len(data) << 1))
        s.c.send(s.ours, m + (bytes([credit]) if credit is not None else b"") + data + bytes([crc(m[:2] if kind | 16 == 0xFF else m)]))

    def order(s, t, d): s.frame(0, 0xEF, True, bytes([t, len(d) << 1 | 1]) + d)

    def serial(s, ours, m):
        s.ours = ours
        dlci, kind = m[0] >> 2, m[1]; long = not m[2] & 1; n = 4 if long else 3
        if crc(m[:2] if kind | 16 == 0xFF else m[:n]) != m[-1]: s.c.le.die("controllo RFCOMM")
        d = m[n:-1]
        if kind == 0x3F:
            if dlci not in (0, PORT * 2): return s.frame(dlci, 0x1F, False)
            s.frame(dlci, 0x73, False)
            if dlci: s.open = True; s.order(0xE3, bytes([dlci << 2 | 3, 0x8D]))
        elif kind == 0x53: s.frame(dlci, 0x73, False); s.open = False
        elif dlci == 0 and d[0] == 0x83: s.order(0x81, bytes([d[2], 0xE0, d[4], 0, 200, 0, 0, 7]))
        elif dlci == 0 and d[0] == 0xE3: s.order(0xE1, d[2:])
        elif dlci == 0 and d[0] == 0xE1:
            s.script = ([f"AT+BRSF={128 | 256}", "AT+BAC=1,2"] if s.wide else ["AT+BRSF=0"]) + ["AT+CIND=?", "AT+CIND?", "AT+CMER=3,0,0,1", "AT+BIEV=2,90" if s.wide else "AT+IPHONEACCEV=1,1,7"]
            s.type()
        elif dlci and kind | 16 == 0xFF:
            if kind == 0xFF: d = d[1:]
            if d: s.frame(dlci, 0xFF, True, b"", 1); s.read(d)

    def type(s):
        if s.script and not s.wait: s.wait = True; s.frame(PORT * 2, 0xEF, True, s.script.pop(0).encode() + b"\r")

    def read(s, d):
        *lines, s.line = (s.line + d).split(b"\r\n")
        for l in lines:
            l = l.decode()
            if l in ("OK", "ERROR"):
                if l == "ERROR" or not s.wait: s.c.le.die("comando AT rifiutato")
                s.wait = False
            elif l.startswith("+BCS: "): s.codec = int(l[6:]); s.script.append(f"AT+BCS={s.codec}")
            elif l.startswith("+CIEV: 2,"): s.call = l[-1] == "1"
            elif l.startswith("+BRSF"): s.c.say("mani libere", l)
        s.type()

    # Il collegamento della voce.
    def command(s, op, p):
        if op == 0x406 and p[:2] == w(H): s.c.ev(0x0F, b"\0\1", w(op)); s.hang(0x16); return True
        if op != 0x428: return False
        wide = p[12] & 3 == 3
        if not s.call or s.c.plays or s.sco or p[2:10] != b"\x40\x1F\0\0" * 2 or wide != s.wide or s.codec != (2 if wide else 0): s.c.le.die(f"voce fuori posto {p.hex()}")
        s.c.ev(0x0F, b"\0\1", w(op)); s.setup = time.time() + 0.05
        return True

    def tick(s):
        if s.setup and time.time() > s.setup:
            s.setup = 0; s.sco = time.time(); s.c.ev(0x2C, b"\0", w(H), s.c.addr, b"\2\x0c\2", w(60, 60), b"\3")
            s.ms = s.at = s.took = 0; s.part = s.unit = b""; s.seq = None; s.bad = s.got = 0; s.gap, s.last = 0, None; s.frames = []
            s.file = f"{s.base}-voce-{s.c.le.life}.{'sbc' if s.wide else 'pcm'}"; open(s.file, "wb").close()

    def hang(s, why):
        if not s.sco: return
        s.sco = None; s.c.ev(5, b"\0", w(H), bytes([why]))
        s.c.say(f"voce finita: {s.got} byte, {s.bad} pezzi fuori posto, buco più lungo {s.gap * 1000:.0f} ms, alternativa {s.alt}")

    def due(s, alt):
        """I pacchetti USB dal microfono, uno al millesimo, per il tempo passato."""
        mps = ALTS[alt]; s.alt = alt or s.alt
        if not s.sco: return
        size, last = ((60, 7.5) if alt == 6 else (24, 3)) if s.wide else (48, 3), int((time.time() - s.sco) * 1000)
        # Ciò che passa nell'aria mentre nessuno prende è perso: non arriva dopo, tutto insieme.
        if not mps: s.ms = s.at = last
        for ms in range(s.ms, last):
            if ms >= s.at:
                s.at += size[1]; b = b""
                while len(b) < size[0]:
                    if s.wide:
                        k = s.took // 60; note = s.note[0]; f = note[k * 57 % len(note):][:57]
                        x = (bytes([1, (8, 0x38, 0xC8, 0xF8)[k % 4]]) + f + b"\0")[s.took % 60:]
                    else: x = s.note[1][s.took % len(s.note[1]):]
                    x = x[:size[0] - len(b)]; b += x; s.took += len(x)
                b = w(H) + bytes([len(b)]) + b
                s.frames += [b[i:i + mps] for i in range(0, len(b), mps)]
            yield s.frames.pop(0) if s.frames else b""
        s.ms = max(s.ms, last)

    def heard(s, b):
        """Un pacchetto USB per le orecchie."""
        if not s.sco or not b: return
        s.part += b
        if len(s.part) < 3 + s.part[2]: return
        if s.part[:2] != w(H) or len(s.part) != 3 + s.part[2]: s.bad += 1; s.part = b""; return
        d, s.part = s.part[3:], b""; now = time.time()
        if s.last: s.gap = max(s.gap, now - s.last)
        s.last = now; s.got += len(d); s.unit += d
        if not s.wide: open(s.file, "ab").write(d); s.unit = b""; return
        while len(s.unit) >= 60:
            x, s.unit = s.unit[:60], s.unit[60:]
            k = (8, 0x38, 0xC8, 0xF8).index(x[1]) if x[0] == 1 and x[1] in (8, 0x38, 0xC8, 0xF8) else None
            if k is None or x[2] != 0xAD or s.seq not in (None, (k - 1) % 4): s.bad += 1
            s.seq = k; open(s.file, "ab").write(x[2:59])
