# Moviola: montare, colorare e consegnare un film

> Ivan, 28/12/2026: «io direi di partire con questa versione 0.1.0… ovviamente compatibile con i file davinci resolve, premiere pro, final cut, avid. i salvataggi secondo me devono essere intelligenti e come avid, eterni in qualche modo. gli export anche devono essere al top, compresi aaf e export professionali per workflow».

Disegni approvati: 43 blocchi, tre modalità, nella prova da toccare (`design/banco/moviola-prova.html`) e in [studio/moviola-censimento.md](studio/moviola-censimento.md). Qui c'è il programma vero.

## 1. Chi fa che cosa

| Pezzo | Dove | Ruolo |
|---|---|---|
| Cuore | `moviola/` | Il film, i gesti di montaggio, il diario (§3, §4). Puro: niente finestra, niente sistema. Lo usano il programma, lo scambio e gli agenti. |
| Programma | `apps/moviola/` | App isolata: tasti, riproduzione e il banco (tessere, linea del tempo, visori, pannelli). **Mai nel kernel.** Disegna coi mattoni di Diapason (`desk::banco`, `Painter`), quindi si fotografa anche senza kernel. |
| Scambio | `scambio/` | Legge e scrive i progetti degli altri programmi (§5). |
| Immagini e suono | `prisma`, `hvideo` | Leggere i filmati; scrivere H.264, AAC, DNxHR, MXF, EXR (§6). |
| Effetti e mixer | `prisma::audio::fx` | Gli stessi di Diapason. |
| Colore, nodi, LUT | `moviola/src/colore.rs` | A virgola mobile, non a 8 bit. Prima sul processore, poi con Lanterna. |

Il vecchio motore (`suite/src/moviola/`) misura il tempo in millesimi e i colori a 8 bit: va bene per un filmato di casa, non per un film. Se ne
portano di qua nodi, LUT `.cube`, oscilloscopi e montaggio a tre punti; poi resta solo a `creative-desk`.

**Dove gira.** Il programma non lo sa: chi lo ospita gli dà mano, tasti, file e altoparlanti, e prende i pixel. Gli ospiti oggi sono la
pagina web (`apps/moviola/web`, si fa con `fai.sh`), che si installa anche come app, e l'esempio che fa le foto; poi l'app isolata.

**Chi decodifica.** Noi fino a 1280 × 720. Le riprese più grandi, l'H.265 e ciò che non sappiamo leggere (H.264 interlacciato, 4:2:2, 10 bit)
vanno alla scheda video, se chi ospita ne dà una (`pellicola::Scheda`). Se uno non ce la fa tocca all'altro; se non ci riesce nessuno, il
visore dice che cos'è. **Chi comprime** è la stessa storia: H.264 lo fa la scheda video se c'è (`esporta::Stampa`), e se si ferma a metà
si ricomincia col nostro.

**Nel browser.** Le riprese aggiunte si copiano lì accanto fino a 4 GB in tutto; oltre, alla riapertura si ridanno con la loro cartella. I
file che escono si scrivono pezzo per pezzo nel disco privato della pagina, poi si salvano; se sono più d'uno, in uno zip senza compressione.

**Sul Mac, come app.** La stessa pagina si installa dall'app di Claude: menu Moviola, «Installa come app…». Ha la sua finestra coi pallini nel
titolo, l'icona nel Dock e i comandi nella barra in alto (`menu_di_sistema` in `sopra.rs`). Un tasto arriva sia dalla barra sia dalla
tastiera: lo stesso comando entro 150 ms conta una volta. Il suo deposito non è quello del browser: i film le arrivano dalla copia online
(§4), le riprese ridandole la loro cartella.

**Che cosa serve dal sistema.** Un programma che disegna coi mattoni della scrivania e porta con sé tutti i decodificatori
pesa 1 MB di codice (misurato il 28/12): ci sta. Il resto oggi non regge un film:

| | Oggi | Serve |
|---|---|---|
| Leggere un file | 4 KB per volta, fino a 4 GB | pezzi da 1 MB e misure a 64 bit: il servizio dei file ([servizio-file.md](servizio-file.md)) aperto alle app |
| Memoria | 64 MB, decisi alla partenza | 512 MB chiesti mentre lavora: un fotogramma 1080 a 10 bit ne prende 6, uno in 4K 25 |
| Processori | 4 fili | uno per processore |
| Finestre | una | una per schermo, e quelle staccate |

## 2. Le regole

- Le cinque delle tre modalità: il film è uno solo; niente sparisce; Semplice decide da sola ma scrive valori normali; stessi gesti; lo stesso blocco che mostra meno.
- La testina è il suono della scheda, come in Diapason. L'immagine lo segue; se resta indietro salta fotogrammi, il suono mai.
- Un comando che non c'è ancora non si mostra.
- Ogni gesto si annulla, sempre, anche domani (§4).

## 3. Il film

- **Il tempo è esatto.** Un secondo sono 254.016.000.000 tacche in un intero a 64 bit: ci stanno senza resto tutti i fotogrammi (23,976, 24, 25, 29,97, 50, 59,94, 120) e tutti i campioni (44,1, 48, 96 kHz). È anche l'unità di Premiere.
- **Ogni cosa è una riga di testo** con un numero suo che non cambia mai: film, traccia, pezzo, ripresa, passaggio, segno, effetto (`moviola/src/film.rs`). Un campo che non si conosce si tiene e si riscrive.
- **Immagine e suono sono due pezzi legati**, ognuno sulla sua traccia: così entra senza forzature ciò che arriva da Avid e Premiere. Semplice ne disegna uno.
- **Il sigillo**: un effetto di un altro programma resta attaccato al suo pezzo, col nome, i valori e i dati com'erano. Non lo si vede agire, ma tornando di là si ritrova. Resolve fa lo stesso ([manuale](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part1322.htm)).

## 4. Il salvataggio: non si perde mai niente

Non c'è «Salva». Avid tiene copie dei suoi contenitori a intervalli, nell'[Attic](https://www.provideocoalition.com/media-composer-in-depth-avid-attic/), fino a un numero massimo. Noi teniamo ogni gesto, senza un massimo.

- **Il file `.moviola` è un diario.** Un gesto finito aggiunge in fondo le sole righe cambiate, con l'ora e il nome («Taglio», «Volume»): circa 200 byte. Niente si riscrive e niente si cancella. Cinquemila gesti, un giorno pieno di montaggio, pesano un megabyte.
- **Annulla non cancella**: segna che si riparte da lì. Se poi si fa altro nasce un ramo, e quello di prima si ritrova nella Storia.
- **Punti fermi.** Quando i gesti pesano quanto il film, il diario ci scrive il film intero: per aprire basta leggere dall'ultimo.
- **Se manca la corrente** si perde al più il gesto in corso: ogni voce ha misura e impronta, e una scritta a metà si salta.
- **Due copie.** Lo stesso diario va anche in un secondo posto (un altro disco, se c'è). Se uno dei due si rovina si apre l'altro, senza chiedere.
- **Una copia fuori dal computer** (pagina web, `web/pagina/nube.js`). Il diario va anche nello spazio privato online di chi monta, dieci
  secondi dopo un gesto e subito quando si lascia la finestra: compresso, a pezzi, senza i filmati. Un diario cresce soltanto: se uno
  comincia con l'altro vale il più lungo; se no il film è cambiato in due posti, e restano tutti e due.
- **Due finestre sullo stesso film** si seguono. Se due gesti arrivano insieme ne resta uno, e la finestra che ha perso il suo lo dice.
- **Versioni col nome** («Visto dal produttore»): un segno nel diario. Da una versione si riprende tutto, o una scena, o un pezzo solo.
- **I filmati non si copiano**: si ricordano nome, durata, timecode e impronta, e se si spostano si ritrovano da quelli.
- **Un film per diario.** Il progetto di un altro programma si apre come film nuovo accanto a quello aperto. Il banco (modalità, misure,
  pagina, fin dove si era) si ricorda a parte, film per film: è di chi guarda, non del film (`ricorda.rs`).

## 5. I progetti degli altri

`scambio::leggi` dà un film e un resoconto; `scambio::scrivi` dà i file e un resoconto. Il resoconto dice pezzo per pezzo che cosa è passato, che cosa è
stato avvicinato e che cosa no: si legge prima di aprire o di consegnare.

| Programma | File | È documentato? | Da lì a Moviola | Da Moviola a lì |
|---|---|---|---|---|
| Final Cut | `.fcpxml` | **Sì**, da Apple, [parola per parola](https://developer.apple.com/documentation/professional-video-applications/document-type-definition.md) | Quasi tutto: pezzi e pezzi collegati, più camere, composti, provini, velocità, posizione, volume con le curve, testi dei titoli, segni, ruoli. Il colore solo come correzione di base. | Lo stesso. La libreria di Final Cut non si legge: Apple stessa dice che l'XML [non la sostituisce](https://developer.apple.com/documentation/professional-video-applications/fcpxml-reference.md). |
| Premiere | `.prproj` | **No**: XML compresso, [ricostruito da altri](https://pypi.org/project/py-premiere/) | Tracce, tagli, velocità, passaggi, movimento, opacità, volume, curve, segni. Effetti e grafica di Adobe come sigillo. | Non lo scriviamo. Si passa dall'XML di Final Cut 7, [documentato](https://developer.apple.com/library/archive/documentation/AppleApplications/Reference/FinalCutPro_XML/AboutThisDoc/AboutThisDoc.html), che per Adobe oggi [regge meglio](https://community.adobe.com/announcements-732/now-released-otio-import-and-export-311699) di OpenTimelineIO. |
| Avid | `.aaf` | **Sì** ([regole pubbliche](https://static.amwa.tv/ms-01-aaf-object-spec.pdf)), ma ciò che Avid ci mette dentro no | Tracce, tagli, dissolvenze e tendine, velocità, volume, segni, timecode e bobine. Posizione e scala. Gli altri effetti come sigillo. | `.aaf` coi rimandi ai filmati, o coi suoni dentro (§6): tracce, tagli, dissolvenze, velocità costante, volume e pan con le curve, segni, timecode e bobine. Dopo: accanto, i suoi MXF in DNxHR. |
| | `.avb` (i contenitori) | **No**, [ricostruito da altri](https://pypi.org/project/pyavb) | Clip, sequenze, colonne, segni | Non lo scriviamo: un errore rovinerebbe il progetto di qualcuno. |
| Resolve | `.drp` `.drt` | **No**: uno [ZIP](https://www.nationalarchives.gov.uk/PRONOM/fmt/2064) con parti compresse, cambia con le versioni | Tagli, filmati, segni, fin dove si capisce. Per ultimo. | Non lo scriviamo: `.fcpxml`, AAF, EDL, OpenTimelineIO. |
| Tutti | EDL, OpenTimelineIO, ALE | **Sì** | EDL: tagli, dissolvenze, velocità costante, una traccia. OpenTimelineIO: tracce, tagli, velocità costante, segni. | Lo stesso |

- **Passa sempre**: dove comincia e finisce ogni pezzo, al fotogramma; nome, timecode e bobina; tracce; segni.
- **Non passa mai, con nessun programma**: gli effetti di altri produttori; i titoli col loro aspetto; il colore fatto a nodi. Da Resolve esce [solo col suo file](https://raw.githubusercontent.com/samuelgursky/davinci-resolve-mcp/main/CHANGELOG.md). Per il colore si usano le due cose che tutti leggono: CDL (la correzione di base) e LUT `.cube`.
- **Un effetto che passa si misura su Resolve**: la sua [tabella](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part1322.htm) dice, formato per formato, che cosa entra. L'obiettivo è leggere almeno quello.
- **Se una lettura non torna si dice**: mai un film aperto a metà senza avvisare. Il file di partenza non si tocca.

## 6. Le consegne

**Oggi escono** (`apps/moviola/src/consegna.rs`):

| Consegna | Che cosa esce |
|---|---|
| Ovunque | MP4, lato corto fino a 1080, 10 Mb/s |
| Il meglio | MOV DNxHR HQ, suono a 24 bit |
| Per il web | MP4 nella misura del film, 8 Mb/s a 1080p: le [misure di YouTube](https://support.google.com/youtube/answer/1722171?hl=en) |
| In verticale | MP4 9:16, 4:5 o 1:1, col quadro riempito |
| Suono | AAF coi suoni dentro, un WAV a 24 bit con timecode per ogni traccia accesa, e il filmato guida |
| Colore | MXF DNxHR HQ, EDL e XML |
| Lista dei tagli | XML, FCPXML, EDL, OpenTimelineIO, AAF, tutti o uno |

- **Come si fa** (`esporta.rs`): una richiesta è un testo, coi file da fare e il film com'è in quel momento. La esegue un secondo filo con una
  copia sua di tutto, a pochi millisecondi per volta: chi monta non aspetta.
- **Si scrive in fila.** Ogni scrittore di `prisma` dà prima il corpo e per ultima la testa, che va in cima: in memoria c'è un fotogramma, non il film.
- **L'AAF per chi mixa** (`scambio/src/aaf_scrive.rs`): di ogni pezzo i campioni della ripresa com'erano, un canale per traccia, a 48 kHz e
  24 bit, con due secondi in più per lato. Volume, pan e dissolvenze sono scritti a parte, da regolare. Segue
  l'[Edit Protocol](https://static.amwa.tv/as-01-aaf-edit-protocol-spec.pdf) e parte da un file vuoto fatto con la
  [libreria ufficiale](https://sourceforge.net/projects/aaf/) (`scambio/strumenti/`), il cui verificatore non trova errori. Una cosa sola non gli
  torna: se un taglio cade fra due fotogrammi contiamo in campioni (48000/1), che la sua tabella non elenca. Ciò che non passa lo dice il resoconto.
- **Versioni.** Chi chiede una consegna lascia un segno nel diario, `v3 Per il web`. Il numero sale solo se il film è cambiato; annullata o
  andata male, il segno si ritira (`-3 …`). Da «Uscite» si torna al film com'era.
- **Pronta e salvata sono due cose**: se si dice di no al salvataggio, il file resta «Pronto» nella coda.

**Il traguardo:**

| A chi | Che cosa esce |
|---|---|
| A chi guarda | MP4 H.264 e AAC, copia col marchio e il nome di chi la riceve |
| Al suono | Oltre a ciò che esce oggi: filmato con timecode e nota sul 2; EDL; una lista di che cosa è cambiato dalla versione prima. Sono le richieste di uno studio vero ([Todd-AO](https://toddao.com/turnover_specs.pdf)). |
| Al colore | AAF, XML o EDL coi filmati originali o consolidati con le code; filmato di confronto; CDL e LUT |
| Agli effetti | Fotogrammi EXR per ogni inquadratura, con le code, e la lista |
| A chi trasmette, al cinema | Master DNxHR in MOV o MXF, tracce separate in WAV, sottotitoli SRT, VTT e TTML, misura del volume. Poi DCP e IMF. |

- **DNxHR** è una norma pubblica ([SMPTE ST 2019-1](https://pub.smpte.org/pub/st2019-1/st2019-1-2016.pdf)): è il nostro master.
- **ProRes** si legge ([SMPTE RDD 36](https://pub.smpte.org/pub/rdd36/rdd36-2022.pdf)). Per scriverlo Apple dà una licenza ai singoli prodotti e contesta chi non l'ha ([Library of Congress](https://loc.gov/preservation/digital/formats/fdd/fdd000389.shtml)): si chiede prima.
- **H.264** ha ancora brevetti. Per leggerlo Ivan ha scelto di tenerlo ([video.md](video.md)); scriverlo segue la stessa scelta, ed è una riga da togliere se cambia idea.
- Si consegna il film com'era quando lo si è chiesto, e intanto si continua a montare. Una consegna interrotta riprenderà (oggi si rifà).

## 7. La 0.1.0

| | Tappa | È fatta quando |
|---|---|---|
| 1 | Il cuore: film, gesti, diario | mille gesti a caso, spenti a metà, si riaprono uguali |
| 2 | Un film vero | un filmato si apre, suona a tempo, si taglia, si ritrova domani |
| 3 | Il banco nelle tre modalità | ogni gesto della prova vale nel programma |
| 4 | Il suono | mixer ed effetti di Diapason, onde, volume giusto per chi trasmette |
| 5 | Il colore | ruote, curve, nodi, LUT e oscilloscopi a 10 bit |
| 6 | Le scritte | titoli, crediti, sottotitoli, testa del film, dati sull'immagine |
| 7 | Scambio e consegne | un film montato altrove si apre coi tagli al fotogramma, e il nostro si apre di là |

La 7 comincia insieme alla 2: è lavoro a sé, con un contratto solo, il film del §3.
