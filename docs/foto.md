# Foto: la galleria di HaikuOS

Proposta (20/12/2026, Ivan: «com'è adesso? come sono sugli altri OS? tu come la faresti?»). Solo parole e tavole
(`design/screens/foto/`): il codice parte dopo il sì di Ivan. Nome: la persona vede **Foto**; **Kairos** resta il
nome del motore della libreria (come Prisma per i codec).

## 1. Com'è adesso

Due pezzi che non si parlano.

| | Foto di sistema (`desk/src/apps/photos.rs`, 643 righe) | Kairos (`creative-desk/` + `suite/src/kairos/`, ~4900 righe) |
|---|---|---|
| Dove gira | Scrivania vera, kernel, tutte le forme | Solo la scrivania creativa isolata, non nel kernel |
| Ha | Foto per mese, Album (copertine), Preferiti, visore (ruota, esposizione, saturazione, calore, Proprietà, presentazione), Cestino con «Annulla», tastiera e fuoco per console e PSP | Anni/mesi/giorni, Ricordi con Ken Burns e musica, Luoghi su mappa dai GPS, Persone a mano, album smart, Nascoste, Eliminate (30 giorni), stelle, parole chiave, 11 filtri, 18 strumenti MCP, «Modifica in Lumen» |
| Manca | Ricordi, ricerca, luoghi, persone, Nascoste, condivisione, video | Volti (solo nomi a mano), condivisione vera (segnaposto), decodifica video, mappa oltre l'Italia (40 luoghi), forme tablet/telefono/tasti |

Il lavoro grosso c'è già, ma sta dalla parte sbagliata: la Foto che Ivan usa davvero è la più povera.

## 2. Come sono gli altri

Dalla mia conoscenza (non riverificato oggi sul web: i dettagli cinesi sono i meno sicuri).

| Galleria | Punto forte (aspetto) | Punto forte (funzione) | Punto debole |
|---|---|---|---|
| **Apple Foto** | Griglia ariosa, zoom a pizzico anni→giorni, Ricordi cinematografici | Persone e animali, Luoghi, ricerca nel contenuto, modifica non distruttiva, Nascoste con chiave, album condivisi | Tutto lega a iCloud; la libreria è un pacchetto opaco; 12+ voci nel menu |
| **Google Foto** | Scorrevole veloce a data, ricordi in cima | Ricerca per significato («cane sulla neve») eccellente, gomma magica, backup | Dipende dal cloud, la ricerca manda tutto a Google, spazio a pagamento |
| **Windows Foto** | Pulita e leggera | Si aggancia a OneDrive e Clipchamp | Lenta, insiste con OneDrive, poca organizzazione |
| **GNOME Foto / Loupe / Shotwell** | Il visore Loupe è il più calmo e rapido; niente barre | Shotwell: eventi, tag, modifica non distruttiva | Poche funzioni, niente ricerca nel contenuto |
| **KDE Gwenview / digiKam** | Gwenview: visore rapido | digiKam: volti in locale, geotag, RAW, database solido | digiKam è denso, per esperti |
| **Samsung Galleria** | Album per cartella chiari, Stories | Cartella protetta cifrata, ritagli di oggetti | Molte funzioni gonfie e nuvola Samsung/Microsoft |
| **Huawei / Xiaomi** | Categorie automatiche pulite (persone, luoghi, cose) | Riconoscimento sul chip del telefono, album privato con password | Spinta ai servizi cloud e, in certe versioni, annunci |
| **Ente** | Minimale e calma | Cifrata da capo a capo, volti e ricerca calcolati sul dispositivo, aperta | Serve il loro server (o il tuo) |
| **Immich** | Copia fedele di Google Foto | Auto-ospitata, ricerca per significato, album condivisi | Serve un server acceso; per smanettoni |

Cosa rubo: lo zoom a pizzico di Apple, la calma di Loupe, i volti **sul dispositivo** di digiKam ed Ente, l'album
privato di Huawei/Samsung. Cosa evito: la nuvola obbligata, il menu da 12 voci, i modelli che mandano le foto fuori.

## 3. Come la farei io

**Idea in una riga: la galleria che sta sul tuo dispositivo, è calma, ed è fatta di cartelle che puoi sempre portare via.**

1. **Tutto sul dispositivo.** Ricerca, volti, luoghi: calcolati qui, mai mandati fuori. Il sigillo «Su questo dispositivo»
   nella riga in fondo. Se in casa c'è il NAS HaikuOS (edizione server) può fare lui il lavoro pesante per le macchine deboli,
   senza uscire di casa (scelta per Ivan, §6).
2. **Tre verbi, non dodici.** Nell'intestazione **Foto · Ricordi · Album** (la grammatica di Orizzonte, Alt+1..3). Il resto sta
   in **Cerca**: «mare», «Anna», «Genova», «2024», «video», «schermate», «preferite». Persone, Luoghi, Nascoste, Eliminate
   sono risposte di Cerca, non porte nel menu. Il cuore Preferito è un filtro.
3. **Gli originali non si toccano mai.** Ogni modifica è una ricetta in un file accanto (già così in Lumen, `.nome.lumen`);
   «Torna all'originale» sempre. Se il programma sparisce, le foto restano file normali in cartelle normali.
4. **La libreria è solo cartelle.** Un indice di testo (`kairos 2`) ricostruibile da zero. Il backup è copiare la cartella
   (Kintsugi, NAS). Niente pacchetto opaco, niente esportazione da fare.
5. **Zoom a pizzico sulla raccolta**: Anni → Mesi → Giorni → Tutte. Col tasto: **+ / −**; sui tasti e sul GBA, **L / R**.
6. **Ricerca nel contenuto a livelli.** Livello 0 (ovunque, anche GBA): data, luogo (GPS), fotocamera, nome, parole scritte
   dalla persona, durata. Livello 1 (PC e telefono moderno, in background, con quota dal monolite): colori dominanti,
   duplicati e schermate (impronta di 64 bit, pochissimo calcolo). Livello 2 (solo ARM64/AMD64 con memoria): etichette
   («mare», «cane») e volti con un modello piccolo a otto bit. Ogni livello è facoltativo, spento sulle macchine deboli, e
   l'indice è un file di testo: si può leggere, cancellare, rifare.
7. **Volti e luoghi: i nomi li dai tu.** Il sistema raggruppa, non indovina chi sia. Nessun volto lascia il dispositivo e si
   cancella con un gesto («Dimentica i volti»).
8. **Ricordi calmi.** Al massimo uno al giorno, come una carta in cima, mai una notifica. Si possono escludere persone, luoghi e
   date («non mostrarmi più»): il difetto di Apple è mostrare ex e lutti. Il ricordo è un film Prisma con musica (già c'è).
9. **Condivisione solo cifrata (Trama).** «Manda a…» apre Messaggi; l'**album condiviso** è una cartella con una chiave, le
   foto viaggiano come messaggi cifrati, nessun link pubblico, nessun server. **Posizione e dati della fotocamera tolti di
   default** all'invio (un interruttore, acceso).
10. **Nascoste con chiave.** Cartella cifrata con la chiave della persona (Argon2id, `docs/users.md`): senza password non compare
    né in Cerca né nei Ricordi né nell'anteprima del Centro di controllo.
11. **Cestino per 30 giorni**, «Annulla» per 8 secondi (già così).
12. **Video nella stessa raccolta**, durata nell'angolo; si riproducono con Moviola/Prisma. **RAW**: in Foto si vede l'anteprima
    incorporata, «Sviluppa» apre Lumen; RAW+JPEG sono un'unica foto.
13. **Niente**: ritocchi generativi, «mi piace», statistiche sociali, spazio a pagamento, suggerimenti di foto altrui.

### Leggera sui dispositivi deboli

- All'importazione si prepara **una miniatura per foto** (3 misure: 32, 96, 256), in un file di cache; la griglia legge solo
  quelle. Principio «vettoriale una volta, poi cache» (`docs/render-cache.md`).
- JPEG grandi: la miniatura si decodifica a 1/8 (basta il coefficiente DC di ogni blocco): una foto da 12 Mpx costa come una da 0,2.
- Sul GBA (240×160, 4 toni) e sui tasti (240×320): miniature a 4 toni con retino, **3×2 e 3×3 foto per schermo**, nessun decoder grande.

### La stessa grammatica in tutte le forme

| Forma | Raccolta | Visore | Menu della foto |
|---|---|---|---|
| Scrivania | Frecce o mouse, clic apre, pizzico/Ctrl+rotella = zoom raccolta | ◀ ▶ cambiano foto, Invio ingrandisce, F9 Proprietà | Tasto destro; ☰ |
| Tablet | Come scrivania, 1-2 fogli, tocco | Scorrimento, doppio tocco ingrandisce | Tenere premuto |
| Telefono | Verbi sotto il pollice solo come gesti con la lineetta (scelta di Ivan) | Gesti a lato; trascina giù = chiudi; su = Proprietà | Tenere premuto |
| Tasti / console / GBA | Frecce muovono, **Conferma apre**, **Indietro** sale, L/R cambiano zoom e vista | ◀ ▶ foto, Conferma ingrandisce, ▲ info, **Conferma lungo = menu** | Conferma lungo |

## 3b. Fatto (20/12/2026, dopo l'ok di Ivan: «bella, minimale, semplice ma potente»; poi «bruttina» → seconda mano e una sola app)

**Una sola galleria.** La finestra Kairos di `creative-desk/` (3488 righe) è stata tolta: l'app è Foto di sistema; i file immagine si
aprono in Lumen. Il motore `suite/src/kairos` e i suoi strumenti MCP restano per le automazioni.
**Seconda mano all'aspetto:** foto a righe che tengono le proporzioni (niente quadrati), angoli tondi, **Ricordi** in cima (i mesi con più
foto, carte con copertina), **chip** delle raccolte accanto a Cerca, mese col numero di foto; **visore** su palco scuro con nome e data,
striscia delle foto vicine in basso, tasti 0-5 per le stelle.

**Programma, terzo giro (20/12/2026, «vai, scrivi il programma»):** i **ritocchi si salvano** nei tavoli (restano dopo la chiusura e il
riavvio, per percorso del file); **Nascondi / Mostra di nuovo** (menu dell'immagine): la foto esce da Foto, Ricordi e Cerca e sta in
Album › Nascoste, ricordata anch'essa; **gesti** nel visore (scorrere di lato = foto seguente o precedente, tirare giù = chiudi) per telefono e
tablet. Nascoste NON è ancora chiusa con la chiave della persona (serve la cassaforte di `users.md`).

**Quarto giro (20/12/2026):** **Nascoste si apre con la password** della persona (`Req::Unlock` → stesso foglio dell'amministratore, poi
`App::go("sblocca")`; la tessera mostra un lucchetto e niente copertina, e si richiude uscendo); **luoghi e persone** si cercano come
note delle foto (File › Informazioni → Cerca e Proprietà), senza riconoscimento automatico.
Non fatto, per un motivo: **EXIF vero** (la scrivania ha solo foto generate, nessun byte da leggere; `prisma::image::jpeg::exif` è pronto e
si collega quando entrano file reali) e **condivisione Trama** (Messaggi non ha ancora gli allegati).

**Quinto giro (20/12/2026): foto vere.** `desk/src/importa.rs`: `import_photo(fs, cartella, nome, byte, mtime)` legge JPEG/PNG/WebP con `prisma`
(rifiuta ciò che non è immagine o supera 16 Mpx), ne ricava l'**EXIF** (fotocamera, scatto, esposizione, ISO, focale, GPS, altitudine →
`Fs::meta`), la raddrizza secondo l'orientamento e ne tiene una copia a 1280 px per miniature e visore. Foto ordina e raggruppa per **data
di scatto** (`fotocat::taken`), Cerca trova anche la fotocamera, Proprietà mostra Fotocamera/Scatto/Posizione/Altitudine, e la raccolta
**Luoghi** riunisce le foto con GPS. La stessa funzione serve alla Fotocamera. Manca: la presa nel kernel che legge i file dal disco
(come `kfs::carta_files`; il kernel x86 non compila in questo ambiente), nomi dei luoghi da coordinate, volti.

**Sesto giro: «Manda a…».** ☰ › Immagine › Manda a… codifica la foto in JPEG (lato lungo ≤ 1024 px, `importa::jpeg_of`; anche le foto di esempio) e la
consegna a Messaggi (`messaggi_dati::share`), che la spedisce **a pezzi cifrati con Trama** nella conversazione aperta (se non ce n'è una,
chiede di aprirla e poi parte). Chi riceve la trova in Foto, con l'EXIF dello scatto ridotto a quel che resta nel JPEG. Solo Trama, solo
persone (niente SMS né gruppi).

**Nomi dei luoghi:** `fotocat::place_of` dà la città più vicina (40 città, entro 60 km, senza rete) a Proprietà e Cerca; «Manda a…» aspetta che in Messaggi si scelga una chat Trama.

**Foto dal disco.** Dopo l'accesso il kernel legge `Pictures` della casa cifrata (`kfs::photo_files`: JPEG, PNG, WebP, ≤ 8 MB, 64 file) e `load_photos` le importa con `importa::import_photo` (EXIF compreso). Il kernel compila e si avvia in QEMU (`test-qemu.sh` ok); la lettura di una foto vera dal disco non è provata di punta in punta (nessuna immagine nel disco di prova).

**Telefono a tasti (240×320).** Stessa grammatica del resto: ◀▶▲▼ muovono il fuoco, OK apre, Indietro torna; la griglia e il visore reggono già a quella misura (scena `preview 240 320 DIR tastierino`, `tastierino_foto*`). Sul Tastierino le cifre non scrivono nella ricerca e nel visore **OK segna il preferito** (un tasto solo).

Prima mano:

Nella Foto di sistema (`desk/src/apps/photos.rs` + nuovo `fotocat.rs`), tutta la logica in interi e sui dati già noti:
- **Raccolte automatiche** in Album: Schermate, Video, Panorami, Verticali, Quadrate, Recenti (solo quelle non vuote), poi gli album.
- **Cerca** scrivendo direttamente (nome, mese, anno, raccolta, «preferite»); Esc toglie la ricerca, poi sale.
- **Proprietà** complete: tipo, durata, dimensioni, megapixel e proporzioni, formato, peso, data, cartella, raccolte, preferita.
- **Piccolo editor** (Regola): filtri Originale · B/N · Seppia · Vivido, esposizione, contrasto, saturazione, calore, rotazione; i ritocchi
  si ricordano per foto finché il programma è aperto, «Ripristina» li toglie; sui telefoni e sulla PSP una schermata sola.
- Video e foto nella stessa raccolta, con durata nell'angolo; preferiti col cuore; Cestino con «Annulla».
Manca ancora: salvare i ritocchi su disco (ricetta accanto al file), EXIF vero (fotocamera, obiettivo, GPS: `prisma::image::jpeg::exif` c'è,
ma la scrivania oggi ha solo foto generate), Ricordi, volti, condivisione, tablet/telefono/tasti.

## 4. Cosa farei, in ordine

1. **Un cuore, `apps/fotocore`** (`haiku-foto`, come testocore): prende la logica di `suite/src/kairos/` (libreria, ricordi, album smart,
   ricerca livello 0, Nascoste, Eliminate) e la dà a Foto di sistema, tasti e GBA. Foto passa da 3 viste a Foto · Ricordi · Album + Cerca.
2. Miniature in cache su disco + decodifica a 1/8; prova di velocità sulla PSP (480×272) e sul GBA.
3. Zoom a pizzico, Cerca con filtri, Preferite come filtro, Schermate e Duplicati.
4. Volti e etichette (livello 2) con quota del monolite; NAS opzionale.
5. Condivisione Trama e album condivisi (dopo `messaggicore`, #745).
6. Tavole: `design/screens/foto/` (scrivania, tablet, telefono, tasti).

## 5. Dove stanno le cose

`docs/apps-media.md` (Kairos, Lumen), `docs/carta-e-luce.md` («Foto come GNOME», #694), `docs/messaggi-sicuri.md` (Trama), `docs/users.md`
(chiave della persona), `docs/render-cache.md`, `docs/manuali/kairos.md`.

## 6. Scelta di Ivan

**Dove si fa il lavoro pesante (volti, etichette)?** A) Sul dispositivo, e se c'è il NAS di casa lo fa lui (resta in casa) · B) Solo sul
dispositivo, anche se sulle macchine deboli non c'è. Consiglio A. Nessuna delle due manda nulla fuori casa.

**Volti (tappa 1, 20/12/2026).** Scelta A di Ivan: tutto sul dispositivo. `prisma::face::detect` è un rilevatore di volti frontali (cascata di Haar/Viola-Jones, 2913 moncherini, 70 KB in `prisma/data/face.bin`, ricavata dalla cascata di OpenCV con la sua licenza in `NOTICE-face.txt`), `no_std`, senza rete. Prove: trova il volto della foto di prova (NASA, pubblico dominio) e nessun volto in una foto senza. In Foto, ☰ › Immagine › **Cerca i volti** esamina le foto vere (ridotte a 480 px) e riempie la raccolta **Persone**; Proprietà mostra «Volti». Si dà il nome scrivendolo nelle note (Cerca lo trova). Prossima tappa: raggruppare i volti simili (descrittore del ritaglio) e proporre «Chi è?» per gruppo. Limiti: solo volti frontali, nessuna garanzia contro i falsi positivi/negativi; il kernel è lento nei calcoli a virgola mobile (f32 emulata), quindi la ricerca è su richiesta.

## 7. Foto contro GNOME Foto, Loupe, Apple e Google (28/12/2026)

Provata nel sistema avviato (`x86/scripts/test-foto.sh`, `apps/foto`), di giorno, di sera e a 640×480.

**C'è:** mesi e Ricordi, griglia che tiene le proporzioni, rotella, viste nel titolo (Foto, Album, Preferiti, Raccolte),
visore coi comandi nel titolo (Indietro, Preferito, Ritocca, Proprietà, Cestino), frecce ai lati, gesti (di lato cambia,
in giù chiude), ingrandimento (rotella, doppio clic, + − 0, trascina per spostare), presentazione, ritocchi non distruttivi, Cerca con filtri, scelta multipla, Nascoste con password, volti.

**Manca, in ordine:** scorrimento continuo invece che a righe.

**Di proposito no:** la striscia delle vicine nel visore (come Loupe); i nomi delle persone (per ora «Persona 1, 2…»).

**Persone (28/12):** Vista › Raggruppa per persona, spento finché non lo si accende (`desk/src/volti.rs`). Il sistema
guarda una foto per volta a computer fermo: trova i volti (Prisma), ne fa l'impronta (`haiku_ia::volti`) e raggruppa quelli
che si somigliano; in Vista › Persone ci sono le 16 più presenti, con almeno due foto. Le impronte sono dati delicati:
stanno in `~/Library/Faces`, nella casa cifrata, non escono dal computer e spegnendo si cancellano. L'app non le vede.
Serve il modello `/Library/IA/volti.onnx` (9,9 MB, `ia/scarica.sh`): **non è ancora nella ISO**, lo deve mettere il
sistema dell'IA; senza, l'app dice che manca. Le foto aggiunte a computer acceso si guardano dal prossimo accesso.
Provato in QEMU con due persone in tre varianti della stessa foto: due gruppi giusti, restano dopo il riavvio. Un volto
piccolo non è stato trovato. Con foto vere diverse valgono le misure in `docs/ia-locale.md`. Mentre guarda una foto lo
schermo si ferma per una frazione di secondo (stima: non misurato su un computer vero).

**Miniature su disco (28/12):** le foto di `Pictures` restano sul disco (`desk/src/foto_casa.rs`). In memoria c'è una
miniatura JPEG di 320 punti; la foto intera si legge solo quando si guarda grande, si manda o si ritocca. Le miniature stanno
in `~/Library/Thumbnails` (indice in `Thumbnails.index`), dentro la casa cifrata: si fanno una volta, una per giro a computer fermo, e al riavvio non si
rileggono le foto. Prima se ne caricavano al più 64, tutte decodificate all'accesso; ora fino a 32 768. In QEMU, 40 foto:
primo accesso 373 ms (più le miniature in sottofondo), i successivi 37 ms.

**Pizzico (28/12):** due dita che si allargano o si stringono arrivano alla scrivania come Ctrl e rotella, dal trackpad dei
MacBook (`usb/src/trackpad.rs`) e dagli schermi a tocco (`desk/src/desk/dita.rs`). Nel visore ingrandisce, in griglia
non fa niente. Provato in QEMU con Ctrl e rotella e con le prove delle dita; su un trackpad e su uno schermo veri no.

**Manda a… (28/12):** il sistema apre un menu con le conversazioni Trama (le prime 12) e Messaggi si apre su quella
scelta, con la foto allegata; «Altra conversazione…» come prima. L'app Foto non vede i nomi. Provato in QEMU con due
conversazioni finte e Trama spenta: si apre la conversazione giusta; l'invio vero con Trama accesa no.

**Molte foto (28/12):** l'app e il sistema ne tengono 32 768 (prima 4096, e le altre sparivano senza dirlo; prima ancora
il kernel ne caricava 64). Le miniature stanno in due file, i JPEG e un indice piccolo: all'accesso si legge solo
l'indice. Provato in QEMU con 6000 foto piccole: la prima volta 14 s all'accesso, poi le miniature si fanno da sole a
computer fermo (qualche centinaio al minuto, qui); riaprendo, 0,7 s. Oltre le 6000 non è provato. Restano fuori le
cartelle dentro `Pictures`. Le date prima del 2026 si vedono col loro anno.

**Scelto di non fare:** nuvola, ritocchi generativi, «mi piace».
