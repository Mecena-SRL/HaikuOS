"""Prova HaikuNet contro il kernel in QEMU (porta 7777 dell'host). Il NAS ha abbinato la chiave [1]*32.
1) abbinato: ping, replica a pezzi con impronta, flusso troppo grande rifiutato.
2) non abbinato ([3]*32): riceve «in attesa» e il codice uguale a quello scritto sul log del NAS.
Stampa OK in fondo se tutto torna; il codice dell'abbinamento va in stdout come «CODE nnnnnn»."""
import hashlib, socket, struct, sys
from noise.connection import NoiseConnection, Keypair

def send(s, b): s.sendall(struct.pack(">H", len(b)) + b)
def recv(s):
    h = b""
    while len(h) < 2:
        c = s.recv(2 - len(h))
        if not c: raise EOFError
        h += c
    n = struct.unpack(">H", h)[0]
    d = b""
    while len(d) < n:
        c = s.recv(n - len(d))
        if not c: raise EOFError
        d += c
    return d

def connect(secret, name):
    s = socket.create_connection(("127.0.0.1", 7777), timeout=60)
    n = NoiseConnection.from_name(b"Noise_XX_25519_ChaChaPoly_SHA256")
    n.set_as_initiator()
    n.set_keypair_from_private_bytes(Keypair.STATIC, bytes([secret]) * 32)
    n.set_prologue(b"HaikuNet/1")
    n.start_handshake()
    send(s, n.write_message(name))
    n.read_message(recv(s))
    send(s, n.write_message(b""))
    assert n.handshake_finished
    code = int.from_bytes(n.noise_protocol.handshake_hash[:4], "big") % 1000000
    return s, n, code

def say(s, n, m): send(s, n.encrypt(m))
def hear(s, n): return n.decrypt(recv(s))

ok = True
def chk(what, cond):
    global ok
    print(("OK    " if cond else "FALLITO ") + what)
    ok &= bool(cond)

# 1) abbinato
s, n, _ = connect(1, b"Prova")
say(s, n, b"\x01" + struct.pack(">Q", 42))
chk("ping -> pong", hear(s, n) == b"\x02" + struct.pack(">Q", 42))
data = bytes(range(256)) * 600  # 150 KB
say(s, n, b"\x03" + struct.pack(">Q", len(data)) + b"vol")
for i in range(0, len(data), 32768): say(s, n, b"\x04" + data[i:i + 32768])
say(s, n, b"\x05" + hashlib.sha256(data).digest())
chk("replica accettata", hear(s, n) == b"\x06\x01")
say(s, n, b"\x03" + struct.pack(">Q", 1 << 30) + b"enorme")
chk("flusso enorme rifiutato", hear(s, n)[:2] == b"\x06\x00")
s.close()
# 2) non abbinato
s, n, code = connect(3, b"Intruso")
r = hear(s, n)
chk("non abbinato: in attesa", r[:2] == b"\x06\x00" and b"attesa" in r)
print(f"CODE {code:06}")
s.close()
print("OK" if ok else "FALLITO")
sys.exit(0 if ok else 1)
