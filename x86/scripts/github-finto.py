#!/usr/bin/env python3
"""GitHub finto per provare l'installazione da link (apps/officina) coi sorgenti e i programmi che si vogliono.
CARTELLA/chi/cosa/: `scheda.json` ({"language", "description", "tag"}), `pubblicati/*` (i file della release, se c'è
`tag`), `sorgenti.tar.gz`. CARTELLA/flathub/: un archivio OSTree, al posto di Flathub. `/ca` dà il file $CA_FINTA: il certificato di chi controlla la rete in cui si prova.
Uso: github-finto.py CARTELLA PORTA"""
import hashlib, http.server, json, os, sys, urllib.parse

class G(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def manda(self, n, b=b"", **h):
        self.send_response(n)
        for k, v in h.items(): self.send_header(k.replace("_", "-"), v)
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        v = [p for p in urllib.parse.unquote(self.path).split("/") if p and p != ".."]
        io = f"http://{self.headers['Host']}"
        if v[0] == "ca":
            return self.manda(200, open(os.environ["CA_FINTA"], "rb").read() if "CA_FINTA" in os.environ else b"")
        if v[0] == "flathub":
            p = os.path.join(sys.argv[1], *v)
            return self.manda(200, open(p, "rb").read()) if os.path.isfile(p) else self.manda(404)
        if v[0] == "file":  # come objects.githubusercontent.com: qui si arriva con un rinvio
            return self.manda(200, open(os.path.join(sys.argv[1], *v[1:]), "rb").read())
        if v[0] != "repos" or not os.path.exists(d := os.path.join(sys.argv[1], *v[1:3])):
            return self.manda(404, b"{}")
        s = json.load(open(f"{d}/scheda.json")); tag = s.get("tag"); resto = v[3:]
        j = lambda x: self.manda(200, json.dumps(x).encode())
        if not resto:
            return j({"name": v[2], "language": s.get("language"), "description": s.get("description"), "default_branch": "main", "pushed_at": "2026-12-20T10:00:00Z"})
        if resto[0] in ("tarball", "asset"):
            f = "sorgenti.tar.gz" if resto[0] == "tarball" else f"pubblicati/{resto[1]}"
            return self.manda(302, Location=f"{io}/file/{v[1]}/{v[2]}/{f}")
        if tag and resto in (["releases", "latest"], ["releases", "tags", tag]):
            p = f"{d}/pubblicati"; a = []
            for f in sorted(os.listdir(p)) if os.path.isdir(p) else []:
                b = open(f"{p}/{f}", "rb").read()
                a.append({"name": f, "size": len(b), "digest": "sha256:" + hashlib.sha256(b).hexdigest(), "browser_download_url": f"{io}/repos/{v[1]}/{v[2]}/asset/{f}"})
            return j({"tag_name": tag, "assets": a})
        self.manda(404, b"{}")

http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[2])), G).serve_forever()
