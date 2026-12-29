# Browser: com'è fatto, cosa sa, cosa manca (28/12/2026)

> Obiettivo di Ivan: «al pari dei migliori browser moderni». Il confronto è sempre con Chromium, sulle stesse pagine.
> Non ci siamo ancora: in fondo c'è l'elenco onesto di ciò che manca.

Tutto nostro, in Rust `no_std` + `alloc`, senza compilatore al volo (JIT). `web/` è il motore e non fa mai I/O da sé:
la rete arriva da un `Connector`, l'ora e la memoria libera da chi lo ospita. `apps/browser` disegna la pagina,
`desk/src/apps/web.rs` è la finestra della scrivania.

## I pezzi

| Pezzo | Dove | Cosa fa |
|---|---|---|
| Rete | `client.rs`, `http.rs`, `h2.rs`, `net.rs`, `inflate.rs`, `brotli.rs` | tante richieste insieme senza fermare la pagina, HTTP/1.1 e HTTP/2, gzip e Brotli, cookie, HSTS, cache, blocco dei contenuti misti ([internet.md](internet.md)) |
| Pubblicità e traccianti | `adblock.rs` | regole in stile EasyList, prima di ogni richiesta |
| Documento | `html/`, `dom.rs`, `field.rs`, `charset.rs` | HTML5 com'è nella specifica, stato vero dei campi, codifiche a un byte |
| Stili | `css/` | selettori fino a `:has`, `@media`, `@supports`, `@container`, `@layer`, variabili, `calc()`, colori in ogni spazio (`color.rs`), animazioni e transizioni (`motion.rs`, `play.rs`) |
| Impaginazione | `layout.rs`, `layout/` | blocchi, righe, float, flex, griglie (fino a 10.000 righe, come Firefox), tabelle, posizioni fisse e adesive, scorrimenti interni |
| Caratteri | `font/` | TrueType, CFF, WOFF2, assi variabili, legature, emoji a strati |
| Disegni e immagini | `svg/`, `image/`, `raster.rs`, crate `prisma` | SVG vettoriale, PNG, JPEG, GIF, WebP; video e audio ([video.md](video.md)) |
| JavaScript | `js/` | compilato in bytecode ed eseguito da una macchina a registri; raccolta della memoria a segni |
| Pagina viva | `host/` | l'aggancio fra JavaScript e documento: eventi, campi, rete, archivi, puntatore e tastiera, film |
| Browser | `browser.rs`, `sw.rs` | schede, cronologia, segnalibri, web app offline |
| Dati dei siti | `vault.rs`, `storage.rs`, `common.rs` | cookie, `localStorage`, `Cache`, service worker, IndexedDB, sul disco; quello che le schede di un sito si dividono |

## Come vive una pagina

Il documento è uno solo, dal caricamento alla chiusura: gli script lo cambiano, la pagina si ridispone solo se qualcosa è
cambiato, i clic arrivano al nodo vero. `Browser::tick(rete, ora)` fa un passo: una risposta della rete, gli script per
al massimo 12 ms, le animazioni, la pagina. `Browser::input(gesto, tasti)` porta mouse e tastiera con gli eventi che le
pagine si aspettano. In `host/` i file `.js` sono la parte dell'interfaccia scritta in JavaScript e nascosta alle pagine;
il resto è in Rust. Una pagina dietro lavora una volta al secondo; dopo 10 minuti si addormenta.

**Si prepara solo quello che serve.** Di uno script si legge e si controlla tutto il testo, ma una funzione diventa
bytecode alla prima chiamata, rileggendo il suo pezzo (`compile::later`). Di un foglio di stile si tiene il testo: ogni
regola è un intervallo, e selettori e dichiarazioni si preparano quando un elemento li tocca (`css/sheet.rs`). Misure su
YouTube: script da 10 MB, da 199 a 61 MB di picco; pagina ferma con 4 MB di stili, da 98 a 35 MB. Nei 160 MB del kernel
la prima pagina ora si apre viva.

**Nessuna pagina ferma il sistema.** Nel kernel una richiesta di memoria che non entra, la pila finita o un `panic`
fermano tutto, e la scrivania ha un filo solo. Il motore JavaScript non ha `unsafe`, e ogni fase ha due tetti:

- **Memoria.** Chi ospita dà il contatore dei byte liberi (`Interp::free`, il pezzo più lungo che resta); chi cresce con
  la pagina chiede **prima** se c'è posto (`mem.rs`: 16 MB restano sempre). Ciò che non ci sta fallisce da solo, con
  l'errore nella console. La pila è misurata (`set_stack`). Le foto grandi si leggono già rimpicciolite.
- **Lavoro.** Documento, stili e script bevono dallo stesso serbatoio di passi (`Document::toil`, `Interp::tick`);
  impaginazione, SVG e disegno (`Meter`) hanno il loro. Un compito oltre 10 secondi o 400 milioni di passi ferma la
  pagina, che resta a schermo; se ci ricasca i tetti si dimezzano. Chi impagina a lungo poi riposa altrettanto, e le
  altre finestre rispondono.
- **Filmati e suoni.** I contenitori e i codec di `prisma` chiedono la memoria di ogni pacchetto e di ogni fotogramma, anche
  se il flusso si dice più grande del contenitore; i pixel di un pacchetto hanno un tetto ([video.md](video.md)).

Regole per chi scrive nel motore: niente ciclo su lunghezze scelte dalla pagina senza `tick()` o `toil()`, niente lista
che cresce senza `more()`, `lim.add` o `room()`, niente ricorsione senza un fondo, niente ricerca lineare dentro un ciclo.

**I dati dei siti restano.** Ogni sito ha un archivio suo (`vault.rs`): chiavi in ordine, in memoria solo le chiavi e il
posto dei valori. Sul disco c'è un registro a cui si aggiunge in fondo, e i valori in pezzi da 1 MB; ogni blocco ha la
sua somma di controllo e un gruppo di modifiche vale solo se c'è tutto, quindi la corrente può andare via in ogni
momento. Si scrive ogni 2 secondi, solo ciò che è cambiato, e i pezzi vecchi si buttano strada facendo. Un sito può
avere un quarto dello spazio libero (al massimo 1 GB); metà del disco non si tocca mai. Chi ospita il motore dà un
`vault::Disk`: nel kernel è `~/Library/Web`, nella casa cifrata della persona (`kfs::siti`), e tutte le finestre del
Browser hanno gli stessi dati e gli stessi cookie. Senza disco, e nelle schede private, resta tutto in memoria.

**Le web app offline.** Un valore di JavaScript diventa byte e torna com'era (`js/clone.rs`): così passa da una pagina a un
service worker, da una scheda all'altra, sul disco. Di IndexedDB, `host/idb.js` ha le classi e l'ordine degli eventi,
`host/idb.rs` le chiavi (byte che in ordine alfabetico stanno nell'ordine della norma), gli indici e i dati nell'archivio
del sito. In `common.rs` transazioni, aperture e serrature stanno in fila per quello che toccano: quando una finisce, una
nota arriva solo alla pagina a cui tocca. Canali e avvisi di `localStorage` sono lettere in byte (`host/tabs.js`): una
pagina può averne da leggere 16 MB. Chi va nella cronologia ha 50 ms per finire quello che scriveva; se intanto gli
cambiano i dati sotto, tornando si riapre da capo. I service worker rispondono in un colpo solo: se la pagina sta scrivendo
sulla stessa base di dati, prima finisce lei (al massimo 2 secondi).

**Il disegno libero (`<canvas>`).** Un foglio è un blocco di pixel (`canvas.rs`) con lo stesso pittore di SVG: percorsi,
tratti, sfumature, motivi e caratteri passano da `svg/`, quindi una correzione vale per tutti e due. `host/canvas.rs` ha
lo stato e legge gli argomenti, `host/canvas.js` le classi intorno (`ImageData`, `ImageBitmap`, `OffscreenCanvas`).
Un'immagine di un altro sito si vede, ma chiude il foglio: da lì in poi nessuno script ne rilegge i pixel, a meno che quel
sito lo permetta (CORS). Ogni disegno ha un tetto di punti e di pixel. Curve e tratteggi seguono la direzione vera della
linea: misurati contro l'area esatta sbagliano meno di Chromium.

## Come si prova

- `cargo test` in `web/`, `apps/browser/`, `desk/`.
- **Linguaggio**: `web/examples/test262.rs` sulla suite ufficiale. 43.136 prove passate, 5 no; saltate quelle di ciò
  che non c'è (Temporal, memoria condivisa, `eval` in altri mondi…). Di `intl402` ne passano 703 su 1.091.
- **Web app offline**: `web/tests/offline.rs`. Contro Chromium: idb, idb-keyval, Dexie, localForage, PouchDB, e una web app
  intera con Preact, Dexie, MiniSearch e Workbox (installata, senza rete, riavviata, in due schede): stesse righe.
- **Pagine maligne**: `web/tests/limiti.rs`, 40 programmi e pagine e 4 filmati con la memoria e la pila del kernel (10 secondi).
- **Librerie vere**: 35 pacchetti npm (React, Vue, jQuery, D3, Lodash, Day.js…) danno gli stessi risultati di Node.
- **Pagine a confronto con Chromium**: stessa pagina, stessi gesti, console riga per riga (`web/examples/viva.rs`,
  `naviga.rs`); riquadro di ogni elemento e foto affiancate (`apps/browser/examples/foto.rs`, `SALVA=1`). A Chromium
  vanno dati gli stessi caratteri nostri, se no i testi vanno a capo altrove.
- **Nella scrivania**: `HAIKU_SITES="pypi.org nodejs.org/en" cargo run --release --example preview 1280 800 DIR siti`.
- **Nel kernel**: `x86/scripts/test-web.sh SITO`; i dati dei siti dopo un'interruzione di corrente, `x86/scripts/test-siti.sh` (1 minuto).

- **Come risponde Chromium**: `web/tests/come_chromium.rs` tiene domande e risposte vere (pagine vecchie, immagini
  mancanti, prima lettera…): chi cambia l'impaginazione se ne accorge subito.
- **Poca memoria**: la stessa pagina maligna con sempre meno byte liberi (una zavorra) trova chi chiede senza domandare prima.

Terza prova, 28/12: 43 siti fotografati accanto a Chromium, 25 circa uguali a occhio. Un nodo aggiunto solo per impaginare
(`::before`, il segno di un'immagine mancante, la prima lettera) sta in `css/made.rs` e sparisce a pagina fatta: gli
script non lo vedono mai. Riquadri diversi da Chromium a 1280×800: hex.pm 0 su 609, pypi.org 0 su 254, crates.io 1 su
666, pkg.go.dev 4 su 378, nodejs.org 21 su 1.091. YouTube si apre con barra, ricerca, menu e contenuto.

## Cosa manca, in ordine

1. **Risposte a pezzi**: oggi una risposta si usa quando è arrivata intera. Servono la pagina disegnata mentre scende,
   `EventSource`, i flussi veri di `fetch`; poi la cache sul disco. Uno script lungo va sospeso e ripreso, e una pagina
   grande va impaginata solo dove cambia (Wikipedia, 1,7 MB, si ridispone tutta a ogni script).
2. **Interfacce che le app usano**: Shadow DOM vero (oggi i figli stanno in chiaro), scegliere e copiare il testo della
   pagina col mouse, WebAssembly, WebSocket, `Worker`, `<iframe>`, AVIF, `contenteditable`, WebGL.
3. **Lingue**: differenze di `Intl` fuori dall'italiano e dall'inglese, testo da destra a sinistra, arabo, codifiche a
   più byte.
4. **Sicurezza**: ogni sito in un processo isolato, CSP, elenco dei suffissi pubblici, revoca dei certificati.
5. **Film**: comandi sopra il filmato, HLS e MediaSource.
6. **Il resto**: HTTP/3, `zstd`, multicolonna, `writing-mode`, animazioni SMIL, `feTurbulence`, WPT come suite.
