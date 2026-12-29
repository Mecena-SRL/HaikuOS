"""Da un AAF vuoto alle sue due cartelle di definizioni, in fila: ogni cartella è 1, nome, classe, ciò che ha dentro, 0; ogni
flusso è 2, nome, lungo, byte. `src/aaf_scrive.rs` le rimette tali e quali in ogni file. Serve pyaaf2 (MIT)."""
import struct, sys, zlib
from aaf2 import cfb

c = cfb.CompoundFileBinary(open(sys.argv[1], "rb"))

def dentro(dove):
    o = b""
    for nome, v in sorted(c.listdir_dict(dove).items()):
        qui, n = dove.rstrip("/") + "/" + nome, bytes([len(nome)]) + nome.encode()
        if v.type == "storage":
            o += b"\1" + n + v.class_id.bytes_le + dentro(qui) + b"\0"
        else:
            b = c.open(qui).read()
            o += b"\2" + n + struct.pack("<H", len(b)) + b
    return o

def una(dove, inizia):
    nome = next(n for n in c.listdir_dict(dove) if n.startswith(inizia))
    qui = dove.rstrip("/") + "/" + nome
    return qui, b"\1" + bytes([len(nome)]) + nome.encode() + c.listdir_dict(dove)[nome].class_id.bytes_le + dentro(qui) + b"\0"

testa = una("/", "Header")[0]
tutto = una("/", "MetaDictionary")[1] + una(testa, "Dictionary")[1]
z = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
b = z.compress(tutto) + z.flush()
open(sys.argv[2], "wb").write(b)
print(len(tutto), "->", len(b), c.open("/referenced properties").read().hex())
