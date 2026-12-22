# Scrivania configurata (`desk/`, crate `haiku-desk`)

> L'ambiente grafico delineato con il configuratore (`design/configurator`), ora codice che gira
> nel kernel x86. Ogni valore non misurato su hardware reale è **da verificare**.

![Scrivania a 1920×1080](../design/screens/desk/desk_desktop_1920x1080.png)

## 1. Da dove viene

Le 104 risposte del configuratore (`design/configurator/defaults.json`) sono incorporate al
momento della compilazione (`desk/build.rs`) e diventano campi tipizzati in `config.rs`
(posizione del dock, pulsanti, raggio, ombre, orologio, Cmd+Tab, sfondo…). Il disegno legge
sempre dalla configurazione: cambiare una risposta e ricompilare cambia la scrivania, e le
Impostazioni ne modificano una parte a caldo e le ricordano nei tavoli della persona (righe `scelta`,
solo quelle diverse dai predefiniti). Il pannello «Avanzate» delle Impostazioni elenca tutte le 104 scelte.

## 1bis. Identità: il meglio di macOS, GNOME e KDE, con tante personalizzazioni

> **Superata il 12/12/2026:** la scrivania va rifatta secondo [carta-e-luce.md](carta-e-luce.md) (non una copia di macOS, piano in 8 fasi). Questa sezione descrive il codice di oggi.

Scelte dell'utente (1 dicembre 2026), riportate nel configuratore (`defaults.json`):

| Parte | Da | Come |
|---|---|---|
| Finestre | Carta e luce (fase 4) | Intestazione del sistema: linguetta di carta con glifo e titolo, ☰ e **sigillo** a destra (clic chiude, «Foglio chiuso · Annulla» per 8 s; tenuto premuto apre il menu della finestra), **angolo piegato** a sinistra (posa sull'Orizzonte); la barra degli strumenti dell'app sta sotto. Doppio clic sul titolo ingrandisce; schermo intero su un tavolo proprio. Gli altri stili (semafori, piatti, riquadro) restano a scelta |
| Tasto destro | Carta e luce (fase 5), Windows 11 | Subito al clic, come in Windows 11: in cima la fila di segni dei verbi comuni (Taglia, Copia, Incolla, Rinomina, Invia a, Cestino; nome e tasto al passaggio), sotto le parole con «Apri» in cima in grassetto e «Proprietà» in fondo, al massimo 12 voci (niente ventaglio, Ivan 14/12). Sigillo tenuto: menu del foglio. Tasto Menu o Maiusc+F10 sull'oggetto scelto, Alt+Spazio sul foglio; «Termina» in fondo al menu del foglio; Ctrl+Alt+Canc: schermata del sistema |
| Barra in alto | macOS + GNOME | Menu globale dell'app a sinistra (Mac); orologio al centro con notifiche e calendario (GNOME); a destra Spotlight e un'unica pillola di stato con impostazioni rapide (GNOME) |
| Dock | Orizzonte (Carta e luce), configurabile come KDE | Predefinito: **Orizzonte**, striscia di carta in basso con una linguetta per foglio aperto del tavolo, Indice e preferiti a sinistra, Cestino a destra (clic porta davanti o posa, clic destro menu della finestra). In Impostazioni → Orizzonte: posizione (Orizzonte, sinistra, basso, destra, pannello), staccato dai bordi, allineamento, dimensione, quanto ingrandire, nascondi (mai, sempre, evita le finestre, schermo intero), indicatore a punto o linea, finestre ridotte, cestino. Si riordina trascinando, si toglie trascinando fuori, «Mantieni nel Dock» dal clic destro |
| Scrivanie virtuali | Tavoli con nome (Carta e luce) | **Tavoli** con nome (Super+Tab, angolo in alto a sinistra): il nome del corrente sta nella barra alta, F2 o doppio clic sul nome lo rinomina; Super+Ctrl+←/→ cambia tavolo; nomi e fogli aperti tornano dopo lo spegnimento (`~/Library/Tables`, per utente, nella casa cifrata); scrivanie dinamiche (una vuota in fondo) a scelta; trascinamento delle finestre tra tavoli |
| File | KDE Dolphin 26 | Barra da bordo a bordo (indietro, avanti, viste, Dividi, percorso, Cerca, ☰); Luoghi a sezioni (Luoghi, Recenti, Cerca per tipo, Dispositivi, Etichette), Cartelle (F7), Informazioni (F11) con etichette, valutazione e commento, terminale (F4); viste Icone / Compatta / Dettagli ad albero / Colonne (Ctrl+1…4) ricordate per cartella, gruppi; schede (Ctrl+T, Ctrl+W, Ctrl+Maiusc+T); vista divisa (F3) con un percorso per riquadro, Maiusc+F5/F6 copia o sposta nell'altra vista; briciole con menu delle sottocartelle; menu al rilascio; Annulla e Ripeti a più livelli; rinomina multipla (F2, «#»); ricerca per nome o contenuto, da qui o ovunque, per tipo; nascosti (Ctrl+H, Alt+.); Invio apre |
| Cerca | macOS + KRunner | Super+Spazio: app, file, calcoli, **testo dentro i documenti** (con la riga trovata), metadati audio e **comandi** dell'app attiva e del sistema, anche per sinonimo (elenco dei verbi, `verbs.rs`), con tasto, menu e spiegazione; anteprima laterale del risultato |
| Indice | Carta e luce (Ivan 21/12/2026) | Super o il sigillo sull'Orizzonte: **pagina a tutto schermo** con la ricerca al centro, i recenti a sinistra, le app sugli scaffali in mezzo, «Nuovo» e «Luoghi» a destra; le isole restano. App in ordine libero, in cartelle e fissate trascinando; ogni gesto si annulla ([interfaccia-di-sistema.md](interfaccia-di-sistema.md) §14). **Indice piccolo** (XMB + Kickoff: categorie in fila, voci in colonna) sugli schermi sotto 1000×600, dal segno in alto o da `launcher_menu`. Sulla PSP occupa l'area di lavoro |
| Anteprima rapida | macOS | Spazio su un file (File o scrivania): pannello sopra le finestre, le frecce scorrono la selezione, Invio apre in Anteprima |
| Cattura | GNOME + Windows | Stamp: barra con schermo, finestra, zona e **registrazione dello schermo** (Spazio passa da zona a finestra; stop dal pulsante rosso nella barra); Maiusc+Stamp: subito tutto lo schermo; lampo, miniatura in basso a destra, file sulla scrivania |
| Scorciatoie | KDE, GNOME, Windows | Super è del sistema, Ctrl e i tasti F dell'app (14/12/2026); elenco in Impostazioni → Tasti |

Le Impostazioni sono come quelle di KDE (15/12/2026, [carta-e-luce.md](carta-e-luce.md) §6): Cerca e caselle,
Scelte rapide con le Atmosfere, «Evidenzia le modifiche», «Predefiniti»; niente più varianti «come macOS,
GNOME, KDE».

**Interfaccia ufficiale.** Questa interfaccia vettoriale è quella del sistema: niente più
anteprime dell'interfaccia GBA (240×160) né di quella classica a 4 colori. Le anteprime
partono da 480×272 e salgono a 1920×1080.

## 2. Cosa c'è (provato con test e anteprime sull'host, e in QEMU)

| Parte | Contenuto | File |
|---|---|---|
| Compositore | Buffer 32 bit, antialiasing ad area esatta, rettangoli arrotondati, ombre morbide, materiale sfocato, gradienti, immagini bilineari, testo TrueType (Inter, JetBrains Mono) con cache dei glifi, scala HiDPI | `paint.rs`, `raster.rs`, `text.rs` |
| Barra dei menu | Logo, app attiva in grassetto, menu dell'app (clic apre, il passaggio sfoglia), stato con testo, scrivanie, orologio | `desk.rs` |
| Dock | Orizzonte a linguette (`horizon_layout`, `paint_horizon`); a scelta fluttuante con ingrandimento, puntino per le app aperte, rimbalzo all'avvio, finestre ridotte, cestino, menu al clic destro | `desk.rs` |
| Finestre | Semafori a sinistra con simboli al passaggio, barra degli strumenti fusa nel titolo, ombre, ridimensionamento da tutti i bordi, zoom, schermo intero, tiling trascinando ai bordi, apertura dall'icona del dock, chiusura in scala, riduzione nel dock | `desk.rs` |
| Scrivanie virtuali | Super+Ctrl+←/→, scorrimento animato, Tavoli (Super+Tab) con miniature vere e trascinamento delle finestre tra tavoli | `desk.rs` |
| Overlay | Alt+Tab, Centro di controllo, centro notifiche con calendario, notifiche a comparsa, Indice con la ricerca (Super o Super+Spazio), schermata di blocco (Super+L) | `desk.rs`, `desk/giorno.rs`, `desk/blocco.rs`, `verbs.rs` |
| File | Dolphin: schede, vista divisa con due percorsi, pannelli Luoghi/Cartelle/Informazioni/Terminale, icone/compatta/dettagli/colonne, gruppi, miniature vere, valutazione e commento, ricerca con filtri, cestino con ripristino, menu al rilascio, annulla e ripeti, rinomina multipla, anteprima rapida | `apps/files.rs` |
| Foto | Libreria per mese, album, preferiti, video, zoom della griglia, visore con regolazioni (esposizione, saturazione, calore), rotazione, presentazione | `apps/photos.rs` |
| Musica | Brani, album, artisti, video; coda, casuale, ripeti, avanzamento trascinabile, volume, fotogrammi video | `apps/music.rs` |
| Anteprima | Immagini con zoom, rotazione e miniature della cartella; documenti come Okular (PDF, Carta, Word, ODT, testo, codice) a pagine con pannello Miniature/Sommario/Segnalibri (F7), Cerca, segnalibri, presentazione | `apps/preview.rs`, `apps/pagine.rs` |
| Posta | Come KMail: Cartelle locali, elenco a discussioni con da leggere e stella, messaggio sotto, risposta citata, Bozze, Cestino con annulla, Cerca; un foglio alla volta su telefono e PSP | `apps/mail.rs`, `apps/postacore` |
| Calendario | Come Merkuro: Mese, Settimana, Giorno, Agenda; mese piccolo e calendari colorati da nascondere; eventi con luogo, tutto il giorno, ripetizioni; cassetto dell'evento, Canc con annulla, Cerca; salva in iCalendar e importa i `.ics` | `apps/calendar.rs`, `apps/calendariocore` |
| Griglia | Come Calc: casella del nome e riga della formula, aree, maniglia di riempimento, Alt+= somma automatica, formule in italiano coi riferimenti colorati, Ordina, Cerca, Annulla, Somma/Media/Conteggio in fondo; salva da sola in `.csv`, esporta in `.xlsx` | `apps/griglia.rs` |
| Scena | Come Impress: pannello delle diapositive, diapositiva modificabile sul posto, Ctrl+M, Ctrl+Maiusc+frecce, Ordine diapositive, presentazione a tutto schermo (F5, Maiusc+F5, numero e Invio, B nero), Annulla; salva da sola in `.pptx` 16:9 Carta e luce, esporta in PDF | `apps/scena.rs` |
| Browser | Come GNOME Web e Falkon: barra degli indirizzi col sito in evidenza, lucchetto, stella e suggerimenti; schede = fogli del fascicolo; Panoramica dei siti; Trova; zoom che segue il testo del sistema; Segnalibri e Cronologia con filtro e «Annulla», salvati per persona (`Ctx::memo`); la pagina torna dopo il riavvio (`App::keep`) | `apps/web.rs` |
| Contatti | Come GNOME Contatti: elenco con iniziali colorate, Preferiti e lettere, si scrive e cerca; scheda con azienda, numeri, email, indirizzo, compleanno, sito e note; modifica con Annulla; salva in vCard, importa i `.vcf` ed esporta in Documenti; un foglio alla volta su telefono e PSP | `apps/contacts.rs`, `apps/contatticore` |
| Orologio | Come GNOME Orologi: Mondo con le città e l'ora legale di ognuna, Sveglie con giorni, nome e rimando, Cronometro coi giri, più Timer con durate pronte; quando suona prende la finestra; sveglie e timer avvisano anche a Orologio chiuso (li tiene il sistema) | `apps/clock.rs`, `apps/orologiocore` |
| Calcolatrice | Come GNOME Calcolatrice con la parte scientifica di KCalc: si scrive il conto intero col risultato in anteprima (precedenze, parentesi, %, ², ³, !, mod, π, `Ans`), cronologia da riprendere, memoria MC/MR/M+/M−, funzioni (sin, cos, tan, ln, log, √, xʸ, Inv, gradi o radianti), conversioni («5 km in mi»), Annulla/Ripeti; resta alla persona; Cerca fa gli stessi conti | `apps/calc.rs`, `apps/calcolatricecore` |
| Informazioni | Come GNOME Informazioni e il Centro informazioni di KDE: versione e build vere, processore (nome, core, livello x86-64, vettoriale, cache), memoria, schede grafiche, schermo e forma, kernel, copia in uso, lingua, da quanto è acceso; «Copia i dettagli» (Ctrl+C) li mette negli appunti, «Aggiornamenti…» apre Impostazioni › Sistema; la macchina la descrive il kernel (`sysinfo`) | `apps/about.rs`, `sysinfo.rs` |
| Caratteri | Come GNOME Caratteri e il Visualizzatore di font di KDE: i 7 caratteri veri del sistema (Inter, Atkinson Hyperlegible, Source Serif 4, JetBrains Mono, Courier Prime, Comic Neue, Caveat), ognuno scritto nel suo disegno; per ognuno una prova da scrivere (A−/A+ da 12 a 96 px), l'alfabeto, le misure, a che serve, che scritture contiene e la licenza; «Copia il nome» (Ctrl+C); a finestra stretta una barra con le frecce al posto dell'elenco | `apps/fonts_view.rs`, `text.rs` (`Face::Hyper`, `covers`) |
| Server | Come Cockpit, Synology e le Impostazioni di GNOME: Panoramica con indirizzi e memoria veri e da quanto è acceso, servizi con la scheda (porta cambiabile per SFTP e WebDAV, subito), condivisioni, utenti e gruppi; elimina con due pressioni; larga = barra + pagina, stretta = elenco poi pagina; frecce, Invio e Ctrl+N; copia l'indirizzo | `apps/server.rs`, `server/`, `x86/kernel/src/nasd.rs` |
| Strumenti | Come i Sensori di KDE e la Posizione di GNOME: una sola vista per la scrivania e l'app isolata, solo gli strumenti che la macchina ha (posizione, radio, bussola, dati mobili); senza nessuno lo dice e offre dati di prova col loro nome; linguette, «‹ nome ›» a finestra stretta, due colonne sulla PSP; frecce, Tab, Ctrl+1..4 | `apps/tools.rs`, `apps/strumenti` (`vista.rs`), `apps/strumenti-iso` |
| Dischi | Come GNOME Dischi e KDE Partition Manager: una finestra della scrivania sopra il modello `haiku-disks`; larga = isola dei dispositivi e pagina, stretta (PSP, telefono) = elenco poi pagina con «‹ Dischi»; mappa a segmenti, elenco, dettagli e coda «Applica (n)»; pagina del Pool (salute, dischi, volumi con protezione, sblocco); finestre di dialogo con le frecce ovunque; F9 barra, Ctrl+N, Canc, Ctrl+Z, Ctrl+Invio; i dischi veri li dà il kernel con `set_host` | `apps/dischi.rs`, `apps/disks` (`demo.rs`) |
| Studio | Editor di giochi (`studio/`), a schermo intero nel kernel (F6, `studiomode.rs`): largo = tre colonne (elenco, pagina, proprietà); stretto, sotto 64 unità (PSP, telefono) = un pannello alla volta con la riga dei tre pannelli in basso e «‹ scheda ›» in alto; Tab gira tra i pannelli, F10 apre i Suoni, L e R (console) le schede | `studio/src/ui.rs`, `studio/src/editor.rs`, `x86/kernel/src/studiomode.rs` |
| Altre | Terminale (ls, cd, cat, mkdir, mv, cp, rm, open…), Testo, Impostazioni | `apps/` |
| Kernel x86 | Con ≥ 512 MB di RAM: heap grande a 128 MB, input PS/2 completo (modificatori, tastiera italiana, rotella), ridisegno solo se la scena cambia, altrimenti si ricopia solo il puntatore | `x86/kernel/src/desk.rs`, `mem.rs` |

Albero dei file come macOS (Applicazioni, Libreria, Sistema, Utenti; nomi tecnici inglesi,
nomi tradotti, simboli sulle cartelle): `docs/system-tree.md`.

Risoluzione minima 480×272 (prima PSP), poi 1280×800 e 1920×1080; con schermi ≥ 2560 px la
scala è 2×. La disposizione segue la **forma** (`docs/forme.md`): scrivania, tablet, telefono, console
e terminale (la scrivania intera in caratteri, 80×24 celle, `desk/src/celle.rs`; senza schermo grafico il kernel la manda sulla seriale, `x86/scripts/test-terminale.sh`), scelta da larghezza e ingressi o forzata in Impostazioni › Schermo (o Scelte rapide). Anteprime: `design/screens/desk/*_480x272.png` e `*_1920x1080.png`; schermate reali
dal kernel in QEMU: `design/screens/desk/qemu_*.png`.

## 3. Comandi

```sh
cd desk && cargo test --release                                   # 20 test
cd desk && cargo run --release --example preview -- 1920 1080 /tmp/anteprime
cd x86 && bash scripts/build.sh && bash scripts/run-qemu.sh        # 512 MB: scrivania configurata
CLASSICA=1 bash scripts/run-qemu.sh                                # 128 MB: scrivania classica
python3 scripts/shots-desk.py /tmp/schermate                       # schermate via QMP
```

Tasti (14/12/2026, [carta-e-luce.md](carta-e-luce.md) §4): **Super** da solo apre l'Indice (poi si
scrive per cercare); Super+Spazio Cerca; Super+Tab Tavoli; Super+Ctrl+←/→ cambia tavolo; Alt+Tab
cambia finestra; Super+←/→/↑/↓ affianca, massimizza, riduce; Super+D scrivania; Super+L blocca;
Super+I Impostazioni; Stamp Cattura; Maiusc+F1 «Che cos'è?» (il clic dopo spiega l'elemento);
tasto Menu o Maiusc+F10 il menu dell'oggetto scelto; Alt da solo il ☰ del foglio davanti. Ctrl e i tasti F sono dell'app (F11 schermo
intero se l'app non lo usa; un'app spoglia, come Scena che presenta, a schermo intero prende tutto: niente
intestazione, riga in fondo, barra o dock, e la freccia sparisce coi tasti; Ctrl+W chiude, Ctrl+Q esce). Riga in fondo (File, Testo): i tasti dei
comandi usati dal menu, l'eco dell'ultimo per 3 s, lo stato dell'app. Il ☰ ha in cima i frequenti.
Il lavoro si salva da solo (fase 6): Testo, Documenti, Griglia e Scena scrivono il documento dopo 1,5 s di pausa, alla
chiusura e prima di spegnere o bloccare; i testi di Documenti vanno anche su disco. Non c'è «Salva»:
Ctrl+S e la chiusura **sigillano** una versione (fino a 8 per documento) e il clic sul **glifo**
dell'intestazione (o «Informazioni» nel menu del foglio) apre il foglietto con nome, posto, sigilli
(si torna a una versione e com'era resta sigillato) e permessi. Al centro dell'intestazione la **zona
libera**: fino a 3 verbi dell'app con segno e parola (Anteprima: ruota e zoom). Un foglio trascinato
sull'intestazione di un altro fa un **fascicolo**: una linguetta per foglio (6, poi «+N»), il clic porta
davanti quel foglio nella stessa cornice. Da tastiera: Alt+Spazio › «Unisci al foglio dietro» e
«Separa dal fascicolo».

## 4. Cosa manca (onestamente)

1. **Accelerazione grafica GPU: non c'è.** Il compositore è software. Ha già due ottimizzazioni
   (cache di sfondo, glifi, icone e miniature; il solo movimento del puntatore ricopia pochi
   pixel), ma un fotogramma completo a 1280×800 costa ~3 s in QEMU **senza KVM** (emulazione
   pura, virgola mobile software nel target `x86_64-unknown-none`). Sull'host lo stesso codice
   impiega 20–40 ms. Prossimi passi: zone sporche per finestra, SSE2 per riempimenti e
   composizione, poi virtio-gpu (vedi `graphics-acceleration.md`).
2. **Audio: nessun driver.** Il lettore gestisce coda, tempo e volume, ma il suono non esce.
3. **Immagini vere: niente decodificatori JPEG/PNG.** Foto, copertine e video sono generati.
   Il codice `inflate` esiste già (`web/`, `office/`): un lettore PNG è il passo naturale.
4. **Il file system della scrivania è in memoria**: le modifiche non sopravvivono al riavvio.
5. **Accesso**: la schermata di blocco chiede la password se impostata (Impostazioni → Persone); hash PBKDF2 in `/sistema/password`. In QEMU senza KVM la verifica (600.000 iterazioni) può durare decine di secondi: **da verificare**.
6. **Hardware reale**: provato solo in QEMU e sull'host.
