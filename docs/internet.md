# Internet nel Browser (verifica 21/12/2026)

Prova in QEMU con `x86/scripts/test-web.sh SITO [attesa] [nome]` (feature `web-test`): l'host fa da «Internet».
`web-bridge.py` risponde al DNS cifrato (DoT, certificato di prova) con 10.0.2.2 e inoltra i byte TLS, senza toccarli,
al sito vero (SNI, via `HTTPS_PROXY` se c'è). Il kernel verifica quindi il certificato VERO con le radici Mozilla.
Schermata in `x86/build/web-NOME.png`. Scrivere solo host o parole nell'indirizzo (la tastiera QMP perde `:` e `/`).

| Sito | Esito |
|---|---|
| it.wikipedia.org | carica (DNS, TCP, TLS, redirect, gzip); immagini solo se l'host del CDN è raggiungibile |
| www.google.com | carica la home vera (logo, campo, pulsanti) |
| ricerca (DuckDuckGo html) | risultati veri, link cliccabili |
| nodejs.org | HTTP/2 + `br`: `web: h2 br 62204->541210 byte 200 https://nodejs.org/en` (307 seguito in h2), 24 risorse tutte h2 br |
| html.duckduckgo.com | HTTP/2 + `br` (302 → /html/, 1227→3108 byte) |
| it.wikipedia.org (h2) | HTTP/2 + gzip, 9 risposte su una connessione |
| www.youtube.com | non utile: serve JavaScript pesante e video. Prima mandava il kernel in PANIC (heap 160 MB finito da base.js e CSS da 4 MB); ora script e CSS oltre i tetti (512 KB l'uno, 1 MB/1,5 MB per pagina) si saltano e si vede solo lo scheletro |

Catena: virtio-net/e1000 → DHCP → DNS (DoT 853 → DoH 443 → chiaro con avviso, cache col TTL) → TCP smoltcp →
TLS 1.3/1.2 rustls con ALPN `h2`/`http/1.1` → HTTP/2 (`web/src/h2.rs`, HPACK) o HTTP/1.1 (redirect, chunked,
gzip/deflate/`br`) → motore `web/`. Con `web-test` ogni risposta scrive sulla seriale `web: PROTOCOLLO CODIFICA
compressi->decompressi byte STATO URL` (`web::http::set_trace`). Il certificato di prova nasce all'avvio dello script:
QEMU usa ora l'ora dell'host (`-rtc base=utc`), con una data fissa più vecchia il DoT di prova falliva («non ancora valido»).
Chi avvolge un `Stream` (es. `update.rs`) deve inoltrare `alpn()`, se no parla HTTP/1.1 a un server che aspetta h2.
Limiti noti: solo IPv4 (DNS tipo A), HTTP/2 una richiesta alla volta per connessione (niente multiplex), niente HTTP/3,
JavaScript solo piccolo (interprete Rust senza JIT).
