# Lumen — sviluppo fotografico

Lumen è la camera oscura di HaikuOS, sul modello di Aperture e Lightroom. Ritocchi luce,
colore, ritaglio e aspetto delle tue foto **senza mai toccare l'originale**: ogni modifica
è una riga di una «ricetta» che Lumen salva accanto alla foto. Puoi tornare indietro in
qualsiasi momento, provare più versioni della stessa foto ed esportare il risultato quando
ti piace.

## Aprire Lumen
- Dal dock, dal Launchpad o da Spotlight (scrivi «lumen» o «sviluppo»): si apre la libreria.
- Da Kairos: apri una foto e premi **Modifica** (o Cmd E). La foto arriva in Lumen già
  pronta da sviluppare.

## La finestra
- **Barra laterale** (a sinistra):
  - *Libreria*: Tutte le foto, Modificate, Preferiti. Il numero a destra conta le foto.
  - *Album*: le cartelle di Immagini.
  - Con una foto aperta compaiono anche *Versioni*, *Istantanee* e *Cronologia*.
- **Barra degli strumenti**, da sinistra a destra:
  - nome della foto, con sotto la versione e quante modifiche ha;
  - le tre viste: Libreria, Foto singola, Prima e dopo;
  - Annulla, Ripeti, Auto (bacchetta);
  - la ricerca e il pulsante **Esporta**.
- **Ispettore** (a destra): quattro schede, *Regola*, *Ritocca*, *Preset* e *Ritaglia*.
- **Prima e dopo**: sotto la foto scegli **Divisa** (una tendina da trascinare) o
  **Affiancata** (le due foto una accanto all'altra).
- **Pellicola** (in basso, nella lente): le altre foto della vista scelta. Un clic ne apre
  una; un piccolo cursore sulla miniatura vuol dire che è già modificata.

Su schermi piccoli (fino a 480×272) Lumen si compatta da solo: sparisce la barra laterale,
la pellicola si nasconde e l'ispettore si stringe. Tutto il resto funziona uguale.

## Passo per passo: sviluppare una foto
1. Nella **Libreria** fai clic su una foto per sceglierla, doppio clic (o Invio) per
   aprirla in **Foto singola**.
2. Nella scheda **Regola**, guarda l'**istogramma** in alto: le tre curve colorate sono
   rosso, verde e blu, e si aggiornano mentre lavori.
3. Prova **Auto** (nella sezione Base, o la bacchetta nella barra): Lumen sceglie
   esposizione, bianchi, neri e un po' di vividezza.
4. Affina con gli slider. Trascina per regolare; **doppio clic** su uno slider lo riporta
   a zero. Ogni volta che lasci lo slider nasce un passo nella Cronologia.
5. Premi **Y** (o il terzo pulsante delle viste) per il **Prima e dopo**: a sinistra
   l'originale, a destra il risultato. Trascina la linea bianca per spostare il confine.
6. Quando ti piace, **Esporta**.

## Le sezioni di Regola
Ogni sezione si apre e si chiude con un clic sul titolo. Quando contiene modifiche compare
la freccia ↺ per ripristinarla.

- **Base**:
  - Esposizione (in stop, ±5) e Contrasto.
  - Luci e Ombre: recuperano i dettagli chiari e scuri.
  - Bianchi e Neri: spostano gli estremi della scala.
  - Brillantezza: schiarisce le ombre, contiene le luci e aggiunge un po' di profondità.
- **Presenza**:
  - Chiarezza: contrasto locale sui mezzitoni.
  - Vividezza: satura soprattutto i colori spenti.
  - Saturazione: tutti i colori allo stesso modo.
- **Bilanciamento del bianco**:
  - Temperatura (dal blu al giallo) e Tinta (dal verde al magenta).
  - Il **contagocce** (o il tasto **W**): fai clic su un punto della foto che dovrebbe
    essere grigio neutro e Lumen corregge la dominante. Esc annulla.
- **Curva tonale**:
  - Scegli il canale: RGB, Rosso, Verde o Blu.
  - Clic sulla curva aggiunge un punto, trascinare lo sposta, doppio clic lo toglie.
  - Dietro la curva c'è l'istogramma del canale.
- **Colore**: il miscelatore per otto tinte (rossi, arancioni, gialli, verdi, acqua, blu,
  viola, magenta). Scegli in alto *Tinta*, *Saturazione* o *Luminanza*, poi muovi la tinta
  che vuoi cambiare. Esempio: verdi meno saturi e blu più scuri per un cielo drammatico.
- **Viraggio diviso**: colora luci e ombre con due tinte diverse (tinta e intensità per
  ciascuna). Il *Bilanciamento* sposta il confine fra le due.
- **Dettaglio**:
  - Nitidezza e Raggio.
  - Riduci rumore: leviga la grana di luminosità nelle zone uniformi e lascia stare i bordi.
  - Rumore colore: toglie le macchioline colorate tipiche delle foto di notte.
- **Correzioni obiettivo**:
  - Distorsione: positiva raddrizza le linee curvate verso l'esterno (grandangolo, «a
    barile»), negativa quelle curvate verso l'interno. I bordi si riempiono da soli.
  - Vignettatura dell'obiettivo: schiarisce gli angoli scuriti dall'obiettivo.
- **Effetti**:
  - Vignettatura: negativa scurisce i bordi, positiva li schiarisce; *Punto medio* dice
    dove comincia.
  - Grana da pellicola, con la sua dimensione.
- **Bianco e nero**: Neutro, oppure con filtro Rosso (cieli scuri), Verde (fogliame chiaro)
  o Blu (atmosfera). Il miscelatore Colore continua a funzionare: in bianco e nero schiarisce
  o scurisce le singole tinte.

## Ritocca (K)
Le regolazioni di *Regola* valgono per tutta la foto. In **Ritocca** le applichi solo a una
parte.

**Maschere.** Premi *Radiale*, *Lineare* o *Pennello*:
1. *Radiale*: trascina sulla foto per disegnare l'ellisse; prendi il centro per spostarla.
   Ottima per schiarire un viso o il soggetto.
2. *Lineare*: trascina sulla foto; l'effetto è pieno dove parti e nullo dove arrivi. Ottima
   per scurire un cielo.
3. *Pennello*: dipingi sulla foto dove vuoi la regolazione; *Pennello* nel pannello cambia la
   misura.

La maschera scelta si vede in rosso sulla foto. Ogni maschera ha le sue sei regolazioni
(Esposizione, Contrasto, Ombre, Saturazione, Temperatura, Chiarezza), la *Sfumatura* del bordo
e *Inverti* (l'effetto va fuori invece che dentro). Il cestino accanto al nome la toglie.

**Correttivo.** Per togliere polvere, macchie, brufoli o piccoli oggetti:
1. Scegli *Ripara* (fonde i toni con quelli intorno) o *Clona* (copia tale e quale).
2. Regola la *Dimensione*.
3. Fai clic sulla macchia: Lumen sceglie da solo un punto pulito vicino da cui copiare.

*Togli N correzioni* le cancella tutte. Anche maschere e correzioni sono passi della
cronologia e si annullano con Cmd Z.

## Preset
Nella scheda **Preset** vedi la tua foto già trasformata da ogni stile, in miniatura:
- *Colore*: Naturale, Vivido, Teal & Orange, Caldo, Freddo.
- *Pellicola*: Portra, Kodachrome, Sbiadito, Vintage, Cromo.
- *Bianco e nero*: B&N Neutro, B&N Noir, B&N Morbido, Seppia.

Un clic applica il preset. Cambia l'aspetto ma lascia stare ritaglio, rotazione, maschere e
correzioni. Gli stessi preset sono i filtri di Kairos. Il
preset in uso ha il bordo colorato. Dopo puoi ritoccare tutto con gli slider.

**Copia e incolla le impostazioni**: con *Copia* (Maiusc Cmd C) prendi l'aspetto della
foto; apri un'altra foto e premi *Incolla* (Maiusc Cmd V). Anche qui il ritaglio non viaggia.

## Ritaglia
Premi **R** o scegli la scheda *Ritaglia*:
1. Scegli le **proporzioni**: Libera, Originale, 1:1, 4:3, 3:2, 16:9, 5:4, 4:5. Sulle
   foto verticali i formati orizzontali si girano da soli.
2. Trascina gli **angoli** o i **lati** della cornice sulla foto, oppure trascina
   l'interno per spostarla. Con proporzioni fisse la cornice le rispetta.
3. **Raddrizza** l'orizzonte con lo slider (±45°): la foto si ingrandisce quanto basta
   per non mostrare angoli vuoti.
4. **Ruota** a sinistra o a destra, **rifletti** o **capovolgi** con i quattro pulsanti.
5. La **griglia dei terzi** aiuta la composizione (si accende anche mentre trascini).
6. **Fine** (o Esc) torna a Regola; **Ripristina** toglie ritaglio e rotazioni.

## Versioni, istantanee, cronologia
- **Cronologia** (barra laterale): ogni modifica è un passo, il più recente in alto.
  Fai clic su un passo per tornarci; i passi dopo restano grigi finché non cambi qualcosa
  (allora spariscono, come in Lightroom). Cmd Z annulla, Maiusc Cmd Z ripete.
  Lumen ricorda gli ultimi 60 passi, anche dopo aver chiuso la finestra.
- **Istantanee**: un segnalibro dello stato attuale. Il **+** accanto al titolo (o
  Cmd N) ne salva una; un clic la riporta in vita come nuovo passo.
- **Versioni** (copie virtuali): il **+** (o Cmd ') crea una «Copia» della versione
  attiva, con la sua cronologia. Così provi un bianco e nero senza perdere la versione a
  colori, senza duplicare il file.

## Esportare
Premi **Esporta** (Cmd E) e scegli:
- **Formato**: JPEG (con la qualità, dal 40 al 100%) o PNG senza perdita.
- **Lato lungo**: le dimensioni originali, oppure 2048, 1080 o 640 pixel.
- **Nitidezza schermo**: Nessuna, Normale o Alta, utile per le foto da guardare a video.

- **Nome** e **Cartella**: pronti come «Foto (Lumen)» nella cartella della foto, ma puoi
  cambiarli (Tab passa da un campo all'altro). Se la cartella non esiste Lumen lo dice.
- **Tutte le modificate (N)**: esporta in serie tutte le foto con modifiche, con le stesse
  scelte, una dopo l'altra; una notifica mostra a che punto è.

Una notifica conferma il file scritto. L'originale resta com'era.

## Cercare e sfogliare
- **Cmd F** (o un clic su *Cerca*) filtra per nome la libreria e la pellicola; Esc
  svuota la ricerca.
- **←** e **→** passano alla foto precedente o successiva.
- Il **punto** (.) mette o toglie la foto dai Preferiti.
- Clic destro su una foto: apri, copia o incolla le impostazioni, copia virtuale,
  ripristina, preferito.

## Scorciatoie
| Tasto | Azione |
|---|---|
| G / E / Y | Libreria / Foto singola / Prima e dopo |
| \ | Prima e dopo, avanti e indietro |
| A / K / P / R | Regola / Ritocca / Preset / Ritaglia |
| W | Contagocce del bianco |
| ← → | Foto precedente / successiva |
| Invio | Apri la foto scelta nella lente |
| Esc | Esci dal contagocce, dal ritaglio, dal confronto, dalla lente |
| . | Preferito |
| Cmd Z / Maiusc Cmd Z | Annulla / Ripeti |
| Cmd R / Maiusc Cmd R | Ruota a sinistra / a destra |
| Cmd ' | Copia virtuale |
| Cmd N | Nuova istantanea |
| Maiusc Cmd C / V | Copia / Incolla impostazioni |
| Cmd E | Esporta |
| Cmd F | Cerca |

## Dove finiscono le modifiche
Accanto a ogni foto modificata c'è un file nascosto, `.<nome della foto>.lumen`: testo
semplice, leggibile. Contiene la foto di origine, le versioni, i passi della cronologia e
le istantanee, con una riga `chiave valore` per ogni regolazione diversa dal neutro:

```
lumen 1
foto /Utenti/utente/Immagini/Dolomiti 1.jpg
versione Originale
passo Importazione
passo Esposizione +0,35
esposizione 35
curva 0,0 70,58 190,206 255,255
colore blu -20 35 -15
istantanea Prima prova
esposizione 35
punto 1
attiva 0
```

Lo sviluppo è di `suite::lumen` (`develop`, `export`), le operazioni sono di
`prisma::image::ops`:
- `adjust`, `whites_blacks`, `curve`;
- `clarity`, `hsl`, `split_tone`;
- `denoise`, `sharpen`, `vignette`, `grain`;
- `straighten`, `crop`.

La lente sviluppa una copia ridotta alla misura della finestra; l'esportazione lavora
sull'originale.

## Per gli agenti (MCP)
Il server `suite-mcp` modifica lo stesso documento accanto alla foto: ogni chiamata è un
passo della cronologia della versione attiva. `photo` è il percorso della foto.

| Strumento | Cosa fa |
|---|---|
| `lumen_params` | elenca regolazioni (chiave, intervallo, neutro), tinte, curve, proporzioni, preset |
| `lumen_get {photo}` | ricetta della versione attiva e versioni |
| `lumen_set {photo, settings}` | imposta regolazioni, es. `{"esposizione":30,"contrasto":10}` |
| `lumen_color {photo, color, hue?, saturation?, luminance?}` | miscelatore per tinta |
| `lumen_curve {photo, channel?, points}` | curva (`rgb`, `rosso`, `verde`, `blu`), punti `"0,0 128,140 255,255"` |
| `lumen_crop {photo, aspect?, rotate?, flip?, straighten?, x?, y?, w?, h?}` | ritaglio e geometria |
| `lumen_preset {photo, name}` | applica un preset |
| `lumen_auto {photo}` | regolazione automatica |
| `lumen_white_balance {photo, x, y}` | contagocce sul punto (0..1) dell'originale |
| `lumen_reset {photo, section?}` | ripristina una sezione o tutto |
| `lumen_history {photo, action, step?}` | `list`, `undo`, `redo`, `goto` |
| `lumen_snapshot {photo, action, name?}` | `list`, `save`, `restore`, `delete` |
| `lumen_version {photo, action, index?, name?}` | `list`, `duplicate`, `new`, `select`, `rename`, `delete` |
| `lumen_copy {from, to, geometry?}` | copia le impostazioni su altre foto |
| `lumen_export {photo, out, format?, quality?, size?, sharpen?}` | esporta JPEG o PNG |
| `lumen_histogram {photo}` | medie, percentili e tagli della foto sviluppata |
| `lumen_mask {photo, action, …}` | maschere locali: `add` (radiale `x,y,rx,ry`; lineare `x,y,x2,y2`; pennello `points`, `size`), `set`, `delete`, `clear`, `list`; `feather`, `invert`, `settings` (esposizione, contrasto, ombre, saturazione, temperatura, chiarezza) |
| `lumen_spot {photo, action, x?, y?, radius?, mode?, source_x?, source_y?}` | correttivo: `add` (ripara o clona, sorgente automatica se manca), `clear` |
| `lumen_export_batch {photos, folder?, suffix?, format?, quality?, size?, sharpen?}` | esporta più foto in una volta |

## Cosa manca
- Maschere automatiche (cielo, soggetto) e maschere a intervallo di colore o luminanza.
- Profili degli obiettivi, aberrazione cromatica, prospettiva; dehaze.
- Il correttivo lavora a cerchi; niente pennello di rimozione a forma libera.
- File RAW: Lumen sviluppa JPEG, PNG e gli altri formati di prisma, non i RAW delle fotocamere.
- Zoom 1:1 nella lente e navigazione col panning.
- Selezione multipla nella libreria (oggi copia/incolla si fa foto per foto).
- Preset personali salvati dall'utente.
- Stelle ed etichette: sono di Kairos e qui non si vedono.
