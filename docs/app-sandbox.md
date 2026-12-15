# App in sandbox con risorse dinamiche

La scelta tra esecuzione nativa e CPU ospite è documentata in [cpu-runtime.md](cpu-runtime.md).

> Stato: prototipo host (`mk/src/sandbox.rs`, 11 test in `mk/tests/sandbox.rs`, prova all'avvio in QEMU x86-64 e ARM64). Le quote vere le decide il registro del monolite (`mk/src/ledger.rs`); i test usano quello vero. Le ipotesi non verificate sono segnate **da verificare**.
> Livello 4 di [microkernel-layers.md](microkernel-layers.md).

## 1. L'idea

Ogni app crede di girare da sola su una macchina sua. Quella macchina è la sua quota: thread CPU, percentuale di GPU, RAM, VRAM.

- All'avvio riceve solo il **minimo** dichiarato nel manifest.
- Quando le serve potenza, **chiede** una quota totale. Il monolite concede tutto o una parte.
- Non supera mai il **tetto** del manifest, anche con la macchina libera.
- Quando è in attesa, il monolite si riprende la parte non fissa.
- Il sistema tiene sempre libera una **riserva** (5-10% di CPU, GPU, RAM, VRAM; almeno 1 thread). Nessuna app può prenderla.
- Una quota **fissa** (`pin`) resta all'app anche se vuota, pronta all'uso.

Esempio: un gioco parte con 1 thread e 5% di GPU, chiede 4 thread e 40% di GPU, li ottiene se ci sono, torna a 1 thread in pausa.

## 2. Due metà, per fiducia

| Metà | Dove gira | Cosa fa |
|---|---|---|
| `AppLayer` | dentro l'app | Vede la `Machine`, manda chiamate, legge risposte. **Non fidato.** |
| `Sandboxes` | nel monolite | Tiene permessi, tetto e quota di ogni app. Taglia ogni richiesta prima del registro. |
| `Quota` (ledger) | nel monolite | Concede le risorse vere e difende la riserva. Thread del monolite. |

Ogni controllo si fa nel monolite. Se l'app manomette il proprio layer, ottiene comunque solo ciò che le spetta.

## 3. Permessi

Insieme a bit di `haiku-caps`: `DISPLAY`, `INPUT`, `AUDIO`, `FS_READ`, `FS_WRITE`, `NET`, `SPAWN`, `BACKGROUND`.

- **Manifest nell'ELF**: l'app dichiara i permessi in una nota `Haiku` tipo 1 (un u32, `haiku_elfload::Image::caps_note`); senza nota non chiede niente.
- **Scelta dell'utente**: schermo e tastiera (`Caps::FREE`) sono liberi; gli altri la scrivania li chiede una volta all'apertura (Consenti / Non consentire) e li salva in `/Library/Permissions` (`desk/src/perms.rs`). L'app parte con chiesti ∩ concessi; se l'utente toglie un permesso mentre gira, il kernel lo revoca al fotogramma dopo (`user::iso_frame`).
- Fissati all'avvio dal manifest.
- **Revoca**: il monolite toglie un permesso (`revoke`). Non si riaggiungono.
- Le risorse seguono i permessi: senza `DISPLAY` niente GPU né VRAM. Revocando `DISPLAY`, GPU e VRAM tornano al sistema.
- Se il permesso tolto serve al minimo dell'app (es. un gioco che parte con GPU), l'app non può girare: viene chiusa e tutto torna al sistema.
- Un manifest che chiede GPU nel minimo senza `DISPLAY` viene rifiutato.
- Un'app parla solo col monolite: nessuna regola app → app né app → driver sul bus.

## 4. Contratto di traduzione

Messaggi da 12 byte (entrano nei 64 del bus), little-endian, senza puntatori. Il formato dei messaggi è indipendente dalla CPU; un binario nativo resta specifico per ISA. Il funzionamento dello stesso eseguibile su più ISA dipende da un motore ospite, non dal contratto dei messaggi.

| Byte 0 | Nome | Resto |
|---|---|---|
| `1` | `Want` | quota totale: thread u16, GPU % u8, RAM KB u32, VRAM KB u32 |
| `2` | `Idle` | — |
| `3` | `Exit` | — |
| `4` | `Draw` | x, y, w, h (u16): permesso `DISPLAY`, w e h tra 1 e 4096. Pixel (`w*h` byte, un indice di colore ciascuno) all'inizio della pagina dati: il monolite li copia nella finestra dell'app (`userland::Windows`, 64x32), fuori finestra `Denied` |
| `5` | `Read` | file u32, len u16: permesso `FS_READ`, len tra 1 e 4096 |
| `6` | `Send` | len u16: permesso `NET`, len tra 1 e 1500 |
| `7` | `Play` | ms u32: permesso `AUDIO`, ms tra 1 e 60000 |
| `8` | `Input` | nessun dato: permesso `INPUT`. Risposta `Key` (0x85, codice u32) col prossimo tasto della coda dell'app (`userland::KeyQueue`, 16 tasti), `Ok` se vuota |
| `9` | `Time` | nessun dato, nessun permesso. Risposta `Time` (0x86): ms dall'avvio u32, secondi del giorno (ora locale) u32, data (anno dal 2000, mese, giorno: 3 byte); il kernel aggiorna `Monolith::clock` |
| `10` | `Paint` | len u16: permesso `DISPLAY`, len tra 1 e 16384. Comandi di disegno all'inizio della pagina dati (rettangolo, testo, pulsante, colori del tema): la scrivania li disegna col suo tema e i suoi font (`desk/src/apps/iso.rs::paint_cmds`, formato lì). Colori 13 evidenziatore e 14 selezione, 15-18 fissi di Carta e luce (inchiostro, sigillo, sabbia, carta: uguali con ogni tema, per le iniziali dei Contatti); testo (comando 2) con stile 16 = con le grazie (titoli), e il testo dell'utente (stile 4) non si traduce nemmeno nel disegno; riga (comando 6) con stile: bit 0 spaziatura fissa, 1 grassetto battuto due volte (colonne dritte), 2 grassetto, 3 corsivo, 4 sottolineato, 5 con le grazie (titoli); il testo della riga è dell'utente e non si traduce mai. Scelta di Ivan (11/12/2026): le app di sistema fuori dal kernel disegnano così, non a pixel |
| `11` | `Declare` | len u16: permesso `DISPLAY`, len tra 1 e 4096. Menu del ☰ (voci con id, tasto mostrato, spenta/spuntata), separatori e stato della riga in fondo, come dati (`apps/kit.rs`: `menu`, `item`, `sep`, `status`, `declare`). Il sistema li disegna (Carta e luce); la voce scelta torna come tasto `KEY_MENU \| id`, Ctrl e tasti F arrivano con `KEY_CTRL`/`KEY_ALT` (`desk/src/apps/iso.rs::decl`). Record 5 = verbo dell'intestazione (id, stato, segno 0 Annulla, 1 Ripeti, 2 Cerca, 3 più, 4 indietro, 5 cestino, 6 stella, 7 avanti, 8 foglio, 9 orologio, 10 spunta, 11 matita); record 6 = l'app vuole misure, Maiusc, trascinamento e rotella (`KEY_SYS`: area `w<<12\|h`, carattere `SYS_FONT` con avanzamento di 64 «0», altezza riga, corpo e `SYS_CELLS` sul terminale; rotella `SYS_WHEEL`; `KEY_SHIFT` 1<<26; trascinare = `KEY_CLICK\|KEY_SHIFT`); record 7 = avviso a tempo (secondi di qui dal 2000 u32, n u8, testo «Titolo: corpo»): lo tiene la scrivania (`Req::Alarms`, righe `avviso` nei tavoli della persona) e lo mostra all'ora giusta anche ad app chiusa e dopo un riavvio, senza permesso `BACKGROUND` (Orologio: sveglie e timer). Gli id dichiarati passano per `APP_IDS` = 4000 nella scrivania, così non toccano gli id del sistema (prima la voce 1 del ☰ apriva Informazioni) |
| `12` | `File` | op u8, h u8, off u32, len u16 (≤ 4096), nessun permesso. Nome (n u8 + UTF-8) e dati all'inizio della pagina dati. `op` 1 legge da `off`, 2 scrive da `off` (0 = da capo), 0 prende la risposta (`Reply::Data`). La richiesta aspetta nel monolite (`Monolith::file_req`); il kernel la serve fra un turno e l'altro, fuori dalla trappola, e risponde col tasto `KEY_FILE \| n` (`0xFFFF` = errore). `h` 0 = cartella dell'app `/Library/Application Support/<app>/` (nomi senza `/` né punto iniziale); i file scelti dall'utente (`h` > 0) arrivano col passo dopo. Kit: `Cmds::file`, `file_wait` |
| `0x81` | `Granted` | quota ora in vigore (stesso formato) |
| `0x82` | `Denied` | motivo: `0` app sconosciuta, `1` messaggio non valido, `2` quota negata, `3` permesso mancante |
| `0x83` | `Ok` | chiamata di contenuto accettata, senza dati |
| `0x84` | `Data` | lettura riuscita: `n` u16 byte copiati dal monolite nella pagina dati dell'app, dall'inizio (4096 byte) |

`Want` è la quota totale desiderata, non un incremento: chiedere meno restringe.

## 5. Passi

1. `launch`: controlla id e manifest, apre solo il canale app ↔ monolite, chiede il minimo al registro.
2. `serve`: il monolite legge i messaggi, taglia a permessi e tetto, chiama il registro, risponde.
3. `poll`: l'app aggiorna la propria `Machine`.
4. `Exit`: tutto torna al sistema, l'id si libera.

## 5. bis Memoria su misura

Dal 14/12/2026 le misure di un'app vengono dal suo ELF (`userland::layout`): codice dall'inizio, dati dalla pagina dopo il codice (`apps/app.ld` con `ALIGN(0x1000)`), `.bss` compreso; poi uno stack per thread. Al massimo `MAX_CODE` = 256 pagine di codice (1 MB) e `MAX_SPACE` = 480 pagine in tutto (una tabella delle pagine, meno il margine dell'ASLR). `Space` porta `code` e `data`; le app di prova in assembly restano a `CODE_PAGES`/`DATA_PAGES`. x86-64: pagine dal heap del kernel, rifatte solo se la misura cambia (`user::alloc_pages`); ARM64 per ora dentro la statica di `PAGES` pagine per slot.

## 5a. ASLR e CFI

- Le app sono ELF **PIE** a base 0 (`apps/app.ld`, `apps/build.rs`). Il kernel sceglie una base casuale a ogni avvio (`paging::aslr_base` x86-64: 1 GB, 2 MB e pagina a caso nei 512 GB utente; `mmu::aslr_base` ARM64: 2 MB e pagina nella zona da 1 GB) e applica le rilocazioni `R_*_RELATIVE` (`haiku_elfload::Image::relocs`) solo nelle pagine dati: il codice resta immutabile. Le app di prova in assembly restano a `USER_BASE`.
- **CFI** ARM64: app compilate con BTI e PAC (`-Zbranch-protection=bti,pac-ret`); `mmu::cfi_init` su ogni core mette il bit GP sulle pagine di codice e una chiave IA (con `SCTLR.EnIA`), se la CPU li ha. Prova all'avvio: `[ok] CFI: BTI ...` / `PAC ...` con `-cpu max`; con Cortex-A72 restano NOP. x86-64: app con `endbr64` (`-Zcf-protection=branch`); accendere IBT (CR4.CET, `IA32_U_CET`) va provato su hardware vero.

## 5b. App in background

Scelta di Ivan (10/12/2026): un'app gira senza finestra in primo piano **solo con il permesso `BACKGROUND`** (`haiku-caps`, bit 7), che si può togliere. `Sandboxes::set_background` porta la quota al minimo e ce la tiene (anche `Want` resta al minimo) finché l'app non torna in primo piano; `may_run` è falso per un'app in background senza permesso, anche dopo una revoca: il kernel non le dà turni. Prova: `mk/tests/app_background.rs`. Manca: collegarlo alla scrivania (finestra ridotta o chiusa = background) e un interruttore nelle Impostazioni.

Scrivania (10/12/2026): finestra ridotta = app in background (`App::background`, `Hooks.frame(.., bg, ..)` → `set_background`); senza `BACKGROUND` il kernel non le dà turni finché non torna visibile. Interruttori per ogni permesso chiesto in Impostazioni → Privacy e permessi.

## 6. Cosa manca

- **Isolamento vero: fatto per un'app di prova su x86-64 (ring 3) e ARM64 (EL0).** Parte comune in `mk/src/userland.rs` (controllo puntatori, copia messaggi, sandbox, registro); per architettura solo pagine, ingresso/uscita e trappola (`x86/kernel/src/user.rs`, `arm64/src/user.rs`). L'app vede solo le sue pagine: codice in sola lettura, dati non eseguibili, kernel non accessibile. Unica porta verso il monolite: `int 0x80` / `svc #0` con puntatore al messaggio da 12 byte e alla risposta. Un guasto ferma solo l'app e le risorse tornano al sistema. Prova all'avvio con quattro app: chiede e riceve; legge il kernel (#PF / abort dati); usa un'istruzione privilegiata (#GP / istruzione non permessa); passa un puntatore del kernel (rifiutato). Ogni app ha ora il suo spazio di memoria (CR3 su x86-64 con `paging::app_space`, TTBR0 su ARM64 con `mmu::app_space`) e più thread: il principale chiede i thread, il monolite ne concede quanti ne entrano (riserva compresa), lo scheduler li mette sui core del dominio pesante e girano in parallelo in ring 3 / EL0 (QEMU, 4 core: 3 thread su 3 core su entrambe le architetture). Chiamate: `SYS_MSG` (messaggio alla sandbox) e `SYS_THREAD_END` (rax su x86-64, x8 su ARM64). Prelazione (x86-64, core 0): il timer APIC interrompe l'app in ring 3 (`user_preempt`), il contesto si salva per (app, thread) e `run_slice` la riprende al turno dopo (`user_resume`); prova: due app infinite a turni, 20 turni. Stessa cosa su ARM64 (core 0): IRQ da EL0 al vettore 0x480 (`el0_irq` → `user_irq`), ripresa con `user_resume`. Prelazione sui core secondari su x86-64: thread del monolite (#500). **App da file ELF**: `apps/ciao` è la prima app fuori dal kernel, un solo sorgente Rust compilato da `apps/build.sh` in ELF64 per x86-64 e AArch64 (`apps/bin/`); `Space::load_elf` (`haiku-elfload::parse64`) mette il codice nella pagina in sola lettura e i dati in quella non eseguibile, e rifiuta segmenti scrivibili nel codice, eseguibili nei dati o fuori pagina. `apps/ciao` disegna anche la sua finestra ("CIAO" col bordo) con `Draw`; il kernel la stampa sul seriale. **Sicurezza** (controllo del 02/12): ogni ingresso in EL0 / ring 3 parte coi registri generali e vettoriali a zero; la prelazione salva anche i vettoriali (q0-q31, FPCR, FPSR su ARM64; x87/SSE/AVX con `xsave` su x86-64) e il kernel riparte dal suo stato FPU; un guasto o un'uscita chiudono l'app intera, gli altri thread si fermano alla prossima trappola o tick e lo slot si riusa solo a zero thread vivi (`userland::Life`); il timer interrompe le app su tutti i core (ARM64 compreso). Prova: `[ok] app sicure in ring 3` / `in EL0`. **Prima app isolata nella scrivania** (x86-64): `apps/punto` (punto mosso dalle frecce, le lettere cambiano colore) si apre come app "Punto"; la finestra `desk/src/apps/iso.rs` riceve i pixel e manda i tasti tramite ganci del kernel (`user::iso_frame`: un turno di `run_slice` sul core 0 a ogni fotogramma, slot 3; `user::iso_key` → `Monolith::keys`). Chiudere la finestra chiude l'app (`Drop` di `Iso` → `user::iso_close`, quote e slot al sistema); `Idle` sul core 0 chiude il turno al tick dopo (≤ 1 ms invece di 5). **App più grandi** (10/12/2026): 16 KB di codice (`CODE_PAGES` = 4) e 64 KB di dati contigui (`DATA_PAGES` = 16), dati a `base + 0x4000`; `Space::bytes` accetta accessi su più pagine dentro una sola zona (codice, dati o uno stack). Finestre fino a 160x240 (`WIN_W`/`WIN_H`); la scrivania conosce più programmi isolati (`iso::PROGS`, `user::ISO_PROGS`: slot ed ELF per programma). **Calcolatrice fuori dal kernel** (10/12/2026): `apps/calc` (virgola fissa a 4 decimali, tasti e clic con `Input`, `KEY_CLICK | x << 12 | y`) sostituisce la Calcolatrice interna quando il kernel ha collegato le app isolate (`iso::ready()`); sull'host resta quella interna. **Orologio fuori dal kernel** (11/12/2026): `apps/calendario` (mese, oggi, promemoria in memoria come nella scrivania), `apps/dizionario` (dati in `desk/src/apps/dict.txt`, nelle pagine dati: il codice resta sotto i 16 KB), `apps/orologio` (ora con `Time`, cronometro, timer; disegno con `Paint`; parte comune `apps/kit.rs`, `Cmds`) sostituisce l'Orologio interno; ogni finestra isolata prende uno slot libero all'apertura (fino a 4 app insieme). Il timer scaduto lampeggia nella finestra: la notifica di sistema non c'è ancora. **Contatti fuori dal kernel** (14/12/2026): `apps/contatti` usa la stessa rubrica del telefono (`haiku-phonecore`, `alloc` con `apps/heap.rs`: 128 KB nelle pagine dati con `haiku_memcore::heap`), salva in `rubrica` nella sua cartella e tiene i tasti arrivati mentre aspetta il disco (`kit::next_key`). **Posta fuori dal kernel** (14/12/2026): `apps/posta` (Arrivo, In uscita salvata nella cartella dell'app, scrittura con Ctrl+Invio); il testo lungo lo va a capo la scrivania (comando 5 `para`: x, y, w, h, size, col, n u16, testo; stile 4 del testo = non tradurre, per i contenuti dell'utente). **Telefono fuori dal kernel** (14/12/2026): `apps/telefono` (tastierino, chiamata, Messaggi; `haiku-phonecore` col modem finto, interrogato quando non ci sono tasti). **Strumenti fuori dal kernel** (14/12/2026): `apps/strumenti-iso` (posizione, radio, bussola, rete con `haiku-strumenti`; senza sensori i messaggi d'attesa, i driver arriveranno con chiamate apposite; Ctrl+1..4 o Tab per le pagine). **Testo fuori dal kernel e file dati dall'utente** (14/12/2026): `apps/testo` (righe, cursore col comando 6 `caret_line`, spaziatura fissa, salva da sola 0,8 s dopo l'ultima modifica). Vede solo il file che l'utente le dà (Apri con: la scrivania lo annuncia col tasto `KEY_OPEN | h`) o quello che crea in Documenti (`File` op 5, «Senza titolo.txt»). Le richieste con `h` > 0 (e op 3, 5) il kernel le passa alla scrivania (`user::iso_req`, `iso_answer`), che le serve sul suo albero dei file (`Iso::serve`) e salva su disco i .txt di Documenti come Testo interno. Tasti in più: Home, Fine, Canc (`KEY_UP + 6..8`). Le app isolate hanno una sola finestra; riaprirle con un file glielo passa (`App::give`) (`desk.rs::single`). Su ARM64 le app con `alloc` si compilano con `-Zbuild-std=core,alloc` (serve `rust-src`). **Testo come Kate** (14/12/2026): un solo cuore `apps/testocore` (`haiku-testo`, `no_std` + `alloc`) per l'app isolata e per il Testo interno della scrivania (`desk/src/apps/editor.rs`, ora solo involucro): annulla a gruppi, cerca e sostituisci, vai alla riga, colori del codice, a capo automatico, commenti; disegna con `Paint` e dichiara con `Declare`. Heap da 1 MB con la funzione `heap-big` di `apps/heap.rs` (le altre app restano a 128 KB). Le misure del carattere la scrivania le prende da `Fonts::width` e non dal pittore, che durante l'animazione d'apertura è rimpicciolito. **Documenti come Writer** (14/12/2026): cuore `apps/cartacore` (`haiku-carta`) sopra quello di Testo (`haiku_testo::Side`: gli stili seguono ogni modifica, annulla compreso); per ora solo nella scrivania (`desk/src/apps/documents.rs`, involucro); le larghezze delle lettere (a 64 punti, carattere dell'interfaccia e titoli) la scrivania le misura una volta con `Fonts::adv64`, senza disegnarle. **Posta come KMail** (14/12/2026): cuore `apps/postacore` (`haiku-posta`, sopra `haiku-testo` per le misure) per l'app isolata e per la Posta della scrivania (`desk/src/apps/mail.rs`, involucro); l'app salva tutto in `posta` nella sua cartella, a pezzi da 4 KB. Protocollo: stile 8 del testo = taglia coi puntini alla larghezza w; nel comando 5 le righe che cominciano con `>` sono più tenui; segni dei verbi da 0 a 8 (3 più, 4 indietro, 5 cestino, 6 stella, 7 avanti, 8 foglio). **Calendario come Merkuro** (14/12/2026): cuore `apps/calendariocore` (`haiku-calendario`, sopra `haiku-testo` per le misure) per l'app isolata e per il Calendario della scrivania (`desk/src/apps/calendar.rs`, involucro); l'app salva `calendario.ics` nella sua cartella e importa il `.ics` che le dà l'utente (`KEY_OPEN`), restando «Calendario» (il titolo non prende il nome del file); senza tasti rilegge l'ora e ridisegna solo al cambio del minuto. Heap da 1 MB (`heap-big`). Segni dei verbi 9 orologio e 10 spunta. Super non arriva mai alle app a comandi (`iso::code`). Mancano: finestra su ARM64; altre app di sistema fuori dal kernel. **da verificare**.
- **Applicazione nel kernel.** Lo scheduler (`sched/`) deve rispettare i thread concessi; la memoria deve fermarsi alla RAM concessa. **da verificare**.
- **GPU %.** Serve un modo per dividere i core GPU per app (code o fette di tempo). **da verificare** su virtio-gpu e hardware vero.
- **Riserva del 90%.** La decide il monolite (`ledger`), non la sandbox: la sandbox taglia solo a permessi e tetto.
- **Chi chiede.** Oggi l'app chiede da sola. Ipotesi: il monolite misura il carico e propone. **da verificare**.
- **Prova in QEMU.** Righe `[ok] sandbox app`, `[ok] app in ring 3` e `[ok] app a piu' thread in ring 3`, `[ok] app da file ELF in ring 3` (x86-64), `[ok] app in EL0` e `[ok] app a piu' thread in EL0`, `[ok] prelazione in EL0`, `[ok] app da file ELF in EL0` (ARM64) in `test-qemu.sh`.
