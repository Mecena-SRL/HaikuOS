# Kairos — le tue foto

> **Dal 20/12/2026 l'app è una sola: Foto** (`desk/src/apps/photos.rs`, la stessa su ogni scrivania). La finestra
> «Kairos» della scrivania creativa è stata tolta. Qui resta il **motore** della libreria (`suite/src/kairos`) e i suoi
> strumenti MCP; ciò che si vede e si usa nell'app è in [docs/foto.md](../foto.md).

Kairos tiene in ordine foto e video: li sfoglia per anni, mesi e giorni, crea da solo i
ricordi, li mette su una mappa, li cerca per luogo, persona o parola, e fa i ritocchi veloci.
Per lo sviluppo completo c'è [Lumen](lumen.md): un clic su «Modifica in Lumen».

![Libreria](../../desk/examples/data/portofino.jpg)

## La finestra

A sinistra la **barra laterale**, divisa in sezioni:

| Sezione | Voci |
|---|---|
| Foto | Libreria, Ricordi, Persone e animali, Luoghi |
| In evidenza | Preferiti, Recenti, Video |
| Utilità | Importazioni, Nascosti, Eliminati di recente |
| Album | Album condivisi, i tuoi album, gli album smart (con l'ingranaggio) |

In alto la **barra degli strumenti**: titolo e periodo, i pulsanti Anni · Mesi · Giorni ·
Tutte le foto (nella Libreria), − e + per la misura delle miniature, la presentazione,
Importa e il campo **Cerca**.

Nelle finestre strette (fino a 480×272) la barra laterale diventa un pulsante con il nome
della sezione: toccalo per scegliere dove andare. La lente apre la ricerca.

## Sfogliare la libreria

1. Scegli **Libreria**.
2. In alto scegli come guardare:
   - **Anni**: una copertina per anno, con i luoghi principali. Clic: passi ai mesi di quell'anno.
   - **Mesi**: una copertina per mese. Clic: passi ai giorni di quel mese.
   - **Giorni**: le foto di ogni giorno, la migliore in grande, con data e luogo.
   - **Tutte le foto**: la griglia completa; in alto resta scritto il mese che stai guardando.
3. Ingrandisci o riduci le miniature con **−** e **+** (o Cmd − e Cmd +): cinque misure.

Un clic seleziona una foto (Cmd clic ne aggiunge altre, Maiusc clic seleziona un intervallo,
Cmd A tutte). Doppio clic, Spazio o Invio la aprono.

## Guardare una foto

- **← e →** (o le frecce ai lati) passano alla foto vicina; sotto c'è la **pellicola**: clic
  su una miniatura per saltarci.
- **Zoom**: rotella del mouse, oppure + e −; doppio clic alterna adatta e 250 %. Quando è
  ingrandita, trascina per spostarti. Esc torna all'adattata, poi alla griglia.
- In alto: data, luogo e ora; poi Elimina, Presentazione, Ruota, Preferito (♥),
  Informazioni (ⓘ) e **Modifica**.

### Informazioni (Cmd I)

Il pannello a destra mostra e fa modificare:
- la **didascalia** (clic su «Aggiungi una didascalia», scrivi, Invio);
- nome, data e ora, il cuore e le **stelle** (clic sulla quinta = cinque stelle; clic di nuovo
  sulla stessa = nessuna);
- **fotocamera** e scatto (focale, diaframma, tempo, ISO), misura, megapixel, peso e formato:
  dai dati EXIF dei JPEG veri;
- l'**istogramma** rosso, verde e blu della foto con i ritocchi;
- il **luogo** su una piccola carta (dal GPS dell'EXIF); clic sul nome per cambiarlo;
- **Persone e animali** e **Parole chiave**: «+» per aggiungerne, clic su un gettone per toglierlo;
- gli album che la contengono.

### Ritocchi veloci (Modifica)

Premi **Modifica**: a destra compaiono i ritocchi. Niente si perde: l'originale resta com'è e
i ritocchi si applicano solo quando guardi o esporti.
- **Migliora automaticamente**: livelli e colore sistemati in un clic.
- **Filtri**: Originale e gli stessi 14 preset di Lumen (Naturale, Vivido, i colori di
  pellicola, i bianco e nero…), ognuno con l'anteprima sulla tua foto. Un filtro scelto in
  Kairos dà lo stesso risultato del preset in Lumen.
- **Ritaglio**: Originale, Quadrato, 4:3, 3:2, 16:9, 4:5 (centrato); **Ruota** gira di 90°.
- **Regolazioni**: Luce, Colore, Calore, trascinando i cursori.
- **Ripristina** toglie tutti i ritocchi; **Modifica in Lumen** (Cmd E) apre la foto in Lumen
  per lo sviluppo professionale. **Fine** chiude il pannello.

## Ricordi

Kairos crea i ricordi da solo: un luogo con almeno tre foto, una persona con almeno tre
foto, un mese con almeno sei, i preferiti. Ogni ricordo ha titolo e date.
1. Apri **Ricordi** e scegli una copertina.
2. Premi il grande **▶**: parte il film, con la cartolina del titolo, l'effetto **Ken Burns**
   (le foto si avvicinano piano) e la musica.
3. In basso: indietro, pausa, avanti; la transizione (Ken Burns, Dissolvenza, Scorrimento,
   Zoom); la musica (il Tema di Kairos, i brani veri della cartella Musica, o senza musica);
   ✕ per uscire. Quello che scegli durante il film resta per quel ricordo.
4. Nella pagina del ricordo, sotto la copertina, il riquadro **Stile** permette di scegliere
   transizione e musica prima di guardarlo.

Tasti: Spazio pausa, ← →, Esc esce. Il ricordo finisce da solo dopo l'ultima foto.

## Presentazione

Il pulsante della presentazione nella barra (o Vista › Presentazione) mostra le foto della
sezione corrente (o quelle selezionate) a tutto schermo, con dissolvenza. Stessi comandi dei ricordi.

## Persone e animali

Kairos non riconosce ancora i volti: i nomi li dai tu. Apri una foto, Cmd I, sotto
«Persone e animali» premi + e scrivi il nome. In **Persone e animali** trovi un cerchio per
ognuno, con quante foto ha; clic per vederle tutte.

## Luoghi

Una carta con le spille dei posti dove hai scattato (le foto vicine si uniscono in una spilla
con il numero), e sotto le copertine dei luoghi. Clic su una spilla o su una copertina: le foto
di quel luogo, con la sua carta. Il luogo viene dal GPS dell'EXIF (Kairos conosce i nomi di
una quarantina di città e località); se manca lo scrivi tu nelle Informazioni.

## Cercare (Cmd F)

Scrivi nel campo Cerca: un luogo («portofino»), una persona («anna»), un mese («agosto»), un
anno («2026»), una parola chiave («mare»), una fotocamera («fuji»), «preferite» o «video».
Più parole restringono la ricerca. Sopra i risultati ci sono i **suggerimenti** per categoria:
clic per cercare esattamente quello. **Salva come album smart** tiene la ricerca nella barra
laterale. Esc svuota la ricerca.

## Album e album smart

- **Nuovo album** (Cmd N, o il + accanto ad «Album»): nasce con le foto selezionate; scrivi
  subito il nome e premi Invio. Doppio clic sul nome nella barra laterale per rinominarlo.
- **Aggiungere foto**: clic destro su una foto › «Aggiungi a …».
- **Togliere**: dentro l'album, clic destro › «Togli dall'album».
- Clic destro su un album nella barra laterale: Rinomina, Elimina.
- Gli **album smart** si riempiono da soli seguendo regole: ce ne sono tre pronti
  (Le migliori: 4 stelle o più; Montagna: parola chiave «montagna»; Ritoccate). Se ne creano
  dalla ricerca o con lo strumento MCP `kairos_smart`.

## Importare

Il pulsante **Importa** (freccia nel vassoio, o Cmd Maiusc I) mostra le foto e i video nuovi
trovati nella cartella Inizio (Download, Scrivania, Documenti e le loro sottocartelle), una
riga per cartella con il percorso, quanti sono e qualche miniatura. Togli la spunta alle
cartelle che non vuoi. **Importa N elementi** li aggiunge (i file restano dove sono); una barra
mostra l'avanzamento («Importazione di 75 su 123…»). Le foto messe nella cartella Immagini entrano da sole. In **Importazioni** le trovi
raggruppate per data d'importazione.

## Preferiti, nascoste, eliminate

- **.** (punto) mette o toglie il cuore; **0–5** dà le stelle.
- **Cmd L** nasconde: le foto nascoste stanno solo in **Nascosti** (Cmd L di nuovo le mostra).
- **Cmd ⌫** (o ⌫ nel visore) elimina: la foto va in **Eliminati di recente** per 30 giorni,
  con i giorni rimasti scritti sulla miniatura. **Cmd Z** annulla subito.
  Lì: **Ripristina tutto**, **Elimina tutto**, o clic destro su una foto (Ripristina,
  Elimina definitivamente). Dopo 30 giorni, o eliminando definitivamente, il file va nel Cestino.

## Esportare

Clic destro › **Esporta in JPEG** o **Esporta in PNG** (o dal menu Archivio): si apre il
foglio **Esporta** con il formato, il nome del file (con più foto ognuna tiene il suo) e la
cartella, già pronta su Download ma modificabile. Se la cartella non esiste Kairos lo dice.
Kairos applica i ritocchi e scrive il file (lato lungo fino a 2400 punti; i file veri
partono dall'originale a piena risoluzione).

## Tasti

| Tasto | Cosa fa |
|---|---|
| Cmd 1 / 2 / 3 / 4 | Anni / Mesi / Giorni / Tutte le foto |
| Cmd + / Cmd − | Miniature più grandi / più piccole |
| Doppio clic, Spazio, Invio | Apri la foto selezionata |
| ← → | Foto precedente / successiva (nel visore); nella griglia muovono la selezione, con ↑ ↓ |
| + / − , rotella | Zoom nel visore |
| Esc | Torna indietro (zoom, visore, ricerca, dettaglio) |
| Cmd I | Informazioni |
| Cmd R | Ruota a sinistra |
| Cmd E | Modifica in Lumen |
| . | Preferito sì/no |
| 0 … 5 | Stelle |
| Cmd L | Nascondi / mostra |
| Cmd ⌫ | Elimina |
| Cmd Z | Annulla l'ultima eliminazione |
| Cmd A | Seleziona tutto |
| Cmd N | Nuovo album con la selezione |
| Cmd F | Cerca |
| Cmd Maiusc I | Importa |
| Spazio (ricordo) | Pausa |

## Dove stanno i dati

La libreria (stelle, cuori, didascalie, luoghi, persone, parole chiave, ritocchi, album e
album smart, nascoste ed eliminate) è un file di testo: `/Sistema/kairos.libreria`, una riga
per foto (`foto⇥percorso⇥chiave=valore…`), poi `album⇥nome⇥percorsi…` e
`smart⇥nome⇥tutte|una⇥regole…`. Lo stesso formato lo leggono e scrivono gli strumenti MCP.
Le foto d'esempio della scrivania (generate, senza EXIF) hanno luoghi, persone e parole chiave
d'esempio; le foto vere li prendono dall'EXIF.

## Per gli agenti (MCP)

Gli strumenti lavorano sulla libreria in memoria del server `suite-mcp`; `kairos_open` e
`kairos_save` la leggono e la scrivono.

| Strumento | Cosa fa |
|---|---|
| `kairos_open {path}` / `kairos_save {path}` | legge / salva la libreria (file di testo) |
| `kairos_add {path, date?}` | importa una foto o un video: data, luogo (GPS) e fotocamera dall'EXIF |
| `kairos_list {view?, name?, stars?, limit?}` | libreria, preferite, video, nascoste, eliminate, importazioni, album, smart, luogo, persona |
| `kairos_search {query}` | ricerca con suggerimenti per categoria |
| `kairos_info {path}` | metadati, EXIF e istogramma (percentili della luminanza) |
| `kairos_edit {path, …}` | stelle, fav, hidden, caption, place, date, tag/untag, person/unperson, exposure, saturation, warmth, rotate, crop, filter, auto, reset |
| `kairos_delete` / `kairos_restore` / `kairos_purge` | Eliminati di recente, ripristino, svuotamento |
| `kairos_album {name, add?, remove?, rename?, delete?}` | album |
| `kairos_smart {name, rules, any?, delete?}` | album smart: `stelle>=4`, `anno=2026`, `mese=8`, `luogo~cortina`, `persona=Anna`, `parola=mare`, `fotocamera~fuji`, `testo~rifugio`, `preferita`, `video`, `foto`, `ritoccata`, `didascalia` |
| `kairos_memories`, `kairos_places`, `kairos_people` | ricordi, luoghi (con coordinate), persone |
| `kairos_export {path, out, quality?, max?}` | esporta con i ritocchi: jpg, png, gif, bmp, qoi, tga, ppm |
| `kairos_remove {path}` | toglie subito dalla libreria (il file resta) |
| `kairos_memory_style {title, transition?, music?}` | transizione (Ken Burns, Dissolvenza, Scorrimento, Zoom) e musica (`tema`, `nessuna` o il percorso di un brano) di un ricordo |

## Cosa manca

- Riconoscimento dei volti: le persone si nominano a mano.
- Album condivisi: solo la pagina; arriveranno con l'account HaikuOS.
- La carta è un disegno dell'Italia, non una mappa vera: i luoghi fuori dall'Italia hanno la
  spilla ma non la costa.
- I nomi dei luoghi vengono da un piccolo elenco (circa quaranta posti); altrove si leggono
  le coordinate.
- Ritaglio libero, raddrizzamento e regolazioni fini: in Lumen.
- Si importa solo dal file system della scrivania (niente fotocamere o schede collegate).
- Nel kernel il suono dei ricordi non è ancora provato su hardware vero.
