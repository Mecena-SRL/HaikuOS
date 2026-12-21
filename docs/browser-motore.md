# Browser: il motore (piano)


Decisione di Ivan (20/12/2026): **due livelli, tutto in Rust**. Il motore è nostro (`web/`); da Servo si prende ciò che serve, riscritto o portato in Rust `no_std`+`alloc` dove entra nel kernel. Niente plugin, niente motori C/C++ nel sistema. Stato di partenza: [browser-roadmap.md](browser-roadmap.md) (`web/`, 5300 righe, senza JavaScript).

## 1. Che cosa sono i tre motori

| Motore | Chi | JavaScript | Note |
|---|---|---|---|
| Gecko | Firefox | SpiderMonkey (C++) | Da lui nascono Stylo (stili) e WebRender (disegno su GPU), oggi dentro Servo. |
| WebKit | Safari | JavaScriptCore | Piccolo e parco di memoria; usato su dispositivi embedded (WPE). |
| Blink | Chrome, Edge, Brave | V8 | Fork di WebKit (2013), il più diffuso; ~30M righe, pretende un Linux completo. |

Nuovi: **Servo** (Rust, a pezzi staccabili, MPL-2.0) e **Ladybird** (da zero, in C++, incompleto dopo 5 anni). Tutti si misurano con la stessa suite pubblica, **Web Platform Tests (WPT)**: è il nostro metro, senza copiare codice.

Plugin (Flash, applet Java, Silverlight): tolti dai browser tra 2010 e 2017, sostituiti da HTML5 (video, audio, canvas). **Il nostro non li avrà mai.**

## 2. Due livelli

1. **Leggero (c'è già, cresce):** `web/` con HTML, CSS, layout, https, Lettura, adblock. Senza JavaScript o con JS minimo. Gira su tutto, anche tasti 240×320. È anche il livello più sicuro.
2. **Completo:** gli stessi crate + interprete JavaScript + Web API. Per siti pesanti e app web. Stesso codice, funzioni in più: non un secondo motore.

La forma (tasti, telefono, tablet, scrivania) sceglie il livello di partenza; ogni sito può essere alzato o abbassato a mano.

## 3. Che cosa si prende da Servo (riscritto/portato)

| Pezzo di Servo | Serve per | Passo |
|---|---|---|
| `cssparser`, `selectors` (idee e vettori di prova) | parser e selettori CSS completi | 1 |
| Stylo (calcolo stili in parallelo) | cascata, `@media`, `:has()`, variabili | 2 |
| Layout 2020 (blocchi, flex, grid, tabelle) | grid vera, float, sticky, z-index | 2 |
| WebRender (disegno a display list) | accelerazione GPU, scorrimento fluido | 4 |
| `html5ever` (vettori) | già coperti dal nostro tree builder | fatto |
| `rust-url`, `hyper` (idee) | URL, HTTP/2 | 3 |
| `script`/DOM (idee) | DOM, eventi, form | 5 |

Regola: si copia l'**architettura e i test**, non si porta tutto il peso di `std`, thread e GPU. Dove la licenza (MPL-2.0) permette di riusare un file, si tiene l'intestazione.

## 4. JavaScript

Servo usa SpiderMonkey (C++): **escluso**. Percorso: interprete in Rust, a bytecode, **senza JIT**, con garbage collector nostro e limite di memoria per scheda. Si parte da un motore Rust esistente (tipo Boa, MIT/Unlicense) come base di prova e lo si misura con test262; si decide il rifacimento dopo la prova, non prima. JIT: solo come opzione per sito, più avanti, in un processo a parte. Spiegazione: il JIT scrive codice macchina a runtime ed è la prima fonte di falle dei browser (Apple lo spegne nella «modalità di blocco»).

## 5. Sicurezza e prestazioni, a strati

1. Rust: niente errori di memoria. `unsafe` solo in moduli piccoli e rivisti.
2. **Un processo per sito** (cuscinetto, [process-cushion.md](process-cushion.md)) con **quote del monolite** ([monolith-resources.md](monolith-resources.md)): tetto di CPU, memoria, rete per scheda.
3. Permessi (posizione, microfono, fotocamera, notifiche) sempre chiesti, mai ereditati; foglio di Protezione.
4. **Adblock prima della richiesta** (liste EasyList/uBO più regole nostre): meno codice scaricato, quindi pagine più veloci. Blocco di traccianti, cookie di terze parti cancellati con la scheda.
5. JavaScript spegnibile per sito; niente plugin; niente JIT di default.
6. Contenuto misto bloccato, HSTS, avviso su http, archivio CA di sistema.
7. **VPN per scheda:** ogni scheda può uscire da un tunnel WireGuard suo (il crate `wg/` c'è già, sans-io); la riga del sito dice quale. Scheda «Privata»: niente cronologia, niente cookie.

## 6. Capacità del Browser

- **Accelerazione hardware:** il disegno passa da una display list; oggi la riempie la CPU, quando c'è il driver grafico (`graphics-acceleration.md`) la riempie la GPU senza cambiare il browser.
- **Lettura** (solo testo, stile Safari), **Trova**, **Protezione**, **schede a tessere**, **pannello Segnalibri/Cronologia/Scaricati**: tavole in `design/screens/browser-app/` (#732).
- Stesse funzioni su tasti, telefono, tablet, scrivania; cambia solo la forma ([forme](forme.md)).

## 7. Ordine di lavoro

| # | Passo | Prova di arrivo |
|---|---|---|
| 1 | CSS completo (parser, `@media`, variabili) e immagini JPEG/GIF/SVG | WPT CSS selezionati; Acid2 |
| 2 | Layout: grid, float, sticky, z-index, tabelle | pagine reali statiche corrette |
| 3 | Rete: DNS/HTTPS del kernel, HTTP/2, cache, cookie con `SameSite`, HSTS | sito https vero in QEMU |
| 4 | Disegno a display list (`DisplayList`), poi GPU | scorrimento a 60 fps sul profilo PSP |
| 5 | Interprete JavaScript + DOM + eventi + form | test262 base; siti con poco JS |
| 6 | Adblock a liste, Protezione, VPN per scheda, processo per sito | prove in QEMU |
| 7 | Browser vero nelle forme (tavole #732): Lettura, schede, pannello | anteprime del sistema |

Prima di ogni passo: misura di memoria e tempo sul profilo PSP (come in [render-cache](render-cache.md)); fuzzing di tokenizer, URL e inflate.

## 8. Rischi onesti

- Un motore completo come Firefox non lo raggiungiamo presto: il traguardo reale è «i siti comuni leggibili e sicuri», poi cresce.
- JavaScript è il pezzo più grosso e più lungo (§4); finché manca, il livello leggero mostra la pagina senza script.
- Servo non è completo e cambia: si porta per pezzi, con i nostri test, non lo si segue riga per riga.
