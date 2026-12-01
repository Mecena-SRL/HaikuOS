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

## 1bis. Identità: il meglio di macOS, GNOME e KDE

La prima versione seguiva troppo da vicino macOS. Le risposte del configuratore sono state
riviste (32 domande) per prendere da ciascun sistema ciò che fa meglio:

| Da | Cosa | Domande |
|---|---|---|
| GNOME | Barra in alto scura: «Attività» con le scrivanie a puntini, orologio al centro con notifiche e calendario, un'unica pillola di stato con impostazioni rapide (cursori, interruttori a pillola) | q028, q029, q039, q042 |
| GNOME | Attività col tasto Super da solo: panoramica di finestre e scrivanie, si scrive subito per cercare | q043, q044, q045 |
| GNOME | Barra del titolo con titolo centrato e menu dell'app nel pulsante ☰ (niente barra dei menu globale) | q001, q004, q027 |
| KDE | Pannello in basso a tutta larghezza, fluttuante: menu delle applicazioni a categorie, attività raggruppate con indicatore a linea, cercapersone delle scrivanie, mostra scrivania | q032, q036, q037, q038 |
| KDE | Pulsanti a destra (riduci, massimizza, chiudi che diventa rosso), massimizza semplice, menu della finestra con clic destro sul titolo, affiancamento a metà e a quarti, Alt+Tab con miniature | q005-q008, q025, q026 |
| macOS | Materiali sfocati, animazioni a molla, Anteprima rapida con Spazio, vista a colonne, calcoli nella ricerca | q015, q090 |

Le Impostazioni (Aspetto → Disposizione) offrono anche le disposizioni «come macOS», «come
GNOME» e «come KDE»: stessa base, scelte diverse.

## 2. Cosa c'è (provato con test e anteprime sull'host, e in QEMU)

| Parte | Contenuto | File |
|---|---|---|
| Compositore | Buffer 32 bit, antialiasing ad area esatta, rettangoli arrotondati, ombre morbide, materiale sfocato, gradienti, immagini bilineari, testo TrueType (Inter, JetBrains Mono) con cache dei glifi, scala HiDPI | `paint.rs`, `raster.rs`, `text.rs` |
| Barra dei menu | Logo, app attiva in grassetto, menu dell'app (clic apre, il passaggio sfoglia), stato con testo, scrivanie, orologio | `desk.rs` |
| Dock | Fluttuante, ingrandimento graduale, puntino per le app aperte, rimbalzo all'avvio, finestre ridotte, cestino, menu al clic destro | `desk.rs` |
| Finestre | Semafori a sinistra con simboli al passaggio, barra degli strumenti fusa nel titolo, ombre, ridimensionamento da tutti i bordi, zoom, schermo intero, tiling trascinando ai bordi, apertura dall'icona del dock, chiusura in scala, riduzione nel dock | `desk.rs` |
| Scrivanie virtuali | Ctrl+←/→, Ctrl+1…9, scorrimento animato, Mission Control con miniature vere e trascinamento delle finestre tra scrivanie | `desk.rs` |
| Overlay | Spotlight (Cmd+Spazio: app, file, calcoli), Cmd+Tab, Centro di controllo, centro notifiche con calendario, notifiche a comparsa, Applicazioni (F4), schermata di blocco | `desk.rs` |
| File | Schede, vista divisa, icone/elenco/colonne/galleria, miniature vere, pannello informazioni, etichette, ricerca, cestino con ripristino, trascinamento, selezione a riquadro, copia/taglia/incolla, rinomina in linea, anteprima rapida | `apps/files.rs` |
| Foto | Libreria per mese, album, preferiti, video, zoom della griglia, visore con regolazioni (esposizione, saturazione, calore), rotazione, presentazione | `apps/photos.rs` |
| Musica | Brani, album, artisti, video; coda, casuale, ripeti, avanzamento trascinabile, volume, fotogrammi video | `apps/music.rs` |
| Anteprima | Immagini, testi e codice; zoom, trascinamento, rotazione, miniature della cartella | `apps/preview.rs` |
| Altre | Terminale (ls, cd, cat, mkdir, mv, cp, rm, open…), Testo, Calcolatrice, Impostazioni, Informazioni | `apps/` |
| Kernel x86 | Con ≥ 512 MB di RAM: heap grande a 128 MB, input PS/2 completo (modificatori, tastiera italiana, rotella), ridisegno solo se la scena cambia, altrimenti si ricopia solo il puntatore | `x86/kernel/src/desk.rs`, `mem.rs` |

Risoluzione minima 480×272 (prima PSP), poi 1280×800 e 1920×1080; con schermi ≥ 2560 px la
scala è 2×. Anteprime: `design/screens/desk/*_480x272.png` e `*_1920x1080.png`; schermate reali
dal kernel in QEMU: `design/screens/desk/qemu_*.png`.

## 3. Comandi

```sh
cd desk && cargo test --release                                   # 13 test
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
2. **Audio: nessun driver.** Il lettore gestisce coda, tempo e volume, ma il suono non esce.
3. **Immagini vere: niente decodificatori JPEG/PNG.** Foto, copertine e video sono generati.
   Il codice `inflate` esiste già (`web/`, `office/`): un lettore PNG è il passo naturale.
4. **Il file system della scrivania è in memoria**: le modifiche non sopravvivono al riavvio.
5. **Accesso senza verifica**: la schermata di blocco entra con Invio; la password del primo
   avvio (PBKDF2) non è ancora collegata.
6. **Hardware reale**: provato solo in QEMU e sull'host.
