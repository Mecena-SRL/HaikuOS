# Browser: stato e roadmap

> Obiettivo dichiarato: un browser "al livello di Firefox e Safari". È un lavoro di anni e di
> squadre grandi: **non è raggiunto e questo documento non lo dichiara**. Qui c'è la base che
> esiste, verificata da test, e l'elenco onesto di ciò che manca.

Codice: crate `web/` (`no_std` + `alloc`, nessun I/O proprio). Il vecchio browser a righe resta in
`sysapps/src/browser.rs` finché il nuovo motore non è collegato all'interfaccia.

## Cosa c'è (verificato con `cargo test -p web` e `cargo test -p tls`)

| Area | Modulo | Stato |
|---|---|---|
| URL | `web::url` | Parser WHATWG completo (macchina a stati, IPv4/IPv6, `file:`, relativi, percent-encoding), Punycode. |
| Compressione | `web::inflate` | DEFLATE, zlib, gzip con checksum e limite di output. |
| HTTP | `web::http` | HTTP/1.1 sans-IO: chunked, Content-Length, keep-alive con ritentativo, redirect 301–308, gzip/deflate, flag `secure`/`downgraded`. Test su socket reali. |
| TLS | `tls/tests/https_web.rs` | HTTPS end-to-end con TLS 1.3 (embedded-tls + webpki) contro `openssl s_server`: CA giusta → risposta; CA sbagliata → `HttpError::Certificate`. |
| HTML | `web::html` | Tokenizer con tutti gli stati della specifica, 2231 entità, tree builder con tutte le modalità di inserimento, adoption agency, foster parenting, SVG/MathML, template, quirks. |
| DOM | `web::dom` | Arena di nodi, attraversamenti, `title`, `getElementById`, dump nel formato html5lib. |
| CSS sintassi | `web::css::syntax` | Tokenizer e parser CSS Syntax 3 con recupero degli errori. |
| Selettori | `web::css::selector` | Level 3 + `:is`/`:where`/`:not`/`:has` (relativi), An+B, specificità, stati hover/focus. |
| Cascata | `web::css::cascade` | Origini e `!important`, specificità, ereditarietà, shorthand, `var()`, `calc()` lineare, `@media`, foglio UA. |
| Layout | `web::layout` | Blocchi (margini auto, collasso tra fratelli, box-sizing, min/max), righe inline con a capo e `white-space`, liste, inline-block, flexbox, tabelle da min/max-content, segnaposto per immagini e form. |
| Browser | `web::browser` | Schede, avanti/indietro/ricarica, segnalibri, cronologia, pagine `about:`, scorrimento, clic sui link, https per primo, indicatore di sicurezza, contenuto misto bloccato per i CSS. |
| Immagini | `web::image` | Decodificatori PNG, JPEG sequenziale e GIF, cache per pagina. |
| App | `apps/browser` | Chrome (schede, barra indirizzi con lucchetto o «Non sicuro», segnalibro) e disegno della pagina con i colori veri su framebuffer a 32 bit. Anteprime in `docs/screenshots/browser-*.png`. |

I test sono scritti a mano prendendo i casi dalle specifiche (RFC 3986/5869/1951/1952, esempi WHATWG,
html5lib-tests, Selectors 3/4). **Non** girano ancora le suite ufficiali (html5lib-tests, WPT):

**Blocco di pubblicità e traccianti** (`web/src/adblock.rs`): regole in stile EasyList (host `||`, `*`, `^`, `@@`, tipo, `third-party`, `domain=`, filtri estetici `##`), indice per host e per parola, elenco di base in `adblock_default.txt`; `Browser` lo applica prima di ogni richiesta di fogli e immagini e inietta il CSS estetico. Non supportate: regex, `redirect`, `csp`, `removeparam`, `+js()`. Mancano: caricare EasyList da disco/rete, contatore nella UI, blocco degli script (arriva col JS).

**Lettura, schede private, percorso di rete** (`web/src/reader.rs`, `Tab::{reader,private,route}`): Lettura estrae il testo principale (punteggio per paragrafi e link, scarta menu/commenti/moduli/script) e lo mostra in colonna da 640 px; la scheda privata non scrive la cronologia e usa cookie a parte cancellati alla chiusura; `Connector::connect_via(route, …)` è la presa per una VPN per scheda (0 = diretto). Manca: il tunnel WireGuard vero dietro la presa (serve la rete del kernel), cache a parte per le private.

**Nella scrivania** (`desk/src/apps/web.rs`): foglio Protezione sotto il lucchetto (cifratura, blocco, script, cookie; anteprima `preview 1280 800 DIR browser`); cookie, HSTS e cache HTTP accesi (ora Unix dai minuti del sistema), menu Protezione con «Esegui gli script» e «Cancella i cookie»; Vista ▸ Modo Lettura (Ctrl Alt R), Pagina ▸ Nuova scheda privata (Ctrl Maiusc N, non scrive cronologia né ripristino), menu Protezione (blocco acceso/spento e contatore), contatore e «Privata» nella riga di stato. Non ancora le tavole #732 (schede a tessere, foglio Protezione, pannello laterale, T9, numeri sui link).

**Interprete JavaScript** (`web/src/js/`: `lex`, `parse`, `mod` = valutatore, `builtins`, `promise`, `dom`): ES2015+ con classi (campi, privati `#x`, `static`, `extends`, `super`, get/set), Promise (then/catch/finally/all/allSettled/race), `async`/`await` (l’attesa è bloccante: fa girare gli altri lavori finché la promessa si risolve), microtask; con espressioni regolari (`regex.rs`, a ritorno indietro con tetto di passi), Map/Set e Date (UTC); senza generatori, `fetch`, Intl, Symbol, proxy; funzioni, chiusure, `let/const` per giro, destrutturazione, spread, template, `try/catch/finally`, prototipi, `new`, `bind/call/apply`, Array/String/Number/Object/Math/JSON/console/timer. Tetti di passi (5 M) e di profondità (80). Collegato al DOM (`web/src/js/dom.rs`: `document`, `window`, elementi, `classList`, `style`, `innerHTML`, eventi con risalita, timer): `Browser` esegue gli `<script>` (anche esterni, passando dal blocco) e mostra la pagina modificata. **Pagina viva** (`Tab.js`): l’interprete resta con la scheda; gli elementi che rispondono al clic (campi, pulsanti, ascoltatori) escono marcati `data-hk` e il layout li rende zone `hk:id`; `Browser::activate` (fuoco, caselle, `click` agli script, invio del modulo o il collegamento), `type_text` (evento `input`), `submit_focus`, moduli GET/POST `x-www-form-urlencoded` con evento `submit`. Tornando indietro la pagina non è più viva. **`fetch`** (`js/fetch.rs`): la chiamata accoda la richiesta e torna una promessa; il browser la esegue con la sua rete (contenuto misto e blocco `Xhr` come il resto) e la risolve (`ok`, `status`, `headers.get`, `text()`, `json()`); un `await` su un `fetch` usa la rete subito (`with_net`). Niente CORS né XHR. **Generatori** (`function*`, `yield`, `yield*`): girano tutti alla chiamata e si leggono con `next()` (tetto 10 000 valori: un generatore infinito dà i primi 10 000); **Symbol** con `Symbol.iterator` (chiavi stringa riservate `@@…`, `typeof` dice ancora `string`); `for…of`/spread seguono il protocollo degli iteratori. Mancano: generatori veri (a passi), Symbol, Intl, test262, `multipart/form-data`, `<select>` a tendina.
serve accesso di rete a quei repository o una copia nel repo.

## Cosa manca, per priorità

### 1. Portare il browser nel sistema (prossimi passi)
- **Lanciatore**: l'app `apps/browser` non è ancora collegata al desktop di `gui` (eventi reali di mouse e tastiera, finestra ridimensionabile). Va fatto quando l'interfaccia del sistema si stabilizza.
- **Rete reale**: connettore TCP/TLS sopra lo stack ARM64 (`arm64/uefi/src/tcp.rs`, oggi solo HTTP/1.0 verso un IP noto) e un **risolutore DNS**.
- **Layout fatto in questo giro**: collasso dei margini genitore/figlio, float con testo che scorre attorno e `clear`, contesti di formattazione a blocco che contengono i float, posizionamento assoluto (e `right`/`bottom`), ancore `#frammento` con scorrimento.
- **Layout ancora mancante**: margini dei blocchi vuoti che collassano attraverso se stessi, baseline tipografica vera, `overflow` con ritaglio e barre di scorrimento interne, float dentro le righe (si posizionano all'inizio della riga corrente).
- **Testo** fatto (22/12, vedi sotto «Caratteri»); manca quello da destra a sinistra e l'arabo unito.
- Il chrome a token funziona su tutti i backend; il disegno della pagina con colori veri richiede il framebuffer a 32 bit (su GBA servirebbe una riduzione a 4 toni).

### 2. Sicurezza
- **Fatti in `web::net` e `http::Client`** (spenti di serie, `Client::with_policies()` li accende; l'ora arriva da `Client.now`): **cookie** RFC 6265bis (`Secure`, `HttpOnly`, `SameSite` Lax di serie, prefissi `__Secure-`/`__Host-`, `Domain`/`Path`, scadenza, blocco delle terze parti), **HSTS** (`max-age`, `includeSubDomains`, upgrade http→https), **cache HTTP privata** (`max-age`, `Expires`, euristica da `Last-Modified`, `no-store`/`no-cache`, `If-None-Match`/`If-Modified-Since` con 304, budget con scarto del meno usato). Mancano: lista dei suffissi pubblici per `Domain`, `Vary`, HSTS preload, politica della stessa origine/CORS/CSP. (prima di aprire siti veri)
- Verifica dei certificati già fatta nel test; manca un **archivio di CA radice** nel sistema, un orologio affidabile per la scadenza, OCSP/CRL, Certificate Transparency.
- **Avviso su HTTP non cifrato** e sul declassamento https→http: il dato c'è (`Response::secure`, `downgraded`), manca l'interfaccia.
- HSTS, mixed content, politica della stessa origine, CORS, CSP, sandbox degli iframe, isolamento dei processi per sito.
- Cookie (RFC 6265bis) con `Secure`/`HttpOnly`/`SameSite`: non implementati.
- Solo `Aes128GcmSha256` nel test TLS: servono altre suite e la ripresa di sessione.

### 3. Rete
- HTTP/2 fatto 21/12 (`web/src/h2.rs`: ALPN, HPACK, controllo di flusso; prova in QEMU su nodejs.org e DuckDuckGo con `br`); resta il multiplex di più richieste per connessione e la priorità. HTTP/3 (QUIC), cache HTTP, richieste condizionali, `zstd` (`br` fatto 21/12, `web/src/brotli.rs`), proxy, autenticazione, pipelining, download in streaming verso il disco, gestione dei tempi di attesa.
- Codifiche diverse da UTF-8 (sniffing di `<meta charset>`, windows-1252, legacy CJK).
- IDNA completo (tabella UTS #46 e NFC): oggi solo minuscole + Punycode.

### 4. HTML/DOM
- Parsing di frammenti (`innerHTML`), `document.write`, parsing incrementale durante il download.
- Eventi DOM, form (invio, validazione, controlli interattivi), `<iframe>`, `<audio>`, `<canvas>`. `<video>` fatto: VP8 e VP9 in WebM e MP4 con l'audio, rifatto il 22/12 ([video.md](video.md)); mancano i comandi sopra il filmato e AV1.

### 5. CSS
- **`::before`/`::after` con `content`** (stringhe e `attr()`) fatti: `generate_pseudos` crea uno `<span data-hk-pseudo>`. Mancano contatori, `@font-face`, web font.
- **Grid fatta** (`web/src/layout/grid.rs`, `web/src/css/grid.rs`): tracce fisse, `fr`, `auto`, `minmax`, `repeat` con `auto-fill`/`auto-fit`, linee, `span`, aree con nome, collocazione automatica per righe, `gap`. Mancano `grid-auto-flow: column`, `dense`, righe con nome, `subgrid`, `justify-items`.
- **z-index** (box assoluti con z esplicito: negativi sotto, positivi sopra) e **tabelle** (`rowspan`, `colspan` che pesa sulle colonne, `border-spacing`/`cellspacing`, `border-collapse` semplice) fatti.
- `position: fixed/sticky` fatti (`Page::pins`, `Pin::dy`: tolti dal flusso, spostati con lo scorrimento, disegnati sopra). Layout mancanti: `vertical-align` nelle celle, `table-layout: fixed`, multicolonna, `writing-mode`, testo bidirezionale.
- Fatti (21/12): `border-radius`, `box-shadow`, gradienti lineari/radiali, `background-image` (size/position/repeat), `opacity`, `transform: translate`, `@keyframes` + `animation` su opacità e spostamento (nel disegno, senza rifare il layout, 20 fotogrammi/s). Mancano: `transition` (serve il confronto tra vecchio e nuovo stile per elemento), rotate/scale/matrici, filtri, `z-index` e contesti di impilamento completi.
- Sillabazione automatica (il trattino morbido c'è), ideogrammi (nessun carattere di sistema li ha).

### 6. Immagini
- **PNG fatto** (`web::image::png`: tutti i tipi di colore e profondità, tRNS, Adam7, CRC; vettori in `web/testdata/png` da `tools/gen-png-tests.py`). Le immagini vengono scaricate (max 64 per pagina, contenuto misto bloccato), usate per le dimensioni intrinseche e disegnate con alfa.
- **JPEG sequenziale** (`web::image::jpeg`: baseline/esteso Huffman, grigio e YCbCr, 4:4:4/4:2:2/4:2:0 con interpolazione, riavvii) e **GIF** (`web::image::gif`: LZW, interlacciata, trasparenza, primo fotogramma) fatti, provati contro una libreria di riferimento (`web/tests/image_formats.rs`, `web/testdata/img`).
- **JPEG progressivo** (scansioni DC/AC con raffinamento, riavvii, file troncati) fatto.
- **SVG completo** (`web::svg`): scena vettoriale disegnata a ogni misura; CSS e attributi di presentazione, `use`/`symbol` anche da un altro file della stessa origine, sfumature, motivi, tratti con punte e frecce, testo anche su curva, `clip-path`, `mask`, filtri (sfocatura, ombre, matrici, composizioni, spostamento), fusioni, trasformazioni e animazioni CSS. Vale per i disegni nella pagina, come file e scritti in un indirizzo `data:`. Mancano SMIL, `foreignObject`, `feTurbulence`, `feImage` e le luci.
- WebP fatto, anche animate (`prisma/src/image/webp.rs` sopra `hvideo`). Mancano gamma e profili colore, caricamento progressivo. `srcset` e `data-src` fatti.

### 7. JavaScript — **fuori scope per ora**
Nessun motore JS. Molti siti moderni senza JS mostrano poco o nulla. Un motore JS conforme (con JIT,
GC, DOM bindings, Web API) è il lavoro più grande di tutti: va pianificato a parte. Il tree builder
lavora già con "scripting disattivato" (`<noscript>` viene mostrato).

### 8. Qualità e prestazioni
- Suite ufficiali: html5lib-tests, WPT (URL, CSS, HTML), Acid2 come traguardo intermedio.
- Fuzzing continuo di tokenizer HTML/CSS, URL e inflate.
- Misure di memoria e tempo su hardware reale; invalidazione incrementale di stile e layout.
- Accessibilità (albero di accessibilità, lettori di schermo), stampa, zoom.

## Stato 20/12 sera e scelte rimandate

- Schede che dormono: posate o ridotte da 10 minuti liberano pagina, JS e immagini (`Browser::nap`), tornando davanti si ricaricano.
- Forma a tasti: numeri 1-9 sui primi link visibili.
- **Caratteri rifatti (22/12)**, `web/src/font/`: TrueType, CFF e CFF2, WOFF e WOFF2, assi variabili, kerning, accenti, legature e le altre sostituzioni OpenType, icone scritte a parole, emoji a colori a strati (COLR 0). Provato segno per segno contro HarfBuzz su 40 caratteri veri. Un carattere si scarica solo se una lettera della pagina lo chiede (fino a 24 per pagina). I nomi che i siti usano (Arial, Times, Georgia, Verdana, `system-ui`…) hanno un carattere libero con le stesse larghezze, così i testi vanno a capo dove vanno negli altri browser; i campi dei moduli si misurano allo stesso modo. Mancano COLR 1, le regole per singola lingua e la composizione degli accenti sciolti.
- **VPN per scheda e processo per sito rimandati al lavoro di sistema**: la presa c'è (`Connector::connect_via`, `Tab::route`), il tunnel `haiku-wg` esiste (Trama). Manca la rete TCP del kernel sotto il Browser e un modello di processi isolati con quote (filone app isolate): senza, non si può provare né l'uno né l'altro.
- 21/12: Scaricati (file in Download, pannello), menu a tendina dei `<select>`, `XMLHttpRequest` asincrono scritto in JS sopra `fetch` (niente richieste sincrone), `<input type=file>` con scelta dai file di Download e Documenti e invio `multipart/form-data`. La scrittura sul telefono a tasti usa i tocchi ripetuti del sistema (niente T9 predittivo).
