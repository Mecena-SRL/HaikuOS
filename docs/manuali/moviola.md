# Moviola — montaggio video

Moviola è il programma per fare film e trailer con i tuoi filmati, le foto e la musica.
Ha due modi, che si scambiano con l'interruttore **Semplice | Pro** in alto:

- **Semplice** funziona come iMovie: scegli i pezzi nel browser, li metti in fila nella
  linea del tempo magnetica e li guardi nel visore.
- **Pro** apre le pagine dei programmi professionali (Media, Montaggio, Colore, Audio,
  Esporta), sullo stesso progetto: puoi passare dall'uno all'altro quando vuoi.

Il risultato è un vero file video, che puoi rivedere in Musica.

## Per cominciare

1. Apri **Moviola** dal dock o dal Launchpad. Vedi la griglia dei **Progetti**.
2. Clicca **Crea nuovo** (oppure **Nuovo** in alto, o **Cmd N**).
3. Scegli **Film** se vuoi montare liberamente, **Trailer** se vuoi un trailer pronto da
   riempire.
4. Si apre il montaggio. Ogni modifica viene salvata subito nel file `.moviola`, nella
   cartella **Filmati**.

Per tornare alla griglia clicca **‹ Progetti** in alto a sinistra (o premi **Esc**).
Il progetto d'esempio è `Filmati/Vacanze.moviola`.

## La finestra di montaggio

- **In alto a sinistra, il browser**, con cinque schede:
  - **Media**: i tuoi filmati, le foto di Kairos e le **clip generate** (barre di prova,
    conto alla rovescia, cielo, bokeh, onde, schermo verde e blu).
  - **Audio**: i brani di Musica, i brani di Diapason, gli **effetti sonori** (fruscio,
    campanello, pop, tamburo, applausi, pioggia, crescendo, boato) e quattro **musiche**
    di sottofondo (Sereno, Allegro, Epico, Notturno).
  - **Titoli**: dieci stili animati. Passa il mouse sopra per vederli muoversi.
  - **Sfondi**: sfondi colorati da usare sotto i titoli.
  - **Transizioni**: dissolvenza incrociata, al nero, al bianco, scorrimento, tendina, cubo
    e zoom.
- **In alto a destra, il visore**, con il tasto ▶ e il tempo. Sopra il visore c'è la barra
  delle regolazioni.
- **In basso, la linea del tempo**. Dall'alto: i titoli (viola), i video collegati (blu),
  la trama principale con la pellicola e l'onda audio, i suoni (azzurro) e la musica di
  sottofondo (verde).

Nelle finestre strette (sotto i 760 punti) il browser e il visore si alternano: tocca una
scheda per aprire il browser e tocca di nuovo la stessa scheda per tornare al visore.

## Aggiungere i pezzi

- **Trascina** un elemento del browser nella linea del tempo. Se lo lasci sulla trama
  entra in fila. Se lo lasci sopra la trama diventa un **video collegato**.
- Oppure **cliccalo** e premi:
  - **E** per metterlo in fondo;
  - **W** per inserirlo alla testina;
  - **Q** per collegarlo sopra la trama, alla testina.
- **Scorri** il mouse su una miniatura per vedere il filmato e scegliere il punto
  d'inizio.
- Un **titolo** si aggiunge trascinandolo, oppure con **Cmd T** alla testina.
- Una **transizione** si trascina tra due clip. Clicca il simbolo ⧓ tra due clip per
  cambiarla o per scegliere la sua durata.
- La **musica di sottofondo** si aggiunge trascinando un brano sulla corsia verde in
  fondo. Gira in tondo per tutto il film e si abbassa da sola quando c'è un altro suono
  (l'*abbassamento*, regolabile).
- Le **foto** entrano con l'effetto **Ken Burns**: uno zoom lento da un riquadro a un
  altro.

## Modificare una clip

Clicca una clip: si colora di giallo. Poi:

- **Trascina i bordi** per accorciarla o allungarla.
- **Trascinala** in un altro punto della fila: le altre si spostano da sole (linea del
  tempo magnetica). Titoli, suoni e video collegati la seguono.
- **Cmd B** la divide alla testina. **Alt Cmd B** stacca l'audio in un suono a parte.
- **Canc** la elimina.

Le regolazioni sopra il visore:

| Icona | Regolazione | Cosa fai |
|---|---|---|
| bacchetta | Miglioramento | colore automatico con un clic |
| cursori | Colore | esposizione, contrasto, saturazione, temperatura, tinta |
| ritaglio | Ritaglio | adatta, ritaglia, Ken Burns (riquadri verde e rosso sul visore) |
| stabilizzatore | Stabilizza | stabilizzazione del video traballante (segnaposto, vedi sotto) |
| altoparlante | Volume | volume, muto, dissolvenza in entrata e in uscita, abbassa gli altri |
| tachimetro | Velocità | lenta, veloce, fermo immagine, al contrario |
| tre cerchi | Filtro | 13 filtri: bianco e nero, noir, seppia, vintage, pellicola, blockbuster… |
| i | Informazioni | nome, durata e dettagli; per i titoli il testo e lo stile |

Per i **video collegati** (Informazioni) scegli come appaiono: **stacco** (copre la
trama), **immagine nell'immagine** (in uno dei quattro angoli), **schermo diviso**,
**fianco a fianco**, **schermo verde** e **schermo blu** (il colore sparisce e si vede la
trama sotto).

**Cmd Z** annulla e **Maiusc Cmd Z** ripete, senza limiti pratici.

## Trailer

Scegli **Trailer** e poi un modello: **Avventura**, **Romantico**, **Viaggio**,
**Famiglia**, **Fantascienza** o **Noir**. Ognuno ha la sua musica, i suoi cartelli e le sue
inquadrature. Sotto il visore ci sono tre schede:

- **Schema**: titolo del film, studio, data di uscita, protagonista e regia. I cartelli
  del trailer si aggiornano da soli.
- **Storyboard**: la sequenza dei cartelli (viola) e delle inquadrature. Ogni
  inquadratura vuota mostra un disegno di che cosa serve (campo lungo, piano medio, primo
  piano, gruppo, azione, paesaggio). Cliccala e poi clicca un filmato o una foto nel
  browser per riempirla.
- **Elenco inquadrature**: le stesse inquadrature raggruppate per tipo.

Con **Archivio ▸ Converti in film** il trailer diventa un film normale, da modificare
liberamente.

## Esportare

Clicca il tasto di condivisione in alto a destra (o **Cmd E**). Scegli:

- **Risoluzione**: 360p, 480p, 720p o 1080p.
- **Formato**: MKV o MP4. Il video è in HKV, il codec di HaikuOS.
- **Audio**: FLAC (senza perdite e compatto) o PCM.
- **Qualità**: bassa, media o alta.

Premi **Esporta**. Una barra mostra l'avanzamento e un'anteprima. Il file finisce in
**Filmati**, e da lì si apre in Musica e torna nel browser di Moviola.

## Modalità Pro

Clicca **Pro** in alto (o **Controlli ▸ Passa a Pro**). La finestra diventa scura e in
basso compare la barra delle pagine, come in DaVinci Resolve. La linea del tempo resta
magnetica: le clip della trama stanno sempre attaccate, il resto è collegato a loro.

### Media

- A sinistra la **Libreria** (tutti, preferiti, scartati, filmati, foto, audio), i tuoi
  **Raccoglitori** (il **+** ne crea uno) e le **parole chiave**.
- Al centro l'elenco dei media con durata, tipo e parole chiave. La stella dice che è
  un preferito.
- A destra il **visore sorgente** e i **metadati**: preferito o scartato, raccoglitore,
  parole chiave (scrivi e premi Invio), entrata e uscita segnate.
- **Crea proxy 480×270** prepara una copia leggera del filmato (`Nome.proxy.mkv` in
  Filmati). Con **Usa i proxy** il montaggio legge le copie leggere; l'esportazione usa
  sempre gli originali.

Doppio clic su un filmato: si apre nel visore sorgente.

### Montaggio

In alto il browser, il **visore sorgente**, il **visore della linea del tempo** e
l'**ispettore**. Sotto c'è la barra degli strumenti, poi la linea del tempo.

- **Tre punti**: segna entrata (**I**) e uscita (**O**) nella sorgente, poi scegli dove
  va: **Inserisci** (F9), **Sovrascrivi** (F10), **Sostituisci** (F11) o **Accoda**
  (F12). Se segni anche entrata e uscita sulla linea del tempo (quattro punti) la clip
  cambia velocità per starci esattamente.
- **Strumenti**: **Selezione** (A), **Ritaglio** (T: ripple ai bordi, roll sul taglio
  tra due clip), **Slip** (Y: sposta il contenuto senza muovere la clip), **Slide** (U:
  sposta la clip tra le vicine), **Lama** (B: taglia dove clicchi).
- **Tracce** mostra la stessa linea del tempo a tracce: T (titoli), V2... (video
  collegati), V1 (la trama), A1 (l'audio della trama), A2... (suoni), Musica. Ogni
  traccia si può **bloccare** (lucchetto), **spegnere** (occhio, o M per l'audio) e
  mettere in **solo** (S).
- **Aggancio** (N) fa attaccare tagli e testina; **Collegata** tiene insieme video e audio
  e gli elementi collegati quando cancelli.
- **Marcatore** (M) mette un segno colorato alla testina, con un nome («Marcatore 1»...);
  M di nuovo sullo stesso punto lo toglie. Si vedono sul righello e nella barra del
  visore. Colore e nota si cambiano con `moviola_marker`.
- Il **codice di tempo** in alto a destra si può scrivere: `01:00:05:12`, `1:30`, o
  `+15` / `-15` (fotogrammi avanti o indietro).
- **J K L**: indietro, ferma, avanti; premuti più volte vanno più veloci (2×, 4×, 8×).
  **Q** passa dal visore sorgente a quello della linea del tempo.
- **Ispettore**: opacità, posizione, scala, rotazione e volume, con il rombo per mettere
  un **fotogramma chiave** alla testina e le frecce per andare alla chiave prima e dopo.
  La curva tra due chiavi è **Lineare**, **Morbida** o **Tenuta**. Sotto: velocità con
  **rampa** (da una velocità all'altra), **taglio J** (l'audio parte prima) e **taglio
  L** (l'audio finisce dopo).
- **Clip composta** (Alt Cmd G, o menu Clip): le clip scelte diventano una sola clip che
  contiene una **sequenza annidata**. Nell'ispettore **Apri la sequenza annidata** ci
  entra; **‹** in basso a sinistra (o Clip ▸ Esci dalla sequenza) torna fuori.
- **Multicamera**: una clip multicamera (si crea dal server MCP, `moviola_multicam`)
  mostra gli angoli nel visore sorgente; premi **1–9** mentre suona per tagliare
  passando a quell'angolo.
- Maiusc Canc con entrata e uscita sulla linea del tempo toglie l'intervallo e chiude il
  buco.

### Colore

In alto la striscia delle clip; al centro il visore. A destra i **nodi** in serie (ogni
nodo lavora sul risultato del precedente: **+ Nodo**, **− Nodo**, **Spegni**, **Azzera**)
e le **LUT 3D**: cinque incluse (Teal & Orange, Bleach bypass, Pellicola calda, Notte
americana, Argento) più i file `.cube` che hai nelle tue cartelle.

In basso tre schede:

- **Ruote**: Lift (ombre), Gamma (toni medi) e Gain (luci). Trascina dentro la ruota per
  spostare il colore, la barra sotto cambia la luce; doppio clic azzera. Accanto la
  saturazione.
- **Curva**: clic per aggiungere un punto, trascinalo; doppio clic lo toglie.
- **Qualificatore**: scegli una gamma di tinta, saturazione e luce (**Mostra il
  mascherino** fa vedere cosa è preso) e cambiane tinta, saturazione ed esposizione.

A destra gli **strumenti di misura**, calcolati dal fotogramma vero: **forma d'onda**,
**parata RGB**, **vettorscopio** e **istogramma**.

### Audio

In alto le tracce, in basso il **mixer** con quattro bus (Dialoghi, Musica, Effetti,
Voce) e il Master. Ogni bus ha **equalizzatore** (bassi, medi, alti), **compressore**,
**riduzione del rumore** (un gate morbido), **pan**, fader con misuratore, **M** (muto) e
**S** (solo). I suoni vanno nel bus del loro tipo.

A destra la **loudness** misurata come in TV (ITU BS.1770): LUFS integrati e picco.
**Normalizza a** porta tutto il film a −14 (web), −16 (podcast) o −23 LUFS (TV).
**Abbassamento** decide quanto scendono gli altri suoni quando parla una voce segnata
«Abbassa gli altri».

### Esporta

Scegli una **preimpostazione** (Web 720p, Full HD 1080p, 4K UHD, Master quasi senza
perdite con audio PCM, Anteprima 360p, Sequenza PNG, Solo audio WAV, Solo audio FLAC),
**Tutto** o solo **Entrata – Uscita**, poi **Aggiungi alla coda** e **Avvia la coda**
(Maiusc Cmd E fa tutte e due). La coda lavora mentre continui a montare e mostra
l'avanzamento di ogni lavoro. La sequenza PNG finisce in una cartella dentro Filmati.

## Scorciatoie

| Tasti | Azione |
|---|---|
| Spazio | riproduci / ferma |
| ← / → | un fotogramma indietro / avanti |
| ↑ / ↓ | taglio precedente / seguente |
| Inizio / Fine | inizio / fine del film |
| E / W / Q | aggiungi in fondo / inserisci alla testina / collega |
| Cmd B | dividi alla testina |
| Alt Cmd B | stacca l'audio |
| Canc | elimina l'elemento scelto |
| Cmd T | aggiungi un titolo |
| Cmd Z / Maiusc Cmd Z | annulla / ripeti |
| Cmd + / Cmd − | ingrandisci / riduci la linea del tempo |
| Cmd E | esporta |
| Cmd N | nuovo progetto (dalla griglia) |
| Esc | togli la selezione; di nuovo per tornare ai progetti |

In modalità Pro, in più:

| Tasti | Azione |
|---|---|
| J / K / L | indietro / ferma / avanti (ripetuti: più veloce) |
| I / O | entrata / uscita nel visore attivo |
| Alt X | togli entrata e uscita |
| Q | visore sorgente ↔ linea del tempo |
| ← / → | un fotogramma (nel visore attivo) |
| F9 / F10 / F11 / F12 | inserisci / sovrascrivi / sostituisci / accoda dalla sorgente |
| W / D / E | inserisci / sovrascrivi / accoda (con la sorgente caricata) |
| Maiusc R | sostituisci |
| A / T / Y / U / B | selezione / ritaglio / slip / slide / lama |
| N | aggancio sì / no |
| M | marcatore alla testina (di nuovo: lo toglie) |
| 1–9 | taglia sull'angolo della multicamera |
| Alt Cmd G | clip composta |
| Maiusc Canc | togli l'intervallo e chiudi il buco |
| Maiusc Cmd E | aggiungi alla coda d'esportazione e avvia |

Il clic destro su una clip apre un menu con le stesse azioni.

## Per gli agenti (MCP)

Gli stessi progetti si fanno anche dal server MCP della suite (`suite/src/moviola/tools.rs`).
Gli indici partono da 0, i tempi sono in millisecondi.

| Strumento | Cosa fa |
|---|---|
| `moviola_new {name?, template?}` | nuovo film (o trailer con `template`) |
| `moviola_open {path}` / `moviola_save {path}` | apre / salva un `.moviola` |
| `moviola_show` | trama, elementi collegati, musica, trailer |
| `moviola_catalog` | tutto ciò che c'è: transizioni, modi, stili, filtri, clip ed effetti generati, modelli, chiavi delle proprietà |
| `moviola_add {src, from?, to?, at?}` | aggiunge una clip (file, foto con Ken Burns, `gen:<nome>`) |
| `moviola_trim {index, from?, to?}` | accorcia o allunga una clip |
| `moviola_move {index, to}` | sposta una clip |
| `moviola_remove {index}` | toglie una clip con i suoi elementi collegati |
| `moviola_split {t}` | divide alla posizione `t` |
| `moviola_detach {index}` | stacca l'audio di una clip |
| `moviola_set {what, index?, props}` | cambia proprietà di clip, over, title, sound o project |
| `moviola_connect {src, t, from?, to?, mode?}` | video collegato: cutaway, pip, split, side, green, blue |
| `moviola_title {t, len?, style?, text, sub?}` | titolo animato |
| `moviola_sound {src, t, from?, to?, kind?}` | suono: file, `sfx:<nome>`, `music:<nome>` |
| `moviola_delete {what, index}` | toglie un over, title o sound |
| `moviola_music {src, volume?}` | musica di sottofondo (`none` per toglierla) |
| `moviola_trailer {template, name?, fields?}` | nuovo trailer da un modello |
| `moviola_outline {field, value}` | cambia un campo dello schema |
| `moviola_fill {shot, src, from?}` | riempie un'inquadratura del trailer |
| `moviola_undo {redo?}` | annulla o ripete |
| `moviola_frame {t, out, w?, h?}` | salva un fotogramma in PNG o JPEG |
| `moviola_export {out, preset?, w?, h?, fps?, quality?, audio?, from?, to?}` | esporta: MKV o MP4, sequenza PNG (`out` = cartella), solo WAV o FLAC; `preset` web, hd, uhd, master, preview, png, wav, flac |
| `moviola_edit {src, src_in?, src_out?, rec_in?, rec_out?, how?}` | montaggio a tre o quattro punti: insert, overwrite, replace, append |
| `moviola_tweak {op, index, delta, end?}` | ripple, roll, slip, slide, blade |
| `moviola_range {from, to, mode?}` | toglie un intervallo: extract chiude il buco, lift lascia uno spazio |
| `moviola_keyframe {what?, index, param, t?, value?, curve?, remove?}` | fotogrammi chiave su opacity, x, y, scale, rot, vol |
| `moviola_marker {t, color?, note?, remove?}` | marcatori colorati con nota |
| `moviola_media {src?, props?, bin?}` | catalogo: raccoglitori, parole chiave, preferiti, entrata e uscita |
| `moviola_grade {index, node?, props?, remove?, reset?}` | nodi colore: ruote, saturazione, curva, qualificatore, LUT |
| `moviola_scope {t?, kind?, out}` | forma d'onda, parata, vettorscopio o istogramma in PNG |
| `moviola_mixer {target?, props?}` | bus e master; risponde con la loudness misurata |
| `moviola_track {track, lock?, mute?, solo?}` | blocca, spegne o mette in solo una traccia |
| `moviola_compound {from, to, name?}` | clip composta (sequenza annidata) |
| `moviola_multicam {name?, angles?, t?, angle?}` | crea una multicamera o taglia su un angolo |
| `moviola_proxy {src, out?}` | crea il proxy 480×270 di un filmato |

## Il formato `.moviola`

Testo, una riga per elemento, campi separati da tabulazioni. La prima riga è `moviola 3`.

```
moviola 3
name	Vacanze
music	music:sereno	60
clip	Onde.mp4	2000	14000	filter=vivid	tr=dissolve	ramp=150	keys=scale:0:100:ease,scale:4000:120:linear	node=lift:-6,0,4,0;sat:10	node=lut:builtin:film
clip	Dune 3.jpg	0	6000	kb=0,0,1000,1000,150,120,700,700	ain=500
title	1	1500	4000	center	text=Vacanze d'estate	sub=Liguria 2026
over	2	3000	gen:bokeh	0	4000	mode=pip	pip=960,60,340
sound	1	11500	sfx:whoosh	0	900	kind=sfx
bin	Girato
asset	Onde.mp4	bin=Girato	kw=mare,estate	fav=1	in=2000	out=14000
marker	4200	red	Inizio musica
track	A2	2
bus	dialog	gain=-20
bus	music	comp=40
master	lufs=-14
```

Titoli, video collegati (`over`) e suoni sono attaccati a una clip della trama (il primo
numero, da 1; 0 vuol dire l'inizio del film) e partono qualche millisecondo dopo il suo
inizio. Le proprietà facoltative sono `chiave=valore`: sono le stesse di `moviola_set`.
Le righe Pro vengono dopo: `bin` (raccoglitore), `asset` (metadati di un media),
`marker` (istante, colore, nota), `track` (traccia e bit: 1 bloccata, 2 spenta, 4 solo),
`multicam` (nome e angoli), `bus` e `master` (mixer), `seq` (una sequenza annidata: nome
e numero di righe, seguite da quelle righe). Nelle clip: `keys` (fotogrammi chiave
`parametro:ms:valore:curva`), `node` (un nodo colore), `ramp` (velocità d'arrivo),
`ain` e `aout` (tagli J e L in ms), `mc` e `angle` (multicamera).
Moviola legge anche i formati vecchi: `moviola 2` e `file⇥inizio⇥fine`.

## Cosa manca

- **Stabilizzazione**: l'interruttore c'è e viene salvato, ma per ora non corregge il
  movimento.
- **Voce fuori campo**: la registrazione dal microfono non c'è ancora. Il pulsante del
  microfono apre la scheda Audio: scegli lì una registrazione già fatta e trascinala
  sotto la trama.
- I filmati d'esempio della scrivania sono disegnati: il loro audio è un suono d'ambiente
  generato. I filmati veri (MKV, MP4, WebM, AVI, IVF letti da prisma) hanno immagine e
  audio veri.
- L'esportazione usa solo il codec video HKV. Niente H.264 né ProRes: per un master
  usa **Master** (HKV quasi senza perdite con audio PCM) o la sequenza PNG.
- La stabilizzazione anche nella modalità Pro è solo un interruttore (vedi sopra).
- I proxy sono anch'essi in HKV, più piccoli: alleggeriscono la decodifica, non la
  cambiano di formato.
- I misuratori del mixer sono a blocchi di 50 ms: bastano per il livello, non per i
  picchi del singolo campione (quello lo dà la loudness).
- La riduzione del rumore è un gate morbido, non un filtro spettrale.
- La multicamera si crea dal server MCP; nella finestra si taglia tra gli angoli.
- La nota dei marcatori non si scrive ancora dalla finestra: si cambia con
  `moviola_marker`.
- Niente sottotitoli, mappe animate o rilevamento dei volti.
