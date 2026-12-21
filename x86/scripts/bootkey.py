#!/usr/bin/env python3
"""Chiave OpenPGP di avvio ricavata dalla frase segreta (la stessa del secret HAIKU_UPDATE_SEED).

Così ogni build firma con la stessa chiave senza conservarla da nessuna parte: la chiave
pubblica va nel nucleo di GRUB (`-k`), ogni file dello slot porta il suo `.sig`.
  bootkey.py pub  FRASE > boot.pub        chiave pubblica (un pacchetto OpenPGP)
  bootkey.py sign FRASE FILE...           scrive FILE.sig accanto a ogni file
RSA 3072, firme v4 SHA-256. La frase si legge dall'ambiente se vale `-` (HAIKU_BOOT_SEED).
"""
import hashlib, os, struct, sys

E = 65537
BITS = 3072
TIME = 0x5F000000  # fisso: le build sono riproducibili


def stream(seed: bytes, tag: bytes, nbytes: int) -> bytes:
    out, i = b"", 0
    while len(out) < nbytes:
        out += hashlib.sha256(seed + tag + struct.pack(">I", i)).digest()
        i += 1
    return out[:nbytes]


def probable_prime(n: int) -> bool:
    if n < 4 or n % 2 == 0:
        return n in (2, 3)
    for sp in (3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37):
        if n % sp == 0:
            return n == sp
    d, r = n - 1, 0
    while d % 2 == 0:
        d //= 2
        r += 1
    for a in (2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37):
        x = pow(a, d, n)
        if x in (1, n - 1):
            continue
        for _ in range(r - 1):
            x = x * x % n
            if x == n - 1:
                break
        else:
            return False
    return True


def prime(seed: bytes, tag: bytes) -> int:
    half = BITS // 2
    n = int.from_bytes(stream(seed, tag, half // 8), "big")
    n |= (3 << (half - 2)) | 1  # due bit alti: n = p*q ha esattamente BITS bit
    while not (probable_prime(n) and (n - 1) % E != 0):
        n += 2
    return n


def key(phrase: str):
    seed = hashlib.sha256(b"haikuos-boot-gpg-v1" + phrase.encode()).digest()
    p, q = prime(seed, b"p"), prime(seed, b"q")
    n, phi = p * q, (p - 1) * (q - 1)
    return n, pow(E, -1, phi)


def mpi(x: int) -> bytes:
    return struct.pack(">H", x.bit_length()) + x.to_bytes((x.bit_length() + 7) // 8, "big")


def packet(tag: int, body: bytes) -> bytes:
    return bytes([0xC0 | tag]) + (bytes([len(body)]) if len(body) < 192 else b"\xFF" + struct.pack(">I", len(body))) + body


def pub_body(n: int) -> bytes:
    return b"\x04" + struct.pack(">I", TIME) + b"\x01" + mpi(n) + mpi(E)


def key_id(n: int) -> bytes:
    b = pub_body(n)
    return hashlib.sha1(b"\x99" + struct.pack(">H", len(b)) + b).digest()[-8:]


def sign(n: int, d: int, data: bytes) -> bytes:
    hashed = b"\x05\x02" + struct.pack(">I", TIME)  # sottopacchetto: data di creazione
    head = b"\x04\x00\x01\x08" + struct.pack(">H", len(hashed)) + hashed
    h = hashlib.sha256(data + head + b"\x04\xFF" + struct.pack(">I", len(head))).digest()
    k = (n.bit_length() + 7) // 8
    der = bytes.fromhex("3031300d060960864801650304020105000420")
    m = int.from_bytes(b"\x00\x01" + b"\xFF" * (k - len(der) - len(h) - 3) + b"\x00" + der + h, "big")
    s = pow(m, d, n)
    unhashed = b"\x09\x10" + key_id(n)
    return packet(2, head + struct.pack(">H", len(unhashed)) + unhashed + h[:2] + mpi(s))


if __name__ == "__main__":
    cmd, phrase = sys.argv[1], sys.argv[2]
    if phrase == "-":
        phrase = os.environ["HAIKU_BOOT_SEED"]
    n, d = key(phrase)
    if cmd == "pub":
        sys.stdout.buffer.write(packet(6, pub_body(n)))
    elif cmd == "sign":
        for f in sys.argv[3:]:
            open(f + ".sig", "wb").write(sign(n, d, open(f, "rb").read()))
    else:
        sys.exit(__doc__)
