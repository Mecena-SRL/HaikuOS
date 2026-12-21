import paramiko, io, sys
if len(sys.argv) > 1:  # utente senza permesso: deve essere rifiutato
    try:
        paramiko.Transport(("127.0.0.1", 2222)).connect(username=sys.argv[1], password="due")
        print("ACCETTATO")
    except paramiko.AuthenticationException:
        print("RIFIUTATO")
    sys.exit(0)
t = paramiko.Transport(("127.0.0.1", 2222))
t.connect(username="anna", password="uno")
s = paramiko.SFTPClient.from_transport(t)
print("root:", s.listdir("/"))
s.putfo(io.BytesIO(b"ciao via sftp" * 5000), "/Prova/grande.txt")
print("listdir:", s.listdir("/Prova"))
buf = io.BytesIO(); s.getfo("/Prova/grande.txt", buf)
assert buf.getvalue() == b"ciao via sftp" * 5000, "contenuto diverso"
print("stat size:", s.stat("/Prova/grande.txt").st_size)
s.mkdir("/Prova/sotto")
s.rename("/Prova/grande.txt", "/Prova/sotto/g.txt")
print("dopo rename:", s.listdir("/Prova"), s.listdir("/Prova/sotto"))
s.remove("/Prova/sotto/g.txt"); s.rmdir("/Prova/sotto")
print("pulito:", s.listdir("/Prova"))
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
