"""I due programmi di installazione come quelli di Inno Setup, che su Linux non si compila: `python3 inno.py`, da questa cartella.
Fatti sulla forma di quelli veri (WinMerge con la 5.5.7, KeePass con la 6.5.2), ridotta a quello che si legge."""
import lzma, struct
from zlib import crc32

ciao, testo = open("../../apps/bin/win-ciao-x86_64.exe", "rb").read(), open("prova.wxs", "rb").read()
P = lambda n: struct.pack("<I", n)
parola = lambda t: P(2 * len(t)) + t.encode("utf-16le")
FILE = [("{app}\\finestra.exe", ciao), ("{app}\\System.txt", testo), ("{app}\\bin\\ciao.exe", ciao), ("{app}\\dati\\Appunti.txt", testo),
        ("{sys}\\mia.dll", testo), ("{tmp}\\via.txt", testo)]


def chiamate(b):
    """Le chiamate del codice con l'indirizzo intero, che si comprimono meglio."""
    b = bytearray(b)
    for k in range(0, len(b), 1 << 16):
        i, fine = k, min(k + (1 << 16), len(b))
        while i + 4 < fine:
            i += 1
            if b[i - 1] | 1 != 0xE9: continue
            if b[i + 3] in (0, 255):
                r = b[i] | b[i + 1] << 8 | b[i + 2] << 16
                if r >> 23: b[i + 3] ^= 255
                b[i:i + 3] = (r + i + 4 & 0xFFFFFF).to_bytes(3, "little")
            i += 4
    return bytes(b)


def stringi(d, due):
    f = [{"id": lzma.FILTER_LZMA2 if due else lzma.FILTER_LZMA1, "dict_size": 1 << 20}]
    return (b"\x10" if due else b"\x5D" + P(1 << 20)) + lzma.compress(d, lzma.FORMAT_RAW, filters=f)


def blocco(d):
    d = stringi(d, False)
    d = b"".join(P(crc32(d[i:i + 4096])) + d[i:i + 4096] for i in range(0, len(d), 4096))
    return P(crc32(P(len(d)) + b"\1")) + P(len(d)) + b"\1" + d


def fai(nome, nuovo):
    parole, resto, dove = (15, 81, 57) if nuovo else (10, 43, 20)
    capo = b"".join(map(parola, ["Prova Uno", "Prova Uno 1.2.3", "{prova"] + [""] * 6 + ["1.2.3", "{autopf}\\Prova Uno"])) + bytes(90)
    luoghi = dati = b""
    for i, (p, d) in enumerate(FILE):
        capo += parola("") + parola(p) + parola("") * (parole - 2) + bytes(dove) + P(i) + bytes(resto - dove - 4)
        luoghi += bytes(8) + (bytes(8) if nuovo else P(0)) + struct.pack("<QQQ", len(dati), len(d), 0) + bytes(48 if nuovo else 36)
        luoghi += bytes([4 if d is ciao else 0]) if nuovo else bytes([16 if d is ciao else 0, 0])
        dati += chiamate(d) if d is ciao else d
    # I collegamenti: quello che toglie il programma ha qualcosa da dirgli.
    for n, f, a in [("La finestra", "finestra.exe", ""), ("Togli", "unins000.exe", "/x")]:
        capo += parola("{group}\\" + n) + parola("{app}\\" + f) + parola(a) + parola("") * 7 + bytes(30)
    dati = stringi(dati, nuovo)
    l = len(luoghi) // len(FILE)
    q = 32 if nuovo else 28
    luoghi = b"".join(r[:q] + struct.pack("<Q", len(dati)) + r[q + 8:] for r in (luoghi[i * l:i * l + l] for i in range(len(FILE))))
    tabelle = b"Inno Setup Setup Data (%s) (u)".ljust(64, b"\0") % (b"6.5.2" if nuovo else b"5.5.7") + bytes(53 if nuovo else 0) + blocco(capo) + blocco(luoghi)
    da = 0x100
    posti = struct.pack("<IQQIIQQ", 2, 0, 0, 0, 0, da, da + len(tabelle)) if nuovo else struct.pack("<7I", 1, 0, 0, 0, 0, da, da + len(tabelle))
    open(nome, "wb").write((b"MZ".ljust(64, b"\0") + b"rDlPtS\xCD\xE6\xD7\x7B\x0B\x2A" + posti).ljust(da, b"\0") + tabelle + b"zlb\x1A" + dati)


fai("prova-inno5.exe", False)
fai("prova-inno6.exe", True)
