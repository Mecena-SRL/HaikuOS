"""Prova HaikuNet contro un'altra implementazione di Noise (python `noiseprotocol`).
Prima:  cargo run --example hnetd -- 7777   poi:  python3 tests/noise_interop.py"""
import socket, struct, sys
from noise.connection import NoiseConnection, Keypair

def send(s, b): s.sendall(struct.pack(">H", len(b)) + b)
def recv(s):
    n = struct.unpack(">H", s.recv(2))[0]
    d = b""
    while len(d) < n: d += s.recv(n - len(d))
    return d

s = socket.create_connection(("127.0.0.1", 7777))
n = NoiseConnection.from_name(b"Noise_XX_25519_ChaChaPoly_SHA256")
n.set_as_initiator()
n.set_keypair_from_private_bytes(Keypair.STATIC, bytes([1]) * 32)
n.set_prologue(b"HaikuNet/1")
n.start_handshake()
send(s, n.write_message(b"dal NAS A"))
print("risposta B:", n.read_message(recv(s)))
send(s, n.write_message(b"fine"))
assert n.handshake_finished
for t in [b"snapshot uno", bytes(range(256)) * 20]:
    send(s, n.encrypt(t))
    back = n.decrypt(recv(s))
    assert back == t.upper(), "risposta diversa"
print("CODE", int.from_bytes(n.noise_protocol.handshake_hash[:4], "big") % 1000000)
print("OK")
