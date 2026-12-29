#!/usr/bin/env python3
"""Server di posta di prova (IMAP + SMTP), solo in locale: serve alle prove di Posta. Non manda niente fuori:
quello che arriva con SMTP finisce nell'Arrivo di questo server. Utente prova@haiku.test, password «prova pw».

  posta-prova.py [IMAP SMTP [--tls cert.pem chiave.pem] [--tanti N]]   (porte 0 = libere, stampate all'avvio)
"""
import base64, email, json, re, select, socketserver, ssl, sys, threading, urllib.parse
from email.message import EmailMessage

UTENTE, PASSWORD = "prova@haiku.test", "prova pw"
BLOCCO = threading.Lock()
CARTELLE = {"INBOX": "", "Sent": "\\Sent", "Drafts": "\\Drafts", "Trash": "\\Trash", "Archive": "\\Archive", "Junk": "\\Junk", "Progetti/Perch&AOk-": ""}
posta = {c: [] for c in CARTELLE}  # [uid, segni, byte]
uid = [0]


def metti(cartella, dati, segni=()):
    with BLOCCO:
        uid[0] += 1
        posta[cartella].append([uid[0], set(segni), dati])


def nuovo(da, oggetto, testo, giorno, html=None, allegato=None, segni=(), a=UTENTE):
    m = EmailMessage()
    m["From"], m["To"], m["Subject"] = da, a, oggetto
    m["Date"] = f"{giorno} Dec 2026 {8 + giorno % 9:02d}:15:00 +0100"
    m["Message-ID"] = f"<{giorno}.{len(oggetto)}@haiku.test>"
    if html:
        m.set_content(html, subtype="html")
    else:
        m.set_content(testo)
    if allegato:
        m.add_attachment(allegato[1], maintype="application", subtype="octet-stream", filename=allegato[0])
    metti("INBOX", m.as_bytes(policy=email.policy.SMTP), segni)


def semina(tanti):
    for i in range(tanti):
        nuovo("Archivio <a@haiku.test>", f"Messaggio numero {i + 1}", "Testo di riempimento.\n", 1, segni=["\\Seen"])
    nuovo("Biblioteca civica <prestiti@esempio.it>", "Il libro è arrivato", "Il libro che ha prenotato è al banco prestiti.\n", 9, segni=["\\Seen"])
    nuovo("Luca Verdi <luca@esempio.it>", "Foto della gita", "Ecco le foto di domenica, la terza è la mia preferita!\n", 10, allegato=("gita.txt", b"tre foto\n" * 50), segni=["\\Seen", "\\Flagged"])
    nuovo("Negozio <news@negozio.example>", "Offerte di Natale", "Offerte.\n", 11, html='<html><head><style>p{color:red}</style></head><body><script>alert(1)</script><p>Sconti del <b>30%</b> &egrave; vero.</p><img src="http://spia.example/x.gif"><a href="http://negozio.example/o">Guarda</a></body></html>')
    nuovo("Giulia Rossi <giulia@esempio.it>", "Riunione di lunedì", "Ciao,\nlunedì alle 10 ci vediamo per il punto sul progetto.\n\nGiulia\n", 13, segni=["\\Seen"])
    nuovo("Marco Bianchi <marco@esempio.it>", "Re: Riunione di lunedì", "Per me va bene.\n\n> lunedì alle 10 ci vediamo\n\nMarco\n", 14)


def pezzi(riga):
    return [a or b for a, b in re.findall(r'"((?:\\.|[^"\\])*)"|([^\s()]+)', riga)]


def insieme(testo, tutti):
    scelti = set()
    for p in testo.split(","):
        a, _, b = p.partition(":")
        fine = max(tutti, default=0)
        a, b = (fine if x == "*" else int(x) for x in (a, b or a))
        scelti.update(range(min(a, b), max(a, b) + 1))
    return scelti


class Capo(socketserver.StreamRequestHandler):
    tls = None

    def setup(self):
        if self.tls and self.server.subito:
            self.request = self.tls.wrap_socket(self.request, server_side=True)
        super().setup()

    def dì(self, *righe):
        self.wfile.write(b"".join(r if isinstance(r, bytes) else (r + "\r\n").encode() for r in righe))
        self.wfile.flush()

    def riga(self):
        r = self.rfile.readline()
        if not r:
            raise ConnectionError
        return r.decode("utf-8", "replace").rstrip("\r\n")


class Imap(Capo):
    def handle(self):
        scelta, dentro = None, False
        self.dì("* OK server di prova")
        while True:
            riga = self.riga()
            tag, _, resto = riga.partition(" ")
            cmd, _, arg = resto.partition(" ")
            cmd = cmd.upper()
            if cmd == "UID":
                cmd, _, arg = arg.partition(" ")
                cmd = "UID " + cmd.upper()
            ok = f"{tag} OK fatto"
            if cmd == "CAPABILITY":
                self.dì("* CAPABILITY IMAP4rev1 MOVE IDLE SPECIAL-USE AUTH=XOAUTH2", ok)
            elif cmd in ("LOGIN", "AUTHENTICATE"):
                p = pezzi(arg)
                if cmd == "LOGIN":
                    dentro = p in ([UTENTE, PASSWORD], ["altra@haiku.test", PASSWORD])
                else:
                    dentro = f"Bearer {PASSWORD}" in base64.b64decode(p[1]).decode()
                self.dì(ok if dentro else f"{tag} NO [AUTHENTICATIONFAILED] password sbagliata")
            elif cmd == "LOGOUT":
                return self.dì("* BYE", ok)
            elif not dentro:
                self.dì(f"{tag} NO prima l'accesso")
            elif cmd == "IDLE":
                # In ascolto: dice quando la cartella cresce, finché arriva DONE.
                n = len(posta[scelta])
                self.dì("+ in ascolto")
                while not select.select([self.request], [], [], 0.05)[0]:
                    if len(posta[scelta]) != n:
                        n = len(posta[scelta])
                        self.dì(f"* {n} EXISTS")
                if self.riga() != "DONE":
                    raise ConnectionError
                self.dì(ok)
            elif cmd == "LIST":
                self.dì(*[f'* LIST ({s}) "/" "{c}"' for c, s in CARTELLE.items()], ok)
            elif cmd == "SELECT":
                c = pezzi(arg)[0]
                if c not in posta:
                    self.dì(f"{tag} NO non c'è")
                    continue
                scelta = c
                self.dì(f"* {len(posta[c])} EXISTS", "* OK [UIDVALIDITY 7] x", f"{tag} OK [READ-WRITE] scelta")
            elif cmd == "APPEND":
                c, n = pezzi(arg)[0], int(arg[arg.rindex("{") + 1 : -1])
                self.dì("+ avanti")
                dati = self.rfile.read(n)
                self.riga()
                metti(c, dati, re.findall(r"\\\w+", arg))
                self.dì(ok)
            elif cmd in ("FETCH", "UID FETCH", "UID STORE", "UID MOVE", "UID COPY"):
                lista, _, voce = arg.partition(" ")
                tutti = posta[scelta]
                numeri = insieme(lista, [m[0] for m in tutti] if cmd != "FETCH" else range(1, len(tutti) + 1))
                presi = [(i, m) for i, m in enumerate(tutti, 1) if (i if cmd == "FETCH" else m[0]) in numeri]
                if cmd in ("FETCH", "UID FETCH"):
                    for i, (u, segni, dati) in presi:
                        intero = "BODY.PEEK[]" in voce
                        parte = re.search(r"<0\.(\d+)>", voce)
                        d = dati if intero else dati.split(b"\r\n\r\n")[0] + b"\r\n\r\n"
                        nome = "BODY[]" if intero else "BODY[HEADER.FIELDS (DATE FROM TO CC SUBJECT MESSAGE-ID)]"
                        if parte:
                            d, nome = d[: int(parte[1])], "BODY[]<0>"
                        self.dì(f"* {i} FETCH (UID {u} FLAGS ({' '.join(segni)}) {nome} {{{len(d)}}}", d, ")")
                elif cmd == "UID STORE":
                    for _, m in presi:
                        nuovi = set(re.findall(r"\\\w+", voce))
                        m[1] = m[1] | nuovi if voce.startswith("+") else m[1] - nuovi
                else:
                    dove = pezzi(voce)[0]
                    for _, m in presi:
                        metti(dove, m[2], m[1])
                        if cmd == "UID MOVE":
                            tutti.remove(m)
                self.dì(ok)
            elif cmd == "EXPUNGE":
                posta[scelta] = [m for m in posta[scelta] if "\\Deleted" not in m[1]]
                self.dì(ok)
            elif cmd == "UID SEARCH":
                if arg.endswith("}"):
                    self.dì("+ avanti")
                    parola = self.rfile.read(int(arg[arg.rindex("{") + 1 : -1])).decode()
                    self.riga()
                else:
                    parola = pezzi(arg)[-1]

                if arg.upper().startswith("HEADER "):
                    mid = pezzi(arg)[-1]
                    self.dì("* SEARCH " + " ".join(str(m[0]) for m in posta[scelta] if (email.message_from_bytes(m[2])["Message-ID"] or "").strip() == mid), ok)
                    continue

                def testo(m):
                    e = email.message_from_bytes(m[2], policy=email.policy.default)
                    corpo = e.get_body(("plain", "html"))
                    return f"{e['From']} {e['To']} {e['Subject']} {corpo.get_content() if corpo else ''}".lower()

                self.dì("* SEARCH " + " ".join(str(m[0]) for m in posta[scelta] if parola.lower() in testo(m)), ok)
            else:
                self.dì(f"{tag} BAD sconosciuto")


class Microsoft(Capo):
    """Il finto accesso Microsoft (in chiaro): codice, una volta «non ancora», poi i gettoni."""

    chieste = 0

    def handle(self):
        via, lungo = self.riga().split(" ")[1], 0
        while r := self.riga():
            if r.lower().startswith("content-length:"):
                lungo = int(r.split(":")[1])
        campi = dict(urllib.parse.parse_qsl(self.rfile.read(lungo).decode()))
        if via.endswith("/devicecode"):
            j = {"user_code": "ABCD-EFGH", "device_code": "d1", "verification_uri": "https://microsoft.com/devicelogin", "interval": 1}
        elif campi.get("grant_type", "").endswith("device_code") and not Microsoft.chieste:
            Microsoft.chieste = 1
            j = {"error": "authorization_pending"}
        elif campi.get("device_code") == "d1" or campi.get("refresh_token") == "r1":
            j = {"access_token": PASSWORD, "refresh_token": "r1", "expires_in": 3600}
        else:
            j = {"error": "invalid_grant"}
        c = json.dumps(j).encode()
        self.dì(f"HTTP/1.0 200 OK\r\nContent-Length: {len(c)}\r\n", c)


class Smtp(Capo):
    def handle(self):
        self.dì("220 prova")
        dentro = False
        while True:
            riga = self.riga()
            cmd = riga[:4].upper()
            if cmd == "EHLO":
                extra = ["250-STARTTLS"] if self.tls and not self.server.subito and not isinstance(self.request, ssl.SSLSocket) else []
                self.dì("250-prova", *extra, "250 AUTH PLAIN XOAUTH2")
            elif cmd == "STAR":
                self.dì("220 cifra")
                self.request = self.tls.wrap_socket(self.request, server_side=True)
                self.rfile, self.wfile = self.request.makefile("rb"), self.request.makefile("wb")
            elif cmd == "AUTH":
                _, come, dati = riga.split(" ", 2)
                d = base64.b64decode(dati).decode()
                dentro = d == f"\0{UTENTE}\0{PASSWORD}" if come == "PLAIN" else f"Bearer {PASSWORD}" in d
                self.dì("235 ok" if dentro else "535 password sbagliata")
            elif cmd in ("MAIL", "RCPT"):
                self.dì("250 ok" if dentro else "530 prima l'accesso")
            elif cmd == "DATA":
                self.dì("354 avanti")
                righe = []
                while (r := self.rfile.readline()) not in (b".\r\n", b""):
                    righe.append(r[1:] if r.startswith(b".") else r)
                metti("INBOX", b"".join(righe))
                print("consegnato", file=sys.stderr, flush=True)
                self.dì("250 preso")
            elif cmd == "QUIT":
                return self.dì("221 ciao")
            else:
                self.dì("500 ?")


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = daemon_threads = True

    def handle_error(self, *_):
        pass


if __name__ == "__main__":
    a = sys.argv[1:]
    porte = [int(a.pop(0)), int(a.pop(0))] if len(a) > 1 and a[0].isdigit() else [0, 0]
    tanti = int(a[a.index("--tanti") + 1]) if "--tanti" in a else 0
    if "--tls" in a:
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(a[a.index("--tls") + 1], a[a.index("--tls") + 2])
        Capo.tls = ctx
    semina(tanti)
    servizi = []
    # Con --tls: IMAP cifrato da subito, SMTP con STARTTLS.
    for porta, capo, subito in [(porte[0], Imap, True), (porte[1], Smtp, False)]:
        s = Server(("127.0.0.1", porta), capo)
        s.subito = subito
        servizi.append(s)
        threading.Thread(target=s.serve_forever, daemon=True).start()
    if not porte[0]:
        s = Server(("127.0.0.1", 0), Microsoft)
        s.subito = False
        Microsoft.tls = None
        servizi.append(s)
        threading.Thread(target=s.serve_forever, daemon=True).start()
    print(*[s.server_address[1] for s in servizi], flush=True)
    threading.Event().wait()
