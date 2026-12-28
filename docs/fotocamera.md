# Fotocamera: scattare e filmare su HaikuOS

Proposta (20/12/2026, Ivan: «l'app fotocamera, su mobile, tablet o computer con fotocamera: Foto e Video, molto semplice, e modalità Pro»).
Parole e tavole (`design/screens/fotocamera/`); il codice parte dopo il sì di Ivan. Gli scatti finiscono in **Foto** (`docs/foto.md`).

## 1. Com'è adesso

Quasi niente, e lo dico chiaro.

| Pezzo | Stato |
|---|---|
| App | Solo `gba/src/apps/camera.rs`: macchina a stati (Spenta, Anteprima, Scatto, Salvata, Errore), nessun hardware. Nessuna app Fotocamera nella scrivania, nel telefono, nei tasti. |
| USB | `xhci/` ha solo gli anelli di comando (TRB). Il kernel x86 ha tastiera/mouse (`usbhid`), rete (`usbnet`), Bluetooth (`btusb`): **nessun driver di webcam (UVC)**, né trasferimenti isocroni. |
| Sensori mobili | Nessun driver MIPI/CSI. Il Raspberry Pi del telefono (`rpi/`) non ha ancora una camera scelta. |
| Dati e codec già pronti | `prisma` codifica JPEG (`jpeg::encode`) e legge EXIF (`jpeg::exif`), decodifica VP8 e VP9, codifica `hkv` (nostro formato video). `media-gpu/src/bayer.rs` sviluppa RAW (demosaic). Manca: scrivere EXIF, scrivere DNG, codificare un formato video comune. |
| Permessi | Il sistema dei permessi c'è (`docs/app-sandbox.md`, `Caps`): manca il bit **CAMERA**. Impostazioni › Permessi nomina già «fotocamera». |

## 2. Come sono le altre

Dalla mia conoscenza, non riverificata oggi sul web.

| Fotocamera | Cosa fa bene | Cosa fa male |
|---|---|---|
| **iOS** | Foto/Video con scorrimento sul selettore, un solo tocco per scattare, Pro (RAW, ProRes) nascosto in Impostazioni | Molte modalità in fila (Ritratto, Pano, Cinema…), il controllo manuale vero è poco |
| **Pixel** | Pulita, anteprima rapida, istogramma e RAW in Pro | Elaborazione automatica pesante (HDR+), che sui telefoni deboli non c'è |
| **Samsung** | Modalità «Pro» seria (ISO, tempo, fuoco, bianco, EV, RAW) e «Pro video» | Ventina di modalità, menu fitti, funzioni sovrapposte |
| **Xiaomi / Huawei** | Pro molto completo, livella, griglie, istogramma, ghiere | Filtri e «bellezza» di default, molte opzioni a cascata |
| **Windows Fotocamera** | Foto/Video a un tocco, minima | Niente controlli veri |
| **GNOME Snapshot / Cheese** | Snapshot: calma e rapidità, scatto a tasto | Pochissimi controlli; Cheese: effetti da gioco |
| **Open Camera** | Tutti i controlli, nessuna nuvola, nessun tracciamento | Interfaccia densa da esperti |

Rubo: l'otturatore grande e il selettore a due parole di iOS e Snapshot, le ghiere + istogramma + RAW di Samsung/Open Camera, la posizione
spenta di Open Camera. Evito: venti modalità, «bellezza» automatica, HDR obbligato, la fotocamera che non dice quando è accesa.

## 3. Come la farei io

**In una riga: un otturatore e due parole (Foto, Video); tutto il tecnico dietro «Pro», spento di base.**

1. **Semplice.** Schermo = anteprima. In basso: miniatura dell'ultimo scatto (apre Foto), otturatore, cambio fotocamera (se ce n'è più di una).
   «Foto · Video» sono due parole sopra l'otturatore (tocco, scorrimento di lato; sui tasti ▲▼). Niente Ritratto, Notte, Cinema: ci sono due modi.
   Nella riga del titolo (`docs/telefono.md` §5.1): ‹, flash (solo se c'è), timer, ☰. Il flash è: Spento · Automatico · Acceso.
2. **Pro, da macchina da cinema** (Ivan 20/12/2026: «non Blackmagic, ma Xperia, ARRI, Sony Venice: un'interfaccia realmente pro»).
   Sempre scuro (notte, accento ciano), numeri a larghezza fissa (JetBrains Mono). Tre pagine:
   - **Monitor** (ARRI, Xperia Cinema Pro): due barre nere fisse che non coprono mai l'immagine. Sopra: REC/STBY, FPS, otturatore in gradi,
     EI, ND, bianco con tinta, fuoco, obiettivo, codice di tempo. Sotto: formato, codifica, look, spazio rimasto, clip, batteria, audio.
     Strumenti accesi con un tocco: peaking, falsi colori (con legenda), forma d'onda, zebra, ingrandisci, cornici (2.39, 1.85, 9:16), livelli audio.
   - **Home** (Venice): sei tessere grandi (FPS, Otturatore, EI/ISO, ND, Bianco, Look), leggibili a un metro. Tocco sulla barra in alto, ☰ o Start.
   - **Scelta**: ogni tessera apre l'elenco dei valori veri (es. otturatore 45°…360° con l'equivalente in secondi), ▲▼ e Conferma, Indietro al Monitor.
   **Schermo piccolo (Ivan 20/12/2026: «poche info di base, menu Big 6, menu rapido come sulle Sony, poi impostazioni avanzate»)**: quattro livelli.
   - **Ripresa**: solo REC, tempo, e in basso quattro valori (fotogrammi, otturatore, EI, bianco); batteria e spazio piccoli. A destra Fn, otturatore, MENU.
   - **Big 6**: tocco sui quattro valori; sei tessere (FPS, Otturatore, EI, ND, Bianco, Look), ognuna apre i suoi valori.
   - **Fn** (menu rapido, come FX3/FX6): 12 caselle sopra l'immagine (le sei del Big 6 + fuoco, peaking, falsi colori, forma d'onda, zebra, cornice), personalizzabili.
   - **MENU** (impostazioni avanzate): schede Ripresa, Esposizione e colore, Fuoco, Assistenti, Audio, Supporto e file, Sistema. Formato, codifica, foto
     RAW/JPEG, look nel file, codice di tempo, nome della clip, rallentatore stanno qui, non sullo schermo di ripresa.
   Sul computer resta il Monitor con le due barre. Tastierino: Big 6; ☰/Start = Fn, MENU tenendo premuto.
   In foto le tessere sono ISO, Tempo, Diaframma, Bianco, Fuoco, Formato (JPEG, RAW DNG, RAW+JPEG). Telefono girato: barre a quattro misure,
   Home e otturatore sotto il pollice. Tastierino: solo la Home a tessere. ND e diaframma compaiono solo se l'hardware li ha.
3. **Timer** 3/10 s con conto alla rovescia grande; **raffica** tenendo premuto l'otturatore (max 10 al secondo, ferma da sola a 30 e dice
   «Memoria piena» se manca spazio). Video: stop con lo stesso tasto, durata nel titolo, mai oltre lo spazio libero meno una riserva.
4. **Dove vanno i file.** `Immagini/Fotocamera/FOTO_AAAAMMGG_HHMMSS.jpg` (e `.dng`, `VIDEO_….hkv`), cartelle normali, indicizzate da Foto. La
   miniatura per la galleria si prepara allo scatto (già in cache). Nessun file nascosto, nessun pacchetto opaco.
5. **Metadati veri**, scritti allo scatto: data, modello e obiettivo, ISO, tempo, apertura, bilanciamento, orientamento. **Posizione: spenta**.
6. **Anteprima fluida su macchine deboli** (§5).

## 4. Privacy

| Regola | Come |
|---|---|
| **Si vede sempre** | Il *sistema* (non l'app) disegna «● Fotocamera accesa» (sigillo terracotta: forma + parola) nella barra in alto e nel Centro di controllo, per tutta la durata; lo stesso per il microfono. Nessuna app può nasconderlo (non è nella sua superficie). Toccarlo = «Chi la sta usando» e un tasto per spegnere. |
| **LED hardware** | Dove il sensore ha un LED, lo accende il **driver** appena il sensore parte, non l'app: se il driver non riesce a spegnerlo il sensore non parte. |
| **Permesso per app** | Nuovo bit `CAMERA`: l'app lo dichiara nel manifest, il sistema lo chiede una volta (Non ora · Solo questa volta · Consenti), revocabile; la revoca ferma subito il flusso. Senza il bit, l'app non vede nemmeno che c'è una fotocamera. |
| **Interruttore generale** | Impostazioni rapide › «Fotocamera» (e Permessi): spento = il monolite non apre il sensore per nessuna app, nemmeno il sistema. |
| **Diario** | Impostazioni › Permessi › Fotocamera: chi, quando, quanto (`docs/impostazioni.md`). |
| **Posizione** | Spenta; si accende per sempre o solo «per questo scatto». All'invio (Trama, `docs/messaggi-sicuri.md`) posizione e dati del modello si tolgono di base. |
| **Le app altrui** | Un'app con `CAMERA` riceve fotogrammi, non può leggere Foto. Foto non riceve i fotogrammi: legge i file che la Fotocamera salva. |
| **Terracotta** | Solo mentre è accesa, come già in `docs/carta-e-luce.md` («microfono o fotocamera accesi»). |

## 5. Leggera, anche sui dispositivi deboli

- **Due flussi dal sensore**: *anteprima* (di solito 320×240 o metà della schermata, a 15-30 fps) e *scatto* (risoluzione piena, solo quando
  serve). L'anteprima non aspetta mai il salvataggio.
- **Anteprima in luminanza** sulle macchine più deboli (tastierino, PSP): un solo canale, retino a 4 toni sui tasti. Il colore si usa quando
  ce n'è la quota.
- **Istogramma e livella**: calcolati su un sottocampione 1/16 e sul giroscopio (se c'è, `sim/src/imu.rs`), 5 volte al secondo.
- **Salvataggio dopo lo scatto**: il fotogramma pieno sta in un buffer, la codifica JPEG (o DNG, scrittura diretta del Bayer) va in coda a
  bassa priorità con quota dal monolite (`docs/monolith-resources.md`); lo scatto successivo è subito pronto.
- **Quota adattiva**: se il monolite stringe, scende la risoluzione dell'anteprima, non la qualità dello scatto.
- **Due buffer a catena** (canale `mk`): il driver scrive, l'app legge, niente copie intermedie.
- Il JPEG si scrive col `jpeg::encode` esistente; il DNG è un TIFF senza compressione (poco codice).

## 6. Architettura (poco codice)

| Pezzo | Dove | Note |
|---|---|---|
| Interfaccia `Sensore` | nuovo crate `camera/` (no_std) | `modi()`, `avvia(modo)`, `fotogramma()`, `controllo(ISO\|Tempo\|Fuoco\|Bianco\|EV)`; un solo trait, tante schede |
| Webcam USB | **fatto**: `uvc/` (`haiku-uvc`: descrittori, modi, Probe/Commit, controlli Pro, fotogrammi dal flusso, YUY2→pixel) + `x86/kernel/src/uvc.rs` sopra `xhci` (anello isocrono o bulk, 240 micro-frame in volo) | le webcam stanno sui controller di `usbhid`; il flusso parte all'apertura della Fotocamera (640×480, 30 fps per il mirino) e si ferma alla chiusura (luce spenta); MJPEG con `prisma::jpeg::decode`. Le capacità della Fotocamera diventano quelle della webcam (`Camera::fps_a`, codifica in software). Il microfono della webcam è un ingresso del sistema (`docs/audio.md`). Provato in QEMU con una webcam finta (`x86/scripts/usb-webcam-finta.py`, dentro `test-audio.sh`), **mai con una vera** |
| Fotocamera del telefono | `camera/mipi.rs` + driver per scheda | il Nexus 4/7 e il Raspberry Pi hanno sensori e ISP diversi: un driver per scheda, **da verificare sul vero** (`docs/telefono-hardware.md`) |
| Sensore finto | `camera/finto.rs` | gradiente animato: prove in QEMU e anteprime, senza hardware |
| Cuore dell'app | `apps/fotocameracore` (come `testocore`) | stati, modi, Pro, timer, raffica; riusa la macchina a stati di `gba/src/apps/camera.rs` |
| Involucri | scrivania `desk/src/apps/`, telefono `apps/`, tasti | stesso cuore, grammatica di `docs/forme.md`: l'app dichiara, il sistema disegna |
| Permesso e indicatore | `caps` (bit `CAMERA`), barra di stato di `desk/` | disegnati solo dal sistema |
| Foto | `desk/src/apps/photos.rs` | già legge cartelle; aggiunge «Fotocamera» come raccolta |

Le macchine senza fotocamera (GBA, PC senza webcam): l'app non compare, o dice «Questo dispositivo non ha una fotocamera» (tavola 3).

## 7. La stessa grammatica in tutte le forme

| Forma | Scatto | Foto/Video | Pro |
|---|---|---|---|
| Telefono | Otturatore grande sotto il pollice, tasto volume | Tocco o scorrimento di lato | Interruttore nel titolo; ghiere a tocco |
| Tablet | Otturatore sul lato lungo | Come telefono | Pannello a lato |
| Scrivania (webcam) | Clic o Spazio; anteprima specchio, file dritto | Intestazione di sistema | Pannello a destra, frecce, Pro in ☰ |
| Tasti / console | Conferma | ▲▼ | ◀▶ valore, ▲▼ ghiera |
| GBA | Non c'è fotocamera | | |

## 7b. Formati di ripresa (Ivan 20/12/2026: «predisponi tutto, poi in base all'hardware si vedrà»)

Tutto sta in `apps/fotocameracore/src/formati.rs`; ciò che l'hardware non sa scrivere non compare (`Capacita`), e cambiare una cosa
aggiusta le altre (`Impostazioni::aggiusta`: prima il contenitore, poi i codec, poi le misure).

| Scelta | Valori |
|---|---|
| Contenitore | MP4, MOV, MXF, MKV, AVI (MJPEG, scritto da noi), HKV (il nostro) |
| Codec video | H.264, H.265, ProRes LT/422/HQ/4444, DNxHR HQ, **AV1**, **APV**, **FFV1**, HKV, MJPEG |
| Profondità | 8, 10, 12 bit secondo il codec |
| Risoluzione | 1280×720, 1920×1080, 3840×2160, 4096×2160 |
| Fotogrammi del progetto | 24, 25, 30, 50, 60 |
| Rallentatore | ripresa a 100, 120, 200, 240 fps riprodotta al ritmo del progetto (×4, ×8…) |
| Codec audio | WAV (PCM), AAC, MP3, FLAC, Opus; copia WAV a parte facoltativa |
| Bit audio (solo PCM) | 16, 24, 32 a virgola mobile |
| Campionamento | 44,1, 48, 96, 192 kHz (MP3 fino a 48, Opus solo 48) |

Chi porta cosa: MP4 = H.264, H.265, AV1, APV con AAC, MP3, Opus, FLAC; MOV = H.264, H.265, ProRes, DNxHR con PCM o AAC; MXF = H.264,
DNxHR, ProRes, FFV1 con PCM; MKV = H.264, H.265, AV1, APV, FFV1 con tutto l'audio.

**Aperti e avanzati:** **AV1** (consegna, senza diritti, il più efficiente), **APV** (Samsung, aperto: il «ProRes libero» per il montaggio,
10-12 bit intra), **FFV1** (senza perdite, per l'archivio, standard IETF). Per il RAW in video, più avanti, CinemaDNG (specifica aperta).
ProRes e DNxHR sono chiusi ma documentati: si scrivono solo dove l'hardware o una licenza lo permettono.

**Stato vero:** il programma oggi scrive da solo WAV (`wav.rs`, 16/24/32 bit), AVI con MJPEG (`avi.rs`, provato con ffmpeg), JPEG con EXIF (`prisma::jpeg::with_exif`), DNG (`dng.rs`, provato con LibRaw) e HKV; H.264/H.265/AV1 arrivano dai codificatori
dell'hardware (telefoni, GPU) attraverso i driver, gli altri sono pronti nelle scelte. Nella scrivania (`desk/src/apps/camera.rs`)
il sensore è finto: foto e video diventano file in Immagini › Fotocamera e Foto li vede subito. Stima dello spazio: `bitrate`, `minuti`.

## 8. Cosa farei, in ordine

1. `camera/` con `Sensore` e il sensore finto; `apps/fotocameracore` con Foto/Video/Pro/timer/raffica; involucro nella scrivania e nel telefono, prove in QEMU.
2. ~~Bit `CAMERA`, indicatore di sistema~~ fatto: `Caps::CAMERA` (bit 8, «usare la fotocamera» in Privacy) e la pillola «● Fotocamera accesa» che la scrivania disegna sopra tutto finché il flusso è acceso (`apps::camera::accesa`; anteprima `preview 1280 800 DIR webcam`). Mancano interruttore generale e diario.
3. ~~Scrittura EXIF nel JPEG e DNG~~ fatto: con la webcam lo scatto è un JPEG con EXIF (marca, modello, data, tempo, ISO) in `Pictures` della casa (`kfs::photo_write`) e in Foto (`importa::import_photo`); DNG pronto per i sensori Bayer (`Capacita::raw`: RAW si offre solo lì).
4. ~~`xhci` isocroni e driver UVC: la prima fotocamera vera sul PC~~ fatto (mirino vivo; lo scatto salva il fotogramma vero in Immagini › Fotocamera, i video restano finti; controlli Pro collegati: `Fotocamera::sensore` → tempo (dal Tempo in Foto, dall'otturatore in gradi in Video), ISO come guadagno nella scala della camera, bianco in kelvin, fuoco automatico o manuale; quello che la webcam non ha si salta).
5. Sensore del telefono (dopo la scelta della scheda).
6. ~~Video vero~~ fatto con la webcam: AVI MJPEG (i JPEG della camera così come arrivano, ritmo misurato, fino a 192 MB in memoria), su disco e in Foto con la locandina. Il suono è quello del microfono scelto in Impostazioni › Suono (PCM a 16 o 24 bit, mono o stereo, fino a 48 kHz): le immagini si spargono sulla durata vera della ripresa, così restano a tempo anche nei video lunghi, e il silenzio davanti copre il tempo che il microfono ci mette ad accendersi. La copia WAV, se scelta, sta accanto al video. Senza microfono il video è muto. Poi: H.264/AV1 dai codificatori hardware.
7. Fatti anche: autoscatto 3/10 s (secondo tocco annulla), raffica di 8 a 125 ms, griglia dei terzi, cornici 2.39/1.85/9:16, livella (con l'inclinazione da chi ospita), istogramma vero, zebra, peaking, falsi colori, forma d'onda (`immagine::elabora`), sigle brevi sotto il mirino (ISO, S, EV, AWB, AF/MF). Anteprima: `preview 1280 800 DIR webcam`.

Dove stanno le cose: `docs/foto.md`, `docs/telefono.md` §5.1, `docs/forme.md`, `docs/apps-connected.md` (periferiche), `docs/app-sandbox.md`.
