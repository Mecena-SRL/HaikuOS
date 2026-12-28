#!/usr/bin/env python3
"""Un sito con un modello, come quelli veri: manda a un collegamento temporaneo, dà il file a pezzi e ogni
tanto cade la linea. Uso: llm-server.py porta file"""
import http.server, os, sys

DATA = open(sys.argv[2], "rb").read()
asks = 0


class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        global asks
        asks += 1
        if self.path == "/modello":
            self.send_response(302)
            self.send_header("Location", f"/temporaneo/{asks}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        a, b = self.headers["Range"].removeprefix("bytes=").split("-")
        a, b = int(a), min(int(b), len(DATA) - 1)
        body = DATA[a : b + 1]
        self.send_response(206)
        self.send_header("Content-Range", f"bytes {a}-{b}/{len(DATA)}")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if asks == 2:
            self.wfile.write(body[: len(body) // 3])
            self.wfile.flush()
            self.connection.close()
            self.close_connection = True
        else:
            self.wfile.write(body)

    def log_message(self, f, *a):
        print(self.command, self.path, self.headers.get("Range"), flush=True)


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Site).serve_forever()
