import paramiko, io, sys
t = paramiko.Transport(("127.0.0.1", 2222))
t.connect(username="anna", password="uno")
s = paramiko.SFTPClient.from_transport(t)
print("root:", s.listdir("/"))
s.putfo(io.BytesIO(b"ciao via sftp" * 5000), "/Foto/grande.txt")
print("listdir:", s.listdir("/Foto"))
buf = io.BytesIO(); s.getfo("/Foto/grande.txt", buf)
assert buf.getvalue() == b"ciao via sftp" * 5000, "contenuto diverso"
print("stat size:", s.stat("/Foto/grande.txt").st_size)
s.mkdir("/Foto/sotto")
s.rename("/Foto/grande.txt", "/Foto/sotto/g.txt")
print("dopo rename:", s.listdir("/Foto"), s.listdir("/Foto/sotto"))
s.remove("/Foto/sotto/g.txt"); s.rmdir("/Foto/sotto")
print("pulito:", s.listdir("/Foto"))
try:
    s.stat("/Segreta")
except IOError as e:
    print("non esiste:", e)
t.close()
# password sbagliata
try:
    t2 = paramiko.Transport(("127.0.0.1", 2222)); t2.connect(username="anna", password="no")
except paramiko.AuthenticationException as e:
    print("password sbagliata rifiutata")
print("OK")
