#!/usr/bin/env python3
"""Server CalDAV/CardDAV finto per le prove (utente «prova» o «prova@dominio», password «pw»), solo in locale.
Uso: dav-prova.py [porta] [--tls cert chiave]; scrive la porta su stdout. Dati inventati, in memoria."""
import base64, hashlib, re, ssl, sys, time
from http.server import BaseHTTPRequestHandler, HTTPServer

card = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:a1\r\nFN:Ada Prova\r\nTEL:+39 333 0000001\r\nPHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAoHBwgHBgoICAgLCgoLDhgQDg0NDh0VFhEYIx8lJCIfIiEmKzcvJik0KSEiMEExNDk7Pj4+JS5ESUM8SDc9Pjv/2wBDAQoLCw4NDhwQEBw7KCIoOzs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozv/wAARCABAAEADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwCjRRRXMfLhRWpomiNqru7yGOGMgEhclj6Dt0/mOK7G10+zsgBbW6RnGNwGWIznr1NZyqKOh6OGy+pXjzN2R51RXo9zZ214m24gSUYIG5ckZ64Pb8K5PXdAGnobq3YtAXwUIOY89Oe4z6+3WiNRPQrE5bUox507oxKKKK0PMCiiigD0XT7UWVhDbADMaANgkgt1J5981YqGzuVvLOK4XGJEDYBzg9xn2PFTVxvc+4hyqC5dgpssaTRPFINyOpVhnqD1p1IzKiF3YKqjJJOABQU7W1PNp4Wt7iSByC0blCR0yDimVJdTfabuafbt812fbnOMnNR12Hw8rXdtgooqNmIYgGk3Y68DgamNqOnTaTSvr8vJ9zf0DXV08Nb3RcwMQUI58s5549O/4dOa7COWOaMSRSLIh6MpyD+NeX729afDdXFu5eCZ4mIwSjbTj8KwlyvVH1eFyzHUY8knFr1f+R6czKiF3YKqjJJOABXL+IPEEc8TWVk7EbsSSDow9B6j39u4Nc3Ne3Vzt8+4kl29N7FsfnUW9vWlHlWrKxOW42rFwg4pPzf+RLRUQdiRzUtdEZJnyuOy+rgpKNRp37f8MgqJ/vGpaif7xqKmx6nDX+9y/wAL/NDaKKKxPvAooooAVfvD61NUK/eH1qatqex8TxN/Gp+j/M//2Q==\r\nEND:VCARD\r\n"
ev = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:e1\r\nDTSTART:" + time.strftime("%Y%m%d") + "T100000Z\r\nSUMMARY:Prova\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
FILE = {"/card/prova/rubrica/a1.vcf": card, "/cal/prova/casa/e1.ics": ev}
RACCOLTE = {"/card/prova/rubrica/": "<a:addressbook/>", "/cal/prova/casa/": "<c:calendar/>"}
etag = lambda s: '"%s"' % hashlib.sha1(s.encode()).hexdigest()[:12]
xml = lambda s: s.replace("&", "&amp;").replace("<", "&lt;").replace("\r", "&#13;")

def risposta(href, props):
    return f"<d:response><d:href>{href}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def manda(self, stato, corpo="", **h):
        b = corpo.encode()
        self.send_response(stato)
        for k, v in h.items(): self.send_header(k.replace("_", "-"), v)
        self.send_header("Content-Length", str(len(b)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(b)
    def corpo(self):
        return self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
    def entra(self):
        # L'utente è «prova», da solo o come indirizzo (prova@dominio).
        a = base64.b64decode(self.headers.get("Authorization", "Basic ")[6:]).decode()
        if a.partition(":")[0].partition("@")[0] == "prova" and a.partition(":")[2] == "pw": return True
        self.corpo(); self.manda(401, WWW_Authenticate='Basic realm="prova"'); return False
    def multi(self, r):
        self.manda(207, '<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="urn:ietf:params:xml:ns:carddav">' + "".join(r) + "</d:multistatus>", Content_Type="application/xml")
    def do_PROPFIND(self):
        if self.path.startswith("/.well-known/"):
            self.corpo(); return self.manda(301, Location="/dav/")
        if not self.entra(): return
        q, p = self.corpo(), self.path
        if "current-user-principal" in q:
            return self.multi([risposta(p, "<d:current-user-principal><d:href>/pr/prova/</d:href></d:current-user-principal>")])
        if "home-set" in q:
            tag, casa = ("a:addressbook-home-set", "/card/prova/") if "addressbook" in q else ("c:calendar-home-set", "/cal/prova/")
            return self.multi([risposta(p, f"<{tag}><d:href>{casa}</d:href></{tag}>")])
        if p in RACCOLTE:
            return self.multi([risposta(p, "<d:getetag/>")] + [risposta(h, f"<d:getetag>{etag(t)}</d:getetag>") for h, t in FILE.items() if h.startswith(p)])
        self.multi([risposta(h, f"<d:resourcetype><d:collection/>{t}</d:resourcetype><d:displayname>Prova &amp; casa</d:displayname><x:getctag xmlns:x=\"http://calendarserver.org/ns/\">{etag(''.join(v for k, v in sorted(FILE.items()) if k.startswith(h)))[1:-1]}</x:getctag>") for h, t in RACCOLTE.items() if h.startswith(p)])
    def do_REPORT(self):
        if not self.entra(): return
        q = self.corpo()
        tag = "a:address-data" if "addressbook" in q else "c:calendar-data"
        self.multi([risposta(h, f"<d:getetag>{etag(FILE[h])}</d:getetag><{tag}>{xml(FILE[h])}</{tag}>") for h in re.findall("<d:href>(.*?)</d:href>", q) if h in FILE])
    def do_PUT(self):
        if not self.entra(): return
        t, ora = self.corpo(), FILE.get(self.path)
        m, n = self.headers.get("If-Match"), self.headers.get("If-None-Match")
        if (n == "*" and ora is not None) or (m and (ora is None or m != etag(ora))): return self.manda(412)
        FILE[self.path] = t
        print("PUT", self.path, t.replace("\r\n", " | "), file=sys.stderr, flush=True)
        self.manda(201 if ora is None else 204, ETag=etag(t))
    def do_DELETE(self):
        if not self.entra(): return
        ora, m = FILE.get(self.path), self.headers.get("If-Match")
        if ora is None: return self.manda(404)
        if m and m != etag(ora): return self.manda(412)
        del FILE[self.path]
        self.manda(204)

arg = sys.argv[1:]
s = HTTPServer(("127.0.0.1", int(arg[0]) if arg else 0), H)
if "--tls" in arg:
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(*arg[arg.index("--tls") + 1:][:2])
    s.socket = ctx.wrap_socket(s.socket, server_side=True)
print(s.server_port, flush=True)
if "--log" in arg:
    H.log_message = lambda self, f, *a: print(self.command, self.path, a[1] if len(a) > 1 else "", flush=True)
s.serve_forever()
