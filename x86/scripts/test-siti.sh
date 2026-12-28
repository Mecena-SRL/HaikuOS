#!/usr/bin/env bash
# I dati dei siti restano dopo lo spegnimento, nella casa cifrata della persona (docs/browser-roadmap.md): una pagina
# scrive in localStorage, in un cookie e in IndexedDB, la corrente va via, e al riavvio dice che cosa ha ritrovato.
set -uo pipefail
cd "$(dirname "$0")/.."
. scripts/certs.sh
[ -f build/web-kernel.ok ] || { KERNEL_FEATURES=web-test ./scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }; cp build/haikuos.img build/web.img; touch build/web-kernel.ok; }
python3 -u - > build/siti.log 2>/dev/null <<'P' &
import http.server
PAGE = b"""<!doctype html><title>Prova dei siti</title><h1>Prova dei siti</h1><p id=p></p><script>
const giro = +localStorage.giro || 0, visto = `giro=${giro} ${document.cookie || "nessun cookie"}`;
localStorage.giro = giro + 1;
document.cookie = `accesso=${giro + 1}; max-age=99999`;
const r = indexedDB.open("prova");
r.onupgradeneeded = () => r.result.createObjectStore("s");
r.onsuccess = () => {
  const t = r.result.transaction("s", "readwrite"), s = t.objectStore("s");
  let base;
  s.get(1).onsuccess = (e) => s.put({ giro: (base = e.target.result?.giro ?? 0) + 1 }, 1);
  t.oncomplete = () => fetch("/visto?" + encodeURIComponent(document.querySelector("#p").textContent = `${visto} base=${base}`));
};
</script>"""
class Sito(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/visto?"): print(__import__("urllib.parse").parse.unquote(self.path[7:]))
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
http.server.ThreadingHTTPServer(("127.0.0.1", 8787), Sito).serve_forever()
P
sito=$!
GITHUB_FINTO=8787 python3 scripts/web-bridge.py $T/srv.pem $T/srv.key > build/siti-ponte.log 2>&1 &
ponte=$!
trap 'kill $sito $ponte 2>/dev/null' EXIT
rm -f build/siti.img; truncate -s 256M build/siti.img
export QEMU_DRIVES="-drive file=build/web.img,format=raw,if=ide,index=0,media=disk,snapshot=on -drive file=build/siti.img,format=raw,if=ide,index=1,media=disk"
export QEMU_EXTRA="-rtc base=utc -netdev user,id=n0 -device virtio-net-pci,netdev=n0"
apri=(key:meta_l type:browser key:ret sleep:4 key:ctrl+l type:http://github.prova/ key:ret "wait:/visto" sleep:8) # i tavoli si salvano ogni 5 s
avvio() { python3 scripts/qemu-ui.py build/serial-siti$1.log "wait:scrivania pronta" sleep:2 key:ret "wait:[ok] accesso: " "${@:2}" shot:build/shot-siti$1.ppm || exit 1; }
avvio 1 sleep:4 "${apri[@]}"
# la finestra di prima si riapre da sola, una seconda vede gli stessi dati
avvio 2 "wait:/visto" sleep:4 "${apri[@]}"
cat build/siti.log
[ "$(cat build/siti.log)" = "giro=0 nessun cookie base=0
giro=1 accesso=1 base=1
giro=2 accesso=2 base=2" ] && echo "OK dati dei siti, basi di dati e cookie ritrovati dopo il riavvio, uguali in due finestre" || { echo "FALLITO dati dei siti"; exit 1; }
