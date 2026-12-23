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
| pypi.org, nodejs.org, it.wikipedia.org (23/12) | le pagine intere, vive, uguali a Chromium: menu, ricerca, riquadri al passaggio del mouse; restano liberi 138, 80 e 97 MB su 160 |
| www.youtube.com (23/12) | carica i suoi 11 MB di script senza più PANIC, ma il più grande non sta nei 160 MB del heap: il motore lo rifiuta e resta lo scheletro |

Catena: virtio-net/e1000 → DHCP → DNS (DoT 853 → DoH 443 → chiaro con avviso, cache col TTL) → TCP smoltcp →
TLS 1.3/1.2 rustls con ALPN `h2`/`http/1.1` → HTTP/2 (`web/src/h2.rs`, HPACK) o HTTP/1.1 (redirect, chunked,
gzip/deflate/`br`) → motore `web/`. Con `web-test` ogni risposta scrive sulla seriale `web: PROTOCOLLO CODIFICA
compressi->decompressi byte STATO URL` (`web::http::set_trace`). Il certificato di prova nasce all'avvio dello script:
QEMU usa ora l'ora dell'host (`-rtc base=utc`), con una data fissa più vecchia il DoT di prova falliva («non ancora valido»).
Chi avvolge un `Stream` (es. `update.rs`) deve inoltrare `alpn()`, se no parla HTTP/1.1 a un server che aspetta h2.
Limiti noti: IPv6 solo con SLAAC e IPv4 accanto (sotto), HTTP/2 una richiesta alla volta per connessione (niente
multiplex), niente HTTP/3. Il motore: [browser-roadmap.md](browser-roadmap.md).

## IPv6

- Interfaccia (`net/src/lib.rs`): ogni scheda Ethernet ha il link-local fe80::/64 e fa SLAAC con smoltcp
  (`proto-ipv6-slaac`): sollecitazione del router, prefisso /64 dall'annuncio, identificativo EUI-64 del MAC
  (stabile), rotta predefinita via il router. `Link::ipv6()` dà indirizzo e router; il DHCP tocca solo IPv4.
  I tunnel (pacchetti IP nudi) restano solo IPv4.
- DNS (`x86/kernel/src/netio.rs`, `net/src/dnsmsg.rs`): A come prima (DoT → DoH → chiaro). Solo se la rete in
  uscita ha IPv6 si chiede anche l'AAAA, per la strada che ha appena funzionato per l'A. La cache tiene le due
  famiglie e ricorda anche «nessun AAAA» (TTL, 5 minuti in chiaro). Senza IPv6 nulla cambia.
- Connessione (`KConnector::connect`): Happy Eyeballs in piccolo (RFC 8305). IPv6 parte per primo; dopo 300 ms,
  o appena fallisce, parte anche IPv4 sulla stessa porta locale; vince il primo connesso. Letterali `[2001:db8::1]`:
  `web/src/url.rs` li legge, `web::http` toglie le parentesi prima del `Connector`.
- Firewall del dispositivo (`router/src/hostfw.rs`): stesse regole per IPv6; ICMPv6 passa tranne la richiesta di eco.
- Non fatto: RDNSS (DNS dagli annunci) e DHCPv6, quindi niente reti solo IPv6 (la rete in uscita richiede ancora un
  gateway IPv4); indirizzi temporanei (RFC 8981) e DAD; i server DNS sono solo IPv4.

Prova: `x86/scripts/test-ipv6.sh` (feature `ipv6-test`, si chiude da solo, ~25 s con il kernel già compilato).
L'host di questa macchina non ha IPv6, quindi due avvii: (1) slirp di QEMU con IPv6: indirizzo SLAAC vero
(`[ok] ipv6: slaac fec0::5054:ff:fe12:3456 via fe80::2`), le connessioni IPv6 verso l'host si perdono e
`doppio.haiku.test` (A + AAAA) arriva per IPv4 in ~310 ms; (2) slirp solo IPv4 più `ipv6-test-net.py` sullo
stesso hub di QEMU, che fa da router e host IPv6 (fec0::2): la pagina arriva per IPv6 da `http://[fec0::2]:8086/`
e da `doppio.haiku.test` («ciao da fec0::… via ipv6»), per IPv4 da 10.0.2.2, e `rotto6.haiku.test` (AAAA
irraggiungibile) ripiega su IPv4 in ~300 ms. Su una macchina con IPv6 basta il primo avvio con un server su `::`.

## DNS: misure (21/12/2026, `x86/scripts/test-dns-qualita.sh`, QEMU con crittografia in software)
| Caso | Prima | Ora |
|---|---|---|
| Nome nuovo (TLS 853 compreso l'handshake) | 96 ms | 96 ms |
| Stesso nome di nuovo (cache, TTL del server 1 min–1 h) | 1 ms | 1 ms |
| CNAME seguito | ok | ok |
| Nome inesistente | provava l'altro server, DoH e DNS in chiaro (perdita del nome + falso avviso) | 53 ms, una sola domanda, ricordato 60 s |
| Server lento (2 s) | atteso, ok | ok |
| Server che accetta ma tace | 20 s | 9 s (4 s cifrato + 5 s ripiego in chiaro) |
| Risposta con identificativo falso | scartata (ripiego, 5 s) | uguale |
Resta: una connessione TLS nuova per ogni domanda (niente riuso), solo record A e AAAA, nessun DNSSEC.
