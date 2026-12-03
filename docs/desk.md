# Scrivania configurata (`desk/`, crate `haiku-desk`)

> L'ambiente grafico delineato con il configuratore (`design/configurator`), ora codice che gira
> nel kernel x86. Ogni valore non misurato su hardware reale è **da verificare**.

![Scrivania a 1920×1080](../design/screens/desk/desk_desktop_1920x1080.png)

## 1. Da dove viene

Le 104 risposte del configuratore (`design/configurator/defaults.json`) sono incorporate al
momento della compilazione (`desk/build.rs`) e diventano campi tipizzati in `config.rs`
(posizione del dock, pulsanti, raggio, ombre, orologio, Cmd+Tab, sfondo…). Il disegno legge
sempre dalla configurazione: cambiare una risposta e ricompilare cambia la scrivania, e le
Impostazioni ne modificano una parte a caldo. Il pannello «Configuratore» delle Impostazioni
elenca tutte le 104 scelte.

## 1bis. Identità: il meglio di macOS, GNOME e KDE, con tante personalizzazioni

Scelte dell'utente (1 dicembre 2026), riportate nel configuratore (`defaults.json`):

| Parte | Da | Come |
|---|---|---|
| Finestre | macOS | Semafori a sinistra, barra degli strumenti fusa nel titolo, schermo intero su una scrivania propria |
| Barra in alto | macOS + GNOME | Menu globale dell'app a sinistra (Mac); orologio al centro con notifiche e calendario (GNOME); a destra Spotlight e un'unica pillola di stato con impostazioni rapide (GNOME) |
| Dock | macOS, configurabile come KDE | Fluttuante con ingrandimento e rimbalzo; in Impostazioni → Dock: posizione (sinistra, basso, destra, pannello), staccato dai bordi, allineamento, dimensione, quanto ingrandire, nascondi (mai, sempre, evita le finestre, schermo intero), indicatore a punto o linea, finestre ridotte, cestino. Si riordina trascinando, si toglie trascinando fuori, «Mantieni nel Dock» dal clic destro |
| Scrivanie virtuali | macOS + GNOME | Mission Control (Ctrl+↑, F3, tasto Super, angolo in alto a sinistra) con ricerca; scrivanie dinamiche (sempre una vuota in fondo); Ctrl+↓ finestre dell'app; trascinamento delle finestre tra scrivanie |
| File | KDE Dolphin + Finder | Barra del percorso a briciole modificabile (Cmd+L), Su, vista Icone / Compatta / Dettagli ad albero / Colonne / Galleria, schede, vista divisa, filtro (Ctrl+I), terminale integrato (F4), pannello informazioni, spazio libero; tasti del Finder (Invio rinomina, Cmd+↓ apre, Cmd+Maiusc+D/H/O/A/G…) |
| Spotlight | macOS | Cmd+Spazio: app, file, calcoli e **testo dentro i documenti** (con la riga trovata) e metadati audio; anteprima laterale del risultato |
| Launchpad | macOS | Griglia con ricerca; **cartelle**: trascina un'app su un'altra (o il pulsante cartella), si aprono, si rinominano, si svuotano trascinando fuori |
| Anteprima rapida | macOS | Spazio su un file (File o scrivania): pannello sopra le finestre, le frecce scorrono la selezione, Invio apre in Anteprima |
| Istantanee | macOS | Cmd+Maiusc+3 schermo intero, Cmd+Maiusc+4 selezione (Spazio: finestra), Cmd+Maiusc+5 barra con cattura e **registrazione dello schermo** (stop dal pulsante rosso nella barra); lampo, miniatura in basso a destra, file sulla scrivania |
| Scorciatoie | macOS | Tutte quelle del Mac, elencate in Impostazioni → Tastiera e scorciatoie. Cmd è il tasto Super (anche Ctrl) |

Le Impostazioni → Aspetto → «Disposizione» offrono anche le varianti «come macOS», «come GNOME»
e «come KDE».

**Interfaccia ufficiale.** Questa interfaccia vettoriale è quella del sistema: niente più
anteprime dell'interfaccia GBA (240×160) né di quella classica a 4 colori. Le anteprime
partono da 480×272 e salgono a 1920×1080.

## 2. Cosa c'è (provato con test e anteprime sull'host, e in QEMU)

| Parte | Contenuto | File |
|---|---|---|
| Compositore | Buffer 32 bit, antialiasing ad area esatta, rettangoli arrotondati, ombre morbide, materiale sfocato, gradienti, immagini bilineari, testo TrueType (Inter, JetBrains Mono, Source Serif 4) con cache dei glifi, scala HiDPI | `paint.rs`, `raster.rs`, `text.rs` |
| Barra dei menu | Logo, app attiva in grassetto, menu dell'app (clic apre, il passaggio sfoglia), stato con testo, scrivanie, orologio | `desk.rs` |
| Dock | Fluttuante, ingrandimento graduale, puntino per le app aperte, rimbalzo all'avvio, finestre ridotte, cestino, menu al clic destro | `desk.rs` |
| Finestre | Semafori a sinistra con simboli al passaggio, barra degli strumenti fusa nel titolo, ombre, ridimensionamento da tutti i bordi, zoom, schermo intero, tiling trascinando ai bordi, apertura dall'icona del dock, chiusura in scala, riduzione nel dock | `desk.rs` |
| Scrivanie virtuali | Ctrl+←/→, Ctrl+1…9, scorrimento animato, Mission Control con miniature vere e trascinamento delle finestre tra scrivanie | `desk.rs` |
| Overlay | Spotlight (Cmd+Spazio: app, file, calcoli), Cmd+Tab, Centro di controllo, centro notifiche con calendario, notifiche a comparsa, Applicazioni (F4), schermata di blocco | `desk.rs` |
| File | Schede, vista divisa, icone/elenco/colonne/galleria, miniature vere, pannello informazioni, etichette, ricerca, cestino con ripristino, trascinamento, selezione a riquadro, copia/taglia/incolla, rinomina in linea, anteprima rapida | `apps/files.rs` |
| Kairos (album foto) | Libreria per anni, mesi, giorni e tutte; Ricordi in film con musica; Persone e animali, Luoghi su mappa dal GPS EXIF, album e album smart, ricerca per categorie; visore con info EXIF e istogramma, ritocchi non distruttivi e 11 filtri; eliminati di recente (30 giorni); «Modifica in Lumen» (Cmd E); libreria in `/Sistema/kairos.libreria` | `apps/photos.rs` |
| Lumen | Sviluppo fotografico non distruttivo (`.<nome>.lumen` accanto alla foto): base, presenza, bilanciamento con contagocce, curve, mixer colore, viraggio, dettaglio, effetti, bianco e nero; ritaglio e raddrizza; 14 preset; versioni, istantanee e cronologia; libreria, lente, prima/dopo; esportazione JPEG/PNG | `apps/lumen.rs` |
| Musica | Libreria (recenti, artisti, album, brani, video, generi, compositori), playlist e playlist smart, coda modificabile, senza pause e dissolvenza incrociata, Sound Check, EQ a 10 bande, velocità, A-B, timer; MP3/FLAC/WAV/AIFF/Ogg a flusso; video MKV/WebM/MP4/AVI (VP8, MJPEG, HKV) con sottotitoli SRT; conversione | `apps/music.rs` |
| Diapason | Studio alla GarageBand: tracce MIDI, audio e batterista, rullo di pianoforte, editor d'onda, Smart Drummer, 60 loop, 30 suoni, Smart Controls, EQ, effetti e Amp Designer, automazione, mixer, master, tastiera e digitazione musicale; esporta WAV/FLAC/AIFF | `apps/diapason.rs` |
| Moviola | Montaggio alla iMovie: progetti e trailer (6 modelli), browser dei media, trama magnetica, clip collegate (PiP, schermo diviso, chiave verde/blu), 7 transizioni, titoli animati, velocità, colore e filtri, musica con abbassamento; esporta HKV in MKV/MP4 | `apps/moviola.rs` |
| Biblioteca | Lettore alla Libri del Mac: Markdown, EPUB e PDF (testo); home, libreria e raccolte (anche i manuali di HaikuOS), due pagine affiancate, pagina arricciata, temi, indice, segnalibri, sottolineature con note, ricerca | `apps/biblioteca.rs` |
| Uscita audio | Unica implementazione di `suite::audio::Sink` (stereo i16, ≤ 1 s): la usano Musica e Diapason, il kernel la svuota sull'AC'97 | `audio.rs` |
| Anteprima | Immagini, testi e codice; zoom, trascinamento, rotazione, miniature della cartella | `apps/preview.rs` |
| Altre | Terminale (ls, cd, cat, mkdir, mv, cp, rm, open…), Testo, Calcolatrice, Impostazioni, Informazioni | `apps/` |
| Kernel x86 | Con ≥ 512 MB di RAM: heap grande a 128 MB, input PS/2 completo (modificatori, tastiera italiana, rotella), ridisegno solo se la scena cambia, altrimenti si ricopia solo il puntatore | `x86/kernel/src/desk.rs`, `mem.rs` |

Manuali delle app della suite (Kairos, Lumen, Diapason, Moviola, Biblioteca, Musica, server MCP,
primi passi, prisma), leggibili anche in Biblioteca nella raccolta «Manuali di HaikuOS». Anteprime
di ogni vista: `cd desk && cargo run --release --example preview 1280 800 <dir> <scena>`.
Indice dei manuali: [`manuali/`](manuali/README.md).

Risoluzione minima 480×272 (prima PSP), poi 1280×800 e 1920×1080; con schermi ≥ 2560 px la
scala è 2×. Anteprime: `design/screens/desk/*_480x272.png` e `*_1920x1080.png`; schermate reali
dal kernel in QEMU: `design/screens/desk/qemu_*.png`.

## 3. Comandi

```sh
cd desk && cargo test --release                                   # 60 test
cd desk && cargo run --release --example preview -- 1920 1080 /tmp/anteprime
cd x86 && bash scripts/build.sh && bash scripts/run-qemu.sh        # 512 MB: scrivania configurata
CLASSICA=1 bash scripts/run-qemu.sh                                # 128 MB: scrivania classica
python3 scripts/shots-desk.py /tmp/schermate                       # schermate via QMP
```

Tasti: **Super** da solo apre le Attività (poi si scrive per cercare); Alt+Tab o Super+Tab
cambia finestra; Alt+Spazio o Super+Spazio cerca; F3 panoramica; Ctrl+frecce scrivanie;
Super+W chiude, Super+M riduce, Ctrl+Super+Q blocca. Ctrl funziona come Super nelle scorciatoie.

## 4. Cosa manca (onestamente)

1. **Accelerazione grafica GPU: non c'è.** Il compositore è software. Ha già due ottimizzazioni
   (cache di sfondo, glifi, icone e miniature; il solo movimento del puntatore ricopia pochi
   pixel), ma un fotogramma completo a 1280×800 costa ~3 s in QEMU **senza KVM** (emulazione
   pura, virgola mobile software nel target `x86_64-unknown-none`). Sull'host lo stesso codice
   impiega 20–40 ms. Prossimi passi: zone sporche per finestra, SSE2 per riempimenti e
   composizione, poi virtio-gpu (vedi `graphics-acceleration.md`).
2. **Audio: solo AC'97, non provato in QEMU.** Il kernel collega la scheda all'uscita della scrivania (`Desk::attach_audio`, `audio_fill`); sull'host i test verificano che il suono arrivi. MP3/Ogg non si decodificano.
3. **Immagini vere: solo i file `Kind::Blob`.** prisma decodifica PNG, JPEG e gli altri formati; foto, copertine e video d'esempio restano generati.
4. **Il file system della scrivania è in memoria**: le modifiche non sopravvivono al riavvio.
5. **Accesso**: la schermata di blocco chiede la password se impostata (Impostazioni → Password e sicurezza); hash PBKDF2 in `/sistema/password`. In QEMU senza KVM la verifica (600.000 iterazioni) può durare decine di secondi: **da verificare**.
6. **Hardware reale**: provato solo in QEMU e sull'host.
