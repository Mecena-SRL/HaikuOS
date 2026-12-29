# Anteprima

Visualizza immagini, PDF e documenti. Riferimenti: Okular (KDE) e Anteprima del Mac.

## Motore PDF (`apps/pdfcore`)

Nostro, `no_std`, pensato per girare nell'app isolata: il PDF è un dato non fidato.

- **Legge**: tabella rotta o assente (scorre il file), flussi di oggetti, aggiornamenti in coda; password RC4, AES-128, AES-256.
- **Filtri**: Flate, LZW, ASCII85, ASCIIHex, RunLength, CCITT (scansioni), JPEG.
- **Caratteri**: TrueType, CFF, Type1, Type3, CID; quelli non inclusi con Liberation.
- **Disegno**: tracciati, tratteggi, ritagli, trasparenze e fusioni, maschere morbide, gruppi, motivi, sfumature, immagini.
- **Sopra la pagina**: moduli e note (il loro aspetto), evidenziature; sommario, collegamenti, lettere con la posizione.

Non legge: immagini JBIG2 e JPEG 2000 (riquadro grigio), sfumature a maglie (tinta piatta), caratteri cinesi e giapponesi non inclusi nel file.

Confronto: `cargo run --release --example render -- file.pdf cartella 72` contro `pdftoppm -r 72`.
Il 28/12/2026 pagine di reportlab, Chromium, LibreOffice, pdfLaTeX, Ghostscript e scansioni a 1 bit sono risultate praticamente identiche.

Robustezza: `PDF_DIR=cartella GIRI=60000 cargo test --release --test robusto`.

## PDF nell'app isolata (`apps/pagine`)

Programma a parte, col nome di Anteprima (`PAGINE` in `desk/src/apps/iso.rs`): permessi solo schermo e tasti, vede
il file che gli si dà. Solo x86-64. Legge il file intero (op 17, al più 16 MB), disegna le pagine in una bitmap che
il sistema mostra sopra lo sfondo (immagine con handle 0); testi, pannello ed evidenziature sono comandi.

**C'è**: scorrimento continuo, zoom (Ctrl + e −, Ctrl 0, pagina intera), miniature (F9) e sommario, password,
cerca nel titolo (spazi e maiuscole non contano), selezione col mouse, Copia (senza scelta: la pagina), Ctrl A,
collegamenti interni, evidenzia (Ctrl H o la matita: scritta in coda al file, la vedono anche gli altri lettori),
Annulla (Ctrl Z, finché la finestra è aperta), giorno e sera.

**Moduli, testo e firma**: clic su un campo e si scrive (Invio conferma, Tab passa al successivo), clic su una
casella o un bottone di scelta lo accende. «Aggiungi testo» (Ctrl T) scrive dove si clicca, anche sui fogli senza
campi. «Firma» (Ctrl M): si disegna una volta (resta nella cartella dell'app) e si posa con un clic. Tutto va in
coda al file come annotazioni standard (`apps/pdfcore/src/edit.rs`). Non è una firma digitale con certificato.
Un clic su quel che si è aggiunto lo sceglie e Canc lo toglie, anche dopo aver riaperto il file. Togliendo, il
file si riscrive intero (`pages::clean`): le versioni di prima non restano dentro (Annulla le tiene solo in
memoria finché la finestra è aperta). I menu a tendina e gli elenchi si aprono col clic (frecce e Invio). Ctrl V
incolla nei campi e nella ricerca: la prima riga degli appunti, che il sistema batte per l'app (l'app non li legge).

**Pagine**: ruota (Ctrl R), sposta prima o dopo (Ctrl ↑ ↓), togli (Ctrl D), «Unisci un PDF…» (Ctrl U, poi si apre
l'altro). Il file si riscrive con dentro solo quel che resta (`pages.rs`): una pagina tolta non si recupera da lì,
si perdono sommario e segnalibri; Annulla rimette il file di prima. Non si trascinano le miniature.

**Riduci il peso** (menu): le foto JPEG dentro il PDF si ricomprimono (lato lungo al più 1600, qualità 65) e il
file si riscrive, se viene almeno il 10% più piccolo. Ctrl Z torna a prima finché la finestra è aperta. Le immagini
di altri formati (scansioni in bianco e nero, PNG) restano come sono.

**Password** (menu «Proteggi con password…»): il file si riscrive cifrato con AES-256 (revisione 6, lo aprono anche
gli altri lettori). Il numero casuale lo dà il sistema (`File` op 27). Ctrl Z torna a prima finché la finestra è
aperta. Un PDF protetto non si modifica e la password non si toglie da qui.

**Esporta in Word** (menu): il testo di tutte le pagine diventa «nome.docx» in Documenti (`File` op 28), un
paragrafo per riga. Impaginazione, caratteri e figure non passano; le scansioni non entrano.

**Stampa** (Ctrl P, anche da File che lo apre prima): le pagine vere, quelle che si vedono, password compresa.
Il sistema non legge il PDF: chiede all'app fasce di 256 righe alla risoluzione della stampante (A4, pagina intera,
quelle larghe girate). La finestra deve restare aperta; chiusa, il lavoro finisce bianco. Chi scrive PDF di sole
immagini li faccia a strisce (al più 256 righe): si legge solo quella che serve.

**Barra spaziatrice**: la prima pagina dei PDF (la disegna un secondo esemplare del programma isolato, senza
finestra: `iso::RAPIDA`) e di Carta, Word, ODT e fogli di calcolo (come si stampano). PDF con password: solo l'icona.

**Immagine già dentro il file** (`desk/src/incluse.rs`): molti programmi mettono nei loro file una miniatura, e la barra spaziatrice la
mostra subito, senza alcun programma. Photoshop (`.psd`), AutoCAD (`.dwg`), Blender fino alla 4 non compressi, FreeCAD, Krita,
OpenRaster, Sketch, Pixelmator, Pages e Keynote, stampa 3D (`.3mf`), PowerPoint e LibreOffice. Se è più piccola di 512 punti e c'è un
programma installato che sa fare di meglio, la sua arriva dopo. Provati con file veri: Krita e LibreOffice; gli altri con file costruiti
da noi secondo le descrizioni pubbliche dei formati.

**Programmi installati**: per i file che il sistema non sa mostrare, la barra spaziatrice chiede a
`desk/src/fornitori.rs`. Ogni strato (nativo, Linux, Windows, Mac) registra con `fornitori::aggiungi` tre
funzioni: `avvia(nome, byte)` fa girare il programma in sandbox, senza finestra, col solo file in lettura;
`prendi` riporta un PNG, un JPEG (al più 8 MB e 6 milioni di punti) o un PDF; `lascia` lo ferma. Aspetta 30 secondi.
Lo strato Windows e quello del Mac non lo fanno ancora.

**App Linux installate**: Installa scrive nel pacchetto (`apps/officina/src/anteprime.rs`) quali file l'app sa mostrare: quelli dei
suoi `.thumbnailer`, più una tabella corta per i programmi che lo sanno fare e non lo dicono (Calibre, Blender, LibreCAD, VLC,
Inkscape, LibreOffice). Alla barra spaziatrice `Run::per_anteprima` (`desk/src/linux.rs`) fa girare l'app in un mondo che poi sparisce:
vede solo quel file, in lettura, senza rete, finestre, suono né i suoi salvataggi; aspetta 30 secondi. Se ne esce un PDF lo disegna
il programma isolato dei PDF. Le ultime otto pagine restano in memoria. Un'app installata prima del 28/12/2026 va reinstallata.
Nel sistema acceso in QEMU: provato con LibreCAD, meno di 20 s col processore emulato. Sul banco: Blender, LibreCAD ed Evince (fumetti, PostScript, TIFF) 2 s, Inkscape 3, Calibre e VLC 4,
LibreOffice 21 (1,3 fuori dal banco). Il doppio clic segue la stessa strada (`opens`): apre l'app installata se il sistema
non ne ha una apposta; la scelta della persona («Usa sempre») vale e resta.

**Testo da immagini e scansioni**: l'OCR dell'IA locale ([ia-locale.md](ia-locale.md)), tutto sul computer. Nelle
immagini «Strumenti → Copia il testo» (Ctrl C, `File` op 29); nei PDF, sulle pagine senza lettere, Ctrl C copia la
pagina e Cerca legge le pagine una alla volta (`File` op 26). La ricerca porta alla pagina, senza evidenziare la
parola. Mentre l'OCR fa un passo la scrivania aspetta. Provato in QEMU il 29/12/2026 col modello vero: in emulazione
circa 2 minuti a pagina.

**Immagini** (`apps/anteprima`): menu Strumenti con Ritaglia (Ctrl K) e Disegna (Ctrl D, pennarello rosso),
Invio o Ctrl S salva; «Salva più piccola» (lato lungo 1600) ed «Esporta come JPEG / PNG». L'originale non si tocca:
il sistema (`desk/src/ritocca.rs`, `File` op 19) salva «nome (modificata)» in Immagini, con la data e l'EXIF.
Mancano forme, frecce, testo, colori e correzione colore (quella sta in Foto).

**Manca** (non fatto, in ordine di utilità): spostare quel che si è aggiunto, modificare un PDF protetto, campi
su più righe, scrivere caratteri fuori dall'Europa occidentale; segnalibri e presentazione (l'Anteprima interna,
per gli altri documenti, li ha); collegamenti web; nitidezza sugli schermi con scala oltre il 100% (la bitmap è
in punti); pizzico col dito. Word, ODT e testo restano nell'Anteprima interna.

**Scelto di non fare**: firma digitale con certificato, modifica del testo già stampato nel PDF, programmi
(JavaScript) dentro il PDF. Word, ODT e testo non si spostano qui: escono dal kernel insieme alla scrivania.

Provato in QEMU il 28/12/2026: apertura, password AES-256, cerca, selezione, copia e incolla, zoom, F9, sera. Poi stampa (stampante USB
finta, 3 pagine a 300 dpi), finestra stretta, Fine, Inizio e cerca; menu a tendina,
incolla, togli dopo la riapertura e Annulla.

**Lentezza**: una pagina di testo si disegna in circa 20 ms sul computer di prova, una scansione a 300 dpi in 250 ms
(è la JPEG da aprire). Le miniature si fanno una per giro, i tasti in coda si prendono prima di ridisegnare.
