# Manuale di design · Carta e luce

Il manuale dice com'è fatto ogni pezzo visibile di HaikuOS: colori, caratteri, spazi, angoli, movimento, icone, componenti e schermate, in tutte le forme (scrivania, telefono, tablet, tastierino, Game Boy, TV e console, terminale). Nasce per il telefono e vale anche per la scrivania, che lo adotta un passo alla volta (§11).

Le 29 tavole in `design/manuale/tavole/` sono la versione da guardare; questo testo è la versione da consultare. Quando i due non vanno d'accordo, vince la fonte da cui nascono entrambi:

| File | Cosa tiene |
|---|---|
| `design/manuale/colori.py` | Genera i colori di ogni luce cercando il contrasto minimo, e la prova (`prova-contrasto.md`). |
| `design/manuale/tokens.json`, `tokens.css` | Tutti i nomi: colori, caratteri, spazi, angoli, aloni, durate, misure. Generati: non si toccano a mano. |
| `design/manuale/icone.js` | 165 segni, 30 tessere, 14 file, 9 cartelle: la sola fonte delle icone. |
| `design/icone/*.svg` | Gli stessi disegni in fogli di simboli SVG (`node design/manuale/esporta.js`). |
| `design/manuale/componenti.css` | I componenti, scritti solo con i nomi. |
| `design/manuale/manuale.html`, `tavole.js`, `tavole.css` | Le tavole; `node design/manuale/foto.js [scala]` le fotografa. |

Lo stesso manuale si sfoglia anche come design system, con i componenti dal vivo in tutte le luci: [HaikuOS · Carta e luce](https://claude.ai/artifact/UL4toGMmxdQytoEtVFzBAR) (gettoni da `tokens.json`, componenti da `componenti.css` e `icone.js`).

![Copertina](../design/manuale/tavole/00-copertina.png)

## 1. Sette principi

Valgono per ogni pixel, in ogni forma. Se due regole sembrano in conflitto, vince il principio più in alto.

1. **Carta e luce.** Fogli di carta su un tavolo. Carta, inchiostro e sigillo non cambiano mai; la luce segue l'ora e porta con sé il cielo e gli aloni.
2. **Familiare, un livello sopra.** Il gesto resta quello che conosci (tasto destro, Ctrl+Z, ×, Super); cambia quello che succede. Ogni gesto nuovo ha sempre anche quello classico.
3. **L'app dichiara, il sistema disegna.** Ogni app dice verbi, avvisi e ritagli come dati; intestazione, menu, barre, avvisi e Cerca li disegna il sistema, uguali dappertutto.
4. **Parole con pochi segni.** Nelle barre segno e parola, nei menu quasi solo parole. Un segno da solo ha sempre il suo nome nel cartellino.
5. **Il terracotta chiede.** Il sigillo è il solo colore forte e vuol dire «guarda qui»: allarme, sensore acceso, app ferma. Mai solo colore: anche forma e parola.
6. **Una grammatica, sei forme.** Conferma, Indietro, Menu, Cerca, Sistema: dal tastierino al terminale cambiano le misure, non i nomi né i posti.
7. **Leggero.** Ogni disegno si calcola una volta e torna dalla cache. Niente trasparenze continue, niente ombre ricalcolate, numeri interi.

## 2. Colore

![Tavolozza](../design/manuale/tavole/02-colori.png)

**Quattro colori fissi** fanno l'identità: `carta` (#FFFDF8, mai bianco puro), `inchiostro` (#102139, blu notte, mai nero), `sigillo` (#CE715A, solo l'attenzione), `sabbia` (#EFCE8C, evidenziatore e cartelle).
**Cinque pigmenti** dicono la famiglia di un'app sulle tessere e sugli angoli dei file: sabbia (scrivere e file), lago (parlare), salvia (tempo e strumenti), glicine (guardare e giocare), ardesia (sistema).
**L'accento** colora pulsante principale, scelta e interruttori: di base è l'inchiostro, e se ne possono scegliere altri sei (lago, salvia, prugna, terracotta, ocra, ardesia). Ognuno ha il suo testo sopra (`su-accento-*`) che regge 4,5:1.

### 2.1 Le sei luci

| Luce | Quando | Carattere |
|---|---|---|
| Alba | 6–9 | carta rosata, cielo dal lilla alla pesca |
| Giorno | 9–16 | carta calda, cielo azzurro (la luce di riferimento) |
| Tramonto | 16–19 | carta più calda, cielo dal prugna all'arancio |
| Sera | 19–6 | carta ambrata, cielo dal blu notte al malva; l'inchiostro resta scuro |
| Notte | scelta | carta blu notte, inchiostro color carta |
| Contrasto alto | scelta | carta bianca, inchiostro più scuro, ogni testo almeno 7:1 |

Ogni luce dà gli stessi nomi con valori suoi; tra due luci c'è una dissolvenza di tre minuti (`durata-luce`). Le app usano solo i nomi, mai un valore.

![Le sei luci](../design/manuale/tavole/03-luci.png)

### 2.2 Regole d'uso

- **Il cielo sta solo dietro ai fogli.** Sul cielo non si scrive: ogni testo sta su carta, carta incavata o carta viva. (Prova fatta: sulla TV di sera l'inchiostro sul cielo prugna non si leggeva.)
- **Carta** per il contenuto, **carta incavata** per ciò che sta attorno (barra laterale, strumenti, riga in fondo, Orizzonte), **carta viva** per ciò che si scrive o si preme (campi, pulsanti).
- **Tre inchiostri**: `inchiostro` per il testo, `inchiostro-2` per ciò che accompagna, `inchiostro-3` per metadati e date. `inchiostro-spento` (sotto soglia apposta) solo per ciò che non si può usare.
- **Velo** (`velo`, `velo-scelta`) per passaggio e scelta morbida: un velo d'inchiostro, non un colore nuovo. **Velo sotto** quando un foglio sale dal basso.
- **Sigillo** solo come forma (chiudi, allarme, distintivo che serve te); come testo si usa `sigillo-testo`. Stessa cosa per `avviso`/`avviso-testo` e `bene`/`bene-testo`.
- **Fuoco** sempre d'inchiostro (`fuoco`), mai d'accento: deve vedersi anche se l'accento è chiaro.

### 2.3 La prova del contrasto

Ogni coppia che il manuale usa è misurata in ogni luce (WCAG 2.2): testo almeno 4,5:1, segni, bordi e forme almeno 3:1, Contrasto alto 7:1. **204 prove, 0 fallite** (`prova-contrasto.md`, rigenerata da `colori.py`).

Cinque colori del codice di oggi (`desk/src/theme.rs`) non passavano sulla carta del giorno e sono corretti:

| Ruolo | Oggi | Rapporto | Nuovo | Rapporto |
|---|---|---|---|---|
| Note, date, metadati | `text3` #9CA2A9 | 2,53 | `inchiostro-3` #646E7C | 5,08 |
| Sigillo come forma | `seal` #DE7B63 | 2,90 | `sigillo` #CE715A | 3,37 |
| Testo d'errore | `red` #C8553D | 4,28 | `sigillo-testo` #A75644 | 5,09 |
| Testo d'avviso | `yellow` #D9A441 | 2,21 | `avviso-testo` #8B6721 | 5,09 |
| Testo «fatto» | `green` #5E9B62 | 3,26 | `bene-testo` #327963 | 5,10 |

`bene` è volutamente più scuro del sigillo: senza rosso e verde (deuteranopia) i due si distinguono per chiarezza (§10).

![Prova del contrasto](../design/manuale/tavole/04-contrasto.png)

### 2.4 Tutti i nomi

Valori di Giorno, Sera, Notte e Contrasto alto; Alba e Tramonto sono in `tokens.json`.

| Nome | Giorno | Sera | Notte | Contrasto alto | Uso |
|---|---|---|---|---|---|
| `carta` | #FFFDF8 | #F0E2CE | #1A2D4F | #FFFFFF | Fondo dei fogli (finestre), dei menu e dei biglietti. Ci si scrive con `inchiostro`, `inchiostro-2`, `inchiostro-3`. |
| `carta-incavo` | #F3F2EE | #E5D8C7 | #273958 | #F3F3F4 | Fondo incavato: barra laterale, barra degli strumenti, riga in fondo, campi a riposo sul telefono. Regge gli stessi inchiostri della carta. |
| `carta-viva` | #FFFFFF | #FFFFFF | #2E3E5D | #FFFFFF | Campi di testo e controlli (di giorno bianco pieno, di notte un tono sopra la carta). Sempre con il bordo `linea-forte`. |
| `inchiostro` | #102139 | #102139 | #F7EFE7 | #0A1628 | Testo principale, titoli, segni e tratti delle icone, accento di base, anello del fuoco. Su `carta`, `carta-incavo`, `carta-viva`. |
| `inchiostro-2` | #515C6D | #444E5C | #C3C2C3 | #4A5361 | Testo secondario (sottotitoli, metadati, voci spente da spiegare). Almeno 6:1 su tutte e tre le carte. |
| `inchiostro-3` | #646E7C | #585F69 | #A8AAB1 | #4A5361 | Note e suggerimenti (segnaposto, tasti nella riga in fondo, didascalie). Almeno 4,6:1 su tutte e tre le carte: è il tono più chiaro ammesso per il testo. |
| `inchiostro-spento` | #A5AAB0 | #989694 | #59647A | #90959E | Solo controlli spenti (esenti da WCAG 1.4.3): un verbo spento dice sempre perché nel cartellino. |
| `linea` | #E0E0DF | #D3C9BB | #374663 | #B6B9BE | Filetti di separazione decorativi tra righe e zone. Mai come unico bordo di un controllo. |
| `linea-forte` | #858D96 | #797B7F | #7B8291 | #69707B | Bordo di campi, caselle, interruttori e pulsanti secondari: almeno 3:1 su `carta` e `carta-incavo` (WCAG 1.4.11). |
| `sigillo` | #CE715A | #C45A41 | #E88A6F | #B5402A | Terracotta: solo ciò che chiede attenzione (allarme, microfono o fotocamera accesi, penna dell'assistente, app che non risponde). Forme e segni, mai testo. Almeno 3:1 sulle carte. |
| `sigillo-testo` | #A75644 | #9B4330 | #EA957C | #923220 | Parole d'attenzione ed errori sulla carta (almeno 4,6:1). Sempre con un segno accanto, mai solo colore. |
| `distintivo` | #A75644 | #9B4330 | #E88A6F | #923220 | Fondo pieno del distintivo d'attenzione (cifra o punto); ci si scrive con `su-distintivo`. |
| `su-distintivo` | #FFFFFF | #FFFFFF | #1A2D4F | #FFFFFF | Cifra sul `distintivo`. |
| `sabbia` | #EFCE8C | #EFCE8C | #B8955A | #EFCE8C | Evidenziatore del testo, cartelle, terzo verso del logo. Ci si scrive con `su-sabbia`. |
| `su-sabbia` | #102139 | #102139 | #102139 | #102139 | Testo sulla `sabbia`. |
| `bene` | #327963 | #296956 | #7CC4A8 | #327A64 | Forma di esito riuscito (spunta, barra piena di un'attività finita). Vira verso il blu ed è più scuro del sigillo: si distingue anche per chi non vede il rosso e il verde. |
| `bene-testo` | #327963 | #296956 | #7CC4A8 | #215C4B | Parole di esito riuscito sulla carta, sempre con la spunta. |
| `avviso` | #D9A441 | #D9A441 | #E6B85C | #D9A441 | Forma di avvertenza (triangolo, batteria bassa). Di giorno solo con un bordo o un segno d'inchiostro sopra. |
| `avviso-testo` | #8B6721 | #795919 | #E6B85C | #6A4D13 | Parole d'avvertenza sulla carta, sempre col triangolo. |
| `pigmento-sabbia` | #EFCE8C | #EFCE8C | #8A6A2E | #EFCE8C | Seconda tinta delle tessere (icone delle app) e degli angoli dei fogli: famiglia «sabbia». Mai per testo o controlli. |
| `pigmento-lago` | #A9CBE6 | #A9CBE6 | #3F6A92 | #A9CBE6 | Seconda tinta delle tessere (icone delle app) e degli angoli dei fogli: famiglia «lago». Mai per testo o controlli. |
| `pigmento-salvia` | #B9D6AC | #B9D6AC | #4D7A4F | #B9D6AC | Seconda tinta delle tessere (icone delle app) e degli angoli dei fogli: famiglia «salvia». Mai per testo o controlli. |
| `pigmento-glicine` | #CFC0EA | #CFC0EA | #685A94 | #CFC0EA | Seconda tinta delle tessere (icone delle app) e degli angoli dei fogli: famiglia «glicine». Mai per testo o controlli. |
| `pigmento-ardesia` | #CCD3DC | #CCD3DC | #56657B | #CCD3DC | Seconda tinta delle tessere (icone delle app) e degli angoli dei fogli: famiglia «ardesia». Mai per testo o controlli. |
| `accento-lago` | #1F5F8B | #1F5F8B | #8DBEE6 | #1F5F8B | Accento sceglibile «lago» (Impostazioni › Aspetto): selezione piena, pulsante principale, interruttore acceso. Almeno 4,5:1 sulla carta. |
| `su-accento-lago` | #FFFFFF | #FFFFFF | #1A2D4F | #FFFFFF | Testo e segni sopra `accento-lago`. |
| `accento-salvia` | #2F6B4F | #2F6B4F | #94CDA9 | #2F6B4F | Accento sceglibile «salvia» (Impostazioni › Aspetto): selezione piena, pulsante principale, interruttore acceso. Almeno 4,5:1 sulla carta. |
| `su-accento-salvia` | #FFFFFF | #FFFFFF | #1A2D4F | #FFFFFF | Testo e segni sopra `accento-salvia`. |
| `accento-prugna` | #6B3F7A | #6B3F7A | #CDAEE0 | #6B3F7A | Accento sceglibile «prugna» (Impostazioni › Aspetto): selezione piena, pulsante principale, interruttore acceso. Almeno 4,5:1 sulla carta. |
| `su-accento-prugna` | #FFFFFF | #FFFFFF | #1A2D4F | #FFFFFF | Testo e segni sopra `accento-prugna`. |
| `accento-terracotta` | #A8442C | #A8442C | #F0A48C | #A8442C | Accento sceglibile «terracotta» (Impostazioni › Aspetto): selezione piena, pulsante principale, interruttore acceso. Almeno 4,5:1 sulla carta. |
| `su-accento-terracotta` | #FFFFFF | #FFFFFF | #1A2D4F | #FFFFFF | Testo e segni sopra `accento-terracotta`. |
| `accento-ocra` | #7A5A12 | #7A5A12 | #E8C26E | #7A5A12 | Accento sceglibile «ocra» (Impostazioni › Aspetto): selezione piena, pulsante principale, interruttore acceso. Almeno 4,5:1 sulla carta. |
| `su-accento-ocra` | #FFFFFF | #FFFFFF | #1A2D4F | #FFFFFF | Testo e segni sopra `accento-ocra`. |
| `accento-ardesia` | #3D4A5C | #3D4A5C | #B9C4D2 | #3D4A5C | Accento sceglibile «ardesia» (Impostazioni › Aspetto): selezione piena, pulsante principale, interruttore acceso. Almeno 4,5:1 sulla carta. |
| `su-accento-ardesia` | #FFFFFF | #FFFFFF | #1A2D4F | #FFFFFF | Testo e segni sopra `accento-ardesia`. |
| `cielo-alto` | #BFDDEE | #1B2A4A | #0B1426 | #BFDDEE | Cielo del tavolo in alto: segue l'ora. Solo sfondo, mai sotto il testo. |
| `cielo-basso` | #EEF2EA | #7A5A6E | #1B2A4A | #FFFFFF | Cielo del tavolo in basso, verso le colline. |
| `alone` | #9FC3DA | #C8906A | #34507F | #9FC3DA | Colore dell'alone al posto dell'ombra: foglio davanti, menu, biglietti. |
| `accento` | {inchiostro} | {inchiostro} | {inchiostro} | {inchiostro} | Accento di base: l'inchiostro dell'ora. Cambia solo se la persona sceglie un accento. |
| `su-accento` | {carta} | {carta} | {carta} | {carta} | Testo sopra `accento` (pulsante principale, selezione piena). |
| `fuoco` | {inchiostro} | {inchiostro} | {inchiostro} | {inchiostro} | Anello del fuoco da tastiera e pad: 2 punti pieni, staccato 2 punti dal controllo; almeno 3:1 su ogni carta. |
| `velo` | rgba(16,33,57,.06) | rgba(16,33,57,.06) | rgba(247,239,231,.10) | rgba(10,22,40,.06) | Passaggio del puntatore su righe e pulsanti quieti. |
| `velo-scelta` | rgba(16,33,57,.14) | rgba(16,33,57,.14) | rgba(247,239,231,.22) | rgba(10,22,40,.14) | Selezione non a fuoco (riga scelta in un elenco che non ha il fuoco). |
| `velo-sotto` | rgba(16,33,57,.28) | rgba(16,33,57,.28) | rgba(11,20,38,.55) | rgba(10,22,40,.28) | Sotto un foglio che sale e chiede tutta l'attenzione (☰ e domande sul telefono). Mai sulla scrivania. |

### 2.5 Terminale e Game Boy

Il terminale usa 16 colori ANSI ricavati dagli stessi nomi (0 inchiostro, 1 sigillo, 2 bene, 3 avviso, 4 lago per la scelta, 5 prugna, 6 ottanio, 7 carta incavata, 8 inchiostro 3, 9–14 le stesse più leggibili, 15 carta), in versione giorno e notte. Il Game Boy Advance ha 15 bit per colore (BGR555): ogni colore ha il suo valore a 15 bit in `prova-contrasto.md`.

## 3. Caratteri

![Caratteri](../design/manuale/tavole/05-caratteri.png)

| Voce | Carattere | Per |
|---|---|---|
| Titoli | Source Serif 4 | Titoli dei fogli e delle linguette, pagine, ora grande. Da 15 punti in su, mai tutto maiuscolo. |
| Testo | Atkinson Hyperlegible | Tutto il resto. Ogni lettera ha una forma sua (Il1, O0): lo zero barrato è voluto. |
| Codice | JetBrains Mono | Terminale, percorsi, valori esatti. Legature spente. |

Tre file regolari, 586 KB in tutto. Il grassetto il sistema lo ricava dal regolare; il corsivo non si usa. Grassetto: una sola cosa per gruppo («Apri» in cima al menu, il nome scelto). Corpi minimi: scrivania 11, telefono 13, tastierino 11, TV 16.

**Scrivania**

| Stile | Corpo / riga | Voce | Uso |
|---|---|---|---|
| `scr-display` | 40/44 | titoli | Ora e data del Foglio del giorno, numeri grandi. |
| `scr-titolo-1` | 28/34 | titoli | Titolo di una pagina (pannello delle Impostazioni, primo avvio). |
| `scr-titolo-2` | 21/28 | titoli | Titolo di sezione dentro un foglio. |
| `scr-titolo-3` | 16/22 | titoli | Titolo del foglio nell'intestazione, titoli dei biglietti. |
| `scr-testo` | 13/20 | testo | Testo dell'interfaccia: voci, etichette, elenchi. |
| `scr-testo-forte` | 13/20 | testo grassetto | Una sola cosa per gruppo: «Apri» in cima al menu, il nome scelto. |
| `scr-nota` | 11/16 | testo | Metadati, tasti, didascalie, riga in fondo. |
| `scr-occhiello` | 11/16 | testo grassetto | Etichetta in maiuscolo sopra un ritaglio o un gruppo del Foglio del giorno. |
| `scr-codice` | 13/20 | codice | Terminale, Testo per il codice, percorsi. |

**Telefono e tablet**

| Stile | Corpo / riga | Voce | Uso |
|---|---|---|---|
| `tel-display` | 56/60 | titoli | Data o ora grande dell'Inizio del telefono. |
| `tel-titolo-1` | 32/38 | titoli | Titolo grande dell'app in cima al foglio. |
| `tel-titolo-2` | 22/28 | titoli | Titolo di sezione e dei ritagli. |
| `tel-testo` | 16/24 | testo | Testo delle righe e dei pulsanti. |
| `tel-nota` | 13/18 | testo | Seconda riga, metadati. |
| `tel-occhiello` | 12/16 | testo grassetto | Etichetta dei ritagli. |

**Tastierino**

| Stile | Corpo / riga | Voce | Uso |
|---|---|---|---|
| `tas-ora` | 44/44 | titoli | Ora dello standby a 240×320. |
| `tas-titolo` | 15/18 | titoli | Titolo della schermata. |
| `tas-testo` | 13/16 | testo | Righe e tasti funzione. |
| `tas-nota` | 11/14 | testo | Seconda riga e barra di stato. |

**TV e console**

| Stile | Corpo / riga | Voce | Uso |
|---|---|---|---|
| `tv-titolo-1` | 36/44 | titoli | Titolo a tre metri (base 960×540). |
| `tv-titolo-2` | 28/34 | titoli | Sezione. |
| `tv-testo` | 20/28 | testo | Voci col fuoco. |
| `tv-nota` | 16/22 | testo | Riga dei tasti del pad. |

**Come si scrive**: virgolette basse «…» (alte “…” dentro), apostrofo tipografico ’, puntini come un carattere (…), lineetta negli intervalli (9–16), due punti nelle ore (17:16), virgola decimale e punto delle migliaia (4,5 MB · 1.240 file), date come «17 dicembre 2026» o «17/12», tasti coi nomi italiani uniti dal + (Ctrl+Maiusc+T), maiuscola solo all'inizio («Salva come…»).

## 4. Spazi, griglie e misure

![Spazi e griglie](../design/manuale/tavole/06-spazi.png)

Tutto si misura in multipli di 4 punti (con 2 per gli scarti minimi): `spazio-2`, `-4`, `-8` (l'unità), `-12` (dentro pulsanti e campi), `-16` (margine del foglio), `-24` (tablet, tra sezioni), `-32`, `-48` (TV), `-64`.

| Altezze | Scrivania | Telefono, tablet | Tastierino | TV, console | Terminale |
|---|---|---|---|---|---|
| Riga di elenco e menu | 26 | 44 | 22 | 48 | 1 cella |
| Intestazione del foglio | 32 | 52 | 20 | 48 | 1 cella |
| Barra di sistema | 26 | 28 | 14 | — | 1 cella |
| Orizzonte | 38 | 48 | 22 (tasti funzione) | 48 (riga del pad) | 1 cella |
| Segno | 16 | 24 | 16 | 24–32 | 1 carattere |
| Corpo del testo | 13 | 16 | 13 | 20 | 8×16 |
| Bersaglio minimo | 24 | 44 | un tasto | il fuoco | una cella |

Un bersaglio non è mai più piccolo di 24 punti col puntatore e di 44 col dito, anche quando il disegno è più piccolo: conta il margine invisibile.

**Griglie**: scrivania 1280×800 a 12 colonne (margine 24, intervallo 16); tablet 8 colonne (24, 16); telefono 360×780 a 4 colonne (16, 12); tastierino 240×320 e Game Boy 240×160 a una colonna (6 e 4); TV 960×540 a 12 colonne dentro il 5% di margine sicuro; terminale 80×24 celle da 8×16. Le soglie tra le forme sono quelle di `docs/forme.md` (telefono < 600 punti, tablet 600–840, scrivania ≥ 840).

## 5. Angoli, aloni e movimento

![Angoli, aloni e movimento](../design/manuale/tavole/07-forme.png)

| Angolo | Per |
|---|---|
| 0 | Celle del terminale, linguette che toccano un bordo. |
| 3 | Tastierino, etichette, tasti disegnati, celle scelte. |
| **6** | L'angolo di Carta e luce: fogli, menu, campi, pulsanti, biglietti. |
| 10 | Ritagli e fogli che salgono dal basso (solo forme a tocco). |
| 22% | Tessera delle app, come il logo. |
| pillola | Solo Cerca, interruttori ed etichette. |
| tondo | Solo il sigillo, gli avatar e i punti. |

**Livelli**: tre e basta. Il foglio dietro ha solo il filo (`linea`); quello davanti il filo forte e l'alone (`alone-foglio`); menu, biglietti e ritagli un alone corto (`alone-menu`, `alone-tessera`). L'alone è del colore dell'ora (azzurro di giorno, ambra di sera, blu di notte), mai un'ombra nera, e si disegna una volta sola.

| Durata | Valore | Cosa |
|---|---|---|
| `durata-passaggio` | 80 ms | Velo al passaggio del puntatore. |
| `durata-posa` | 120 ms | Il foglio si posa: apertura, chiusura, riduzione. |
| `durata-foglio` | 200 ms | Fogli che salgono: Indice, menu del telefono, biglietti. |
| `durata-tenere` | 400 ms | Tenere premuto: sigillo, Conferma, tocco lungo. |
| `durata-eco` | 3 s | Eco del verbo nella riga in fondo. |
| `durata-biglietto` | 6 s | Un biglietto che non chiede niente passa nel Diario. |
| `durata-annulla` | 8 s | Biglietto «Annulla» dopo una chiusura o il Cestino. |
| `durata-luce` | 180 s | Dissolvenza tra due luci. |

Cosa arriva rallenta alla fine, cosa va via accelera, la luce scorre lineare. Niente molle, rimbalzi o zoom. Si posa così: a 0 ms il foglio è 8 punti più in basso e trasparente, a 60 ms al 65% e 3 punti, a 120 ms al suo posto. Si muovono solo rettangoli già disegnati. **Riduci il movimento** porta tutte le durate a zero; la luce cambia lo stesso, a scatti di un minuto.

## 6. Icone

![Come si disegnano](../design/manuale/tavole/08-icone.png)

Due famiglie. I **segni** sono tratti d'inchiostro di un colore, nelle barre, nei menu, nei cartellini. Le **tessere** sono le icone delle app. File e cartelle sono **fogli** e **cartelle**.

### 6.1 Dieci regole del segno

1. Griglia di 16 con un punto di margine: si disegna tra 1 e 15.
2. Quattro sagome base: tondo di raggio 6, quadrato di 12, foglio in piedi 10×13, foglio sdraiato 13×10.
3. Tratto 1 (un sedicesimo della misura), estremi e giunture tonde.
4. Linee dritte sul mezzo punto (x,5): a 16 e a 32 punti restano nitide.
5. Pieno solo per punti piccoli e per dire «acceso» (stella piena = preferito).
6. Niente prospettiva, ombre, sfumature, lettere dentro il segno.
7. Una tinta: il colore lo decide chi lo usa (inchiostro, accento, sigillo).
8. Un concetto, un segno: uguale in barra, menu, cartellino e tastierino.
9. I versi si specchiano nelle lingue da destra a sinistra (frecce, Indietro).
10. Mai da solo: se manca la parola accanto, il nome sta nel cartellino.

I segni solo nostri: `sigillo` (chiude e sigilla), `angolo` (posa il foglio), `orizzonte`, `indice`, `tavoli`, `foglio-del-giorno`, `cartellino`, `diario`, `sigilla`.

### 6.2 I 165 segni

Il nome è la chiave nel codice e la parola del cartellino (tavola 09).

- **Muoversi** (16): `indietro`, `avanti`, `su`, `giu`, `freccia-sinistra`, `freccia-destra`, `freccia-su`, `freccia-giu`, `chiudi`, `menu`, `cerca`, `schermo-intero`, `esci-schermo-intero`, `angolo`, `sigillo`, `sigillo-chiudi`
- **Verbi** (38): `apri`, `nuovo`, `aggiungi`, `togli`, `taglia`, `copia`, `incolla`, `rinomina`, `invia-a`, `cestino`, `info`, `annulla`, `ripeti`, `modifica`, `sigilla`, `stampa`, `aggiorna`, `ruota-sinistra`, `scarica`, `carica`, `allega`, `cattura`, `ordina`, `filtra`, `preferito`, `zoom-avanti`, `zoom-indietro`, `ritaglia`, `regola`, `mostra`, `nascondi`, `blocca`, `sblocca`, `collegamento`, `posizione`, `etichetta`, `nuova-cartella`, `penna`
- **Vedere** (8): `vista-griglia`, `vista-elenco`, `vista-colonne`, `vista-dettagli`, `dividi`, `pannello`, `schede`, `presenta`
- **Media** (16): `riproduci`, `pausa`, `ferma`, `precedente`, `successivo`, `casuale`, `ripeti-brani`, `volume`, `volume-basso`, `muto`, `microfono`, `microfono-spento`, `fotocamera`, `videocamera`, `registra`, `radio`
- **Parlare** (11): `chiama`, `riaggancia`, `messaggio`, `posta`, `invia`, `rispondi`, `inoltra`, `persona`, `persone`, `aggiungi-persona`, `contatti`
- **Tempo e luce** (9): `orologio`, `sveglia`, `cronometro`, `timer`, `calendario`, `sole`, `luna`, `alba`, `tramonto`
- **Stato** (21): `batteria`, `batteria-scarica`, `batteria-carica`, `segnale`, `segnale-debole`, `wifi`, `wifi-assente`, `bluetooth`, `aereo`, `campana`, `silenzio`, `sincronizza`, `aggiornamento`, `scudo`, `chiave`, `spegni`, `fatto`, `riuscito`, `avviso`, `errore`, `che-cose`
- **Sistema** (11): `indice`, `orizzonte`, `tavoli`, `finestra`, `pannello-rapido`, `foglio-del-giorno`, `cartellino`, `vassoio`, `diario`, `impostazioni`, `comandi`
- **Luoghi e file** (26): `casa`, `scrivania`, `documenti`, `immagini`, `musica`, `filmati`, `cartella`, `file`, `testo`, `codice`, `archivio`, `pacchetto`, `griglia`, `scena`, `disco`, `chiavetta`, `rete`, `server`, `caratteri`, `dizionario`, `globo`, `bussola`, `calcolatrice`, `terminale`, `anteprima`, `dado`
- **Dispositivi** (9): `schermo`, `tastiera`, `mouse`, `pad`, `croce`, `telefono`, `tablet`, `tastierino`, `cuffie`

![Prove](../design/manuale/tavole/10-prove-icone.png)

**Prove** (tavola 10): ogni segno a 12, 16, 20, 24, 32 e 48 punti; su carta, incavo, accento, sera, notte e contrasto alto; a un bit per punto, disegnato a bordi netti e acceso se coperto almeno a metà (Game Boy, inchiostro elettronico). Quattro segni non passavano e sono stati ridisegnati: `scrivania` (sembrava una A), `orizzonte` (macchia a 16), `schede` (uguale alla cartella), `fatto` (troppo leggero). A 12 punti `bussola` e `regola` lasciano il posto alla parola.

### 6.3 Tessere

Una tessera di carta 40×40 su 48 (angolo 22%), col segno dell'app ingrandito una volta e mezza in inchiostro e una macchia del pigmento della famiglia spostata di mezzo punto, come una stampa a due passaggi. Di notte la carta è blu e l'inchiostro chiaro; il pigmento resta. Sotto i 24 punti l'app si mostra col suo segno, senza tessera. Misure: 32 (tastierino), 48 (scrivania), 64 (telefono, TV).

- **sabbia**: File, Testo, Documenti, Griglia, Scena, Dizionario, Caratteri
- **lago**: Telefono, Messaggi, Posta, Contatti, Browser
- **salvia**: Calendario, Orologio, Calcolatrice, Strumenti
- **glicine**: Foto, Musica, Anteprima, Fotocamera, Studio, Giochi
- **ardesia**: Impostazioni, Terminale, Dischi, Server, Installa, Cestino, Informazioni, Aiuto

Un **gioco** può riempire la tessera con la sua illustrazione; forma, bordo e margine restano. Un'**app di altri sistemi** (Linux, Android, Windows) mette la sua icona al 70% su una tessera di carta, col segno del cuscinetto nell'angolo.

![Tessere](../design/manuale/tavole/11-tessere.png)

### 6.4 File e cartelle

Ogni file è un foglio con l'angolo piegato: l'angolo prende il pigmento della famiglia, il segno dice il tipo; l'estensione non si scrive sull'icona. A 16 punti il file è solo il suo segno; da 64 in su immagini, PDF e documenti mostrano la prima pagina dentro lo stesso foglio. Le cartelle sono di sabbia, col segno del posto.

| File | Pigmento | Segno |
|---|---|---|
| Documento (.hdoc, .docx, .odt) | sabbia | testo |
| Testo (.txt, .md) | sabbia | testo |
| Foglio di calcolo (.ods, .xlsx) | sabbia | griglia |
| Presentazione (.odp, .pptx) | sabbia | scena |
| Immagine | glicine | immagini |
| Audio | glicine | musica |
| Video | glicine | riproduci |
| PDF | glicine | anteprima |
| Contatto (.vcf) | lago | persona |
| Evento (.ics) | salvia | calendario |
| Codice | ardesia | codice |
| Archivio (.zip, .tar) | ardesia | archivio |
| Pacchetto (.hpk) | ardesia | pacchetto |
| Sconosciuto | ardesia | che-cose |

Cartelle: Cartella, Casa, Scrivania, Documenti, Scaricati, Immagini, Musica, Filmati, Giochi.

![File e cartelle](../design/manuale/tavole/12-fogli.png)

## 7. Componenti

Ogni componente esiste in quattro misure con gli stessi nomi: scrivania (riga 26, pulsante 28, segno 16), tocco (44, 44, 24), tastierino (22, 22, 16, angolo 3), TV (48, 48, 24). Gli stati sono sempre cinque: riposo, passaggio (velo), premuto (velo più forte), fuoco (anello d'inchiostro di 2 punti staccato di 2; 3 e 3 sulla TV), spento (inchiostro spento, filo leggero).

**Azioni** (tavola 13). Il pulsante è una parola su carta viva con un filo. *Principale*: al più uno per foglio, colore dell'accento. *Normale*. *Quieto*: senza filo, nelle barre. *Grave*: testo e filo del sigillo, per ciò che non si annulla; il fuoco parte da «Annulla». Il verbo dice cosa succede («Svuota il Cestino», non «OK»). Posto fisso: sulla scrivania «Annulla» a sinistra e il verbo a destra; sul telefono il verbo sta in basso; sul tastierino sul tasto OK; sulla console su A. Un segno senza parola ha il cartellino (nome e tasto) dopo mezzo secondo.

**Campi e scelte** (tavola 14). Il campo è carta viva col filo forte; scrivendo il filo diventa d'inchiostro, doppio. Etichetta sopra, aiuto ed errore sotto con un segno. L'errore compare quando lasci il campo, dice cosa fare e non dà la colpa. Il testo d'esempio non sostituisce mai l'etichetta. Cerca è una pillola incavata con Esc a destra. L'interruttore vale subito (34×20); la casella vale quando confermi; la scelta tonda è una fra al più cinque; il cursore mostra il valore in numeri e va a passi del 5% (1% con Maiusc); i segmenti scelgono una vista.

**Elenchi e menu** (tavola 15). Riga con segno, parola e a destra un dato in inchiostro 3. Scelta viva (accento) quando il foglio è davanti, scelta morbida (velo) quando è dietro. Menu del tasto destro: fila di segni in cima (Taglia, Copia, Incolla, Rinomina, Invia a, Cestino), poi solo parole; «Apri» in cima in grassetto, «Proprietà» in fondo, al più 12 voci, sottomenu con ›; le voci spente restano. Il ☰ mette in cima al più 4 frequenti e in fondo «Cerca un comando…». Col dito: righe da 44, lettere guida, iniziali sull'avatar.

**Il foglio** (tavola 16). Nove parti, sempre negli stessi posti: angolo piegato (posa il foglio), linguetta (segno e titolo con le grazie; si trascina, un clic apre il foglietto), zona libera (fino a tre verbi, oppure le schede, oppure Cerca), ☰, sigillo (chiude e sigilla; × al passaggio; tenuto 0,4 s apre il menu del foglio; pieno quando l'app non risponde), barra degli strumenti (incavata, 36), laterale (200, incavata), contenuto (carta, margine 16), riga in fondo (tasti usati, eco, stato). Un fascicolo tiene più fogli in una cornice: al più sei linguette, poi «+N». La domanda si usa solo per ciò che non si annulla: titolo come domanda, poi la conseguenza, poi «Annulla» e il verbo grave.

**Avvisi e stato** (tavola 17). Biglietto: chi, cosa, al più due verbi; se chiede qualcosa resta, gli altri passano nel Diario dopo 6 s; l'allarme ha il filo del sigillo ed è il solo che suona. «Annulla» al posto delle domande, per 8 s (poi Ctrl+Z). Il cartellino pende dal bordo dello schermo finché dura la cosa insolita (microfono, fotocamera, schermo registrato, app ferma). Distintivo d'inchiostro = cose nuove, del sigillo = serve te, punto = è cambiato qualcosa. Etichette a pillola. Avatar con le iniziali su sabbia. Attesa: se non si sa quanto manca, i tre versi del logo (5, 7, 5) si riempiono uno dopo l'altro; se si sa, la barra e il tempo in parole.

**Superfici del sistema** (tavola 18). Quattro cose sono sempre del sistema: barra in alto (tavolo, ora, stato e pannello rapido), Orizzonte in basso (una linguetta di carta per ogni foglio; a sinistra l'Indice e i preferiti, a destra il Cestino), Indice (categorie in fila, voci in colonna; si apre con Super, col suo segno o tenendo B sul pad) e Cerca (scrivendo nell'Indice: app, file, comandi dei menu e voci delle Impostazioni, con le lettere trovate in grassetto e il primo risultato già scelto).

**Pannello rapido, ritagli, comandi delle forme piccole** (tavola 19). Il pannello rapido tiene sei caselle (Wi-Fi, Bluetooth, Non disturbare, Notte, Aereo, Cattura), luminosità, volume e batteria. I ritagli sono pezzi di un'app posati sul tavolo in quattro taglie fisse: piccolo 160×160, largo 340×160, grande 340×340, riga 340×72; angolo 10 e alone corto. Il tastierino ha tre tasti funzione in fondo (sinistro ☰, centro OK = Conferma, destro Indietro); la console la riga del pad (A Conferma, B Indietro, Start ☰, Select Cerca, L e R passano da un foglio all'altro); sulla TV il fuoco è un anello d'inchiostro di 3 punti, mai un puntatore.

![Il foglio](../design/manuale/tavole/16-foglio.png)

## 8. Composizioni per forma

| Forma | Tavola | Regole |
|---|---|---|
| Scrivania 1280×800 | 20 | Fogli liberi sul tavolo; menu vicino all'oggetto; ritagli posati; luce dell'ora nel cielo e negli aloni. |
| Telefono 360×780 | 21 | Un foglio alla volta; Inizio = il tavolo con ritagli e file posati, nessuna pagina di icone; intestazione 52 con titolo grande; i tre verbi scendono nella barra dei verbi (56) sopra l'Orizzonte; ☰ sale dal basso sopra un velo; Indietro = scorrere dal bordo sinistro. |
| Tablet 1024×720 | 22 | Al più due fogli affiancati e fermi; misure del dito; i verbi tornano nell'intestazione. Con tastiera e mouse diventa scrivania. |
| Tastierino 240×320 e Game Boy 240×160 | 23 | Niente puntatore: frecce, OK, Indietro. Menu a icone (tre per riga) o a elenco; scrittura coi tocchi ripetuti; sul Game Boy segni a 12 e 16 e niente tessere. Sul tastierino «Rubrica» si chiama «Contatti», come dappertutto. |
| TV e console 960×540 | 24 | Tutto in un foglio dentro il 5% di margine sicuro; testo 20, righe 48; fuoco d'inchiostro di 3 punti; a destra l'anteprima della voce col fuoco; riga del pad in fondo. |
| Terminale 80×24 | 25 | La scrivania intera in caratteri: stessi fogli, menu e Orizzonte. Ctrl+Spazio fa da Super, F10 ☰, Maiusc+F10 menu dell'oggetto. Il colore non basta: la scelta ha anche ›, il sigillo è ×. Sulla seriale viaggiano solo le celle cambiate. |

![Scrivania](../design/manuale/tavole/20-scrivania.png)
![Telefono](../design/manuale/tavole/21-telefono.png)

## 9. Scrittura

Il sistema parla come una persona gentile e precisa: dà del tu, usa frasi brevi, dice cosa succede e cosa puoi fare. Non dà la colpa, non esulta, non usa sigle.

| Caso | Così | Non così |
|---|---|---|
| Errore | «Non trovo la chiavetta. È ancora collegata?» [Riprova] | «Errore 0x80070015: dispositivo non pronto.» |
| Vuoto | «Nessun messaggio. Quelli nuovi arrivano qui.» [Scrivi a qualcuno] | «Nessun elemento da visualizzare.» |
| Fatto | «Sigillato alle 12:45.» | «Operazione completata con successo!» |
| Permesso | «Registratore vuole usare il microfono.» [Solo ora] [Sempre] [No] | «Consentire all'applicazione l'accesso al dispositivo di input audio?» |
| Attesa | «Copio 12 file in Chiavetta. Mancano 2 minuti.» | «Attendere prego…» |
| Domanda | «Svuotare il Cestino? I 12 elementi spariranno per sempre.» [Annulla] [Svuota il Cestino] | «Sei sicuro?» [Sì] [No] |

**Le nostre parole**: foglio (non finestra), tavolo (area di lavoro), Orizzonte (dock, barra delle applicazioni), Indice (Start, Launchpad), Cerca, ritaglio (widget), biglietto (notifica), Diario (centro notifiche), «si salva da sola» e «Sigilla una versione» (Salva), sigillo (×), ☰ letto «Menu», pannello rapido, persona (utente), Casa (Home), Scaricati (Download), distintivo (badge), Contatti (anche sul tastierino).

## 10. Accessibilità

Non è una modalità a parte: è com'è fatto tutto il resto. Dieci impegni, ognuno con la sua prova.

| Impegno | Cosa | Prova |
|---|---|---|
| Contrasto | Testo 4,5:1, segni e bordi 3:1, Contrasto alto 7:1. | 204 prove su 6 luci |
| Bersagli | 24 punti col puntatore, 44 col dito, il fuoco sulla TV. | Misure per forma (§4) |
| Tastiera dappertutto | Tab, frecce, Invio ed Esc arrivano ovunque; il fuoco si vede sempre. | Anello di 2 punti, 3:1 |
| Mai solo colore | Ogni stato ha un segno e una parola. | Etichette, biglietti, terminale |
| Testo più grande | Fino al 200%: crescono anche righe e bersagli, i fogli scorrono. | Nessuna parola tagliata |
| Movimento ridotto | Tutte le durate a zero, niente che scorre da solo. | `durata-*` = 0 |
| Lettore di schermo | Ogni segno ha il nome del suo cartellino; l'ordine di lettura è quello del fuoco. | Nomi in `icone.js` |
| Mano sinistra | Tasti del mouse scambiati, pollice a sinistra sul telefono. | Impostazioni › Persone |
| Suoni con parole | Ogni suono ha un biglietto o un cartellino. | Allarme: anche il filo |
| Tempo per leggere | Ciò che chiede qualcosa non sparisce; «Annulla» resta 8 s, poi Ctrl+Z. | `durata-biglietto`, `durata-annulla` |

La simulazione senza rosso e verde (Machado 2009, tavola 27) mostra che sigillo e avviso si somigliano: per questo `bene` è più scuro e ogni stato ha anche segno e parola.

## 11. Dal manuale al codice

| `theme.rs` | Oggi | Nome nuovo | Valore (giorno) |
|---|---|---|---|
| `window` | #FFFDF8 | `carta` | #FFFDF8 |
| `text` | #102139 | `inchiostro` | #102139 |
| `text2` | #646E7C | `inchiostro-2` | #515C6D |
| `text3` | #9CA2A9 | `inchiostro-3` | #646E7C |
| `sep` | #E5E5E3 | `linea` | #E0E0DF |
| `control`, `field` | #FFFFFF | `carta-viva` | #FFFFFF |
| (bordo dei controlli) | — | `linea-forte` | #858D96 |
| `hover` | inchiostro 14/255 | `velo` | inchiostro al 6% |
| `sel_soft` | inchiostro 20/255 | `velo-scelta` | inchiostro al 14% |
| `seal` | #DE7B63 | `sigillo` | #CE715A |
| `red` | #C8553D | `sigillo-testo` | #A75644 |
| `yellow` | #D9A441 | `avviso`, `avviso-testo` | #D9A441, #8B6721 |
| `green` | #5E9B62 | `bene`, `bene-testo` | #327963 |
| `shadow` | alone 110/255 | `alone-foglio`, `alone-menu` | azzurro dell'ora |
| `glass`, `glass_border` | vetro | — | tolti |

Passi, uno per PR, ognuno provato nel kernel (QEMU) prima del merge:

1. **Colori**: i valori nuovi in `Luce::tinte` e nei campi di `Theme`, generati da `tokens.json` (per ogni luce, Notte e Contrasto alto compresi).
2. **Segni**: `Sym` ridisegnati dalla griglia di 16 di `icone.js` (stessi nomi), con le quattro correzioni di §6.2.
3. **Tessere**: `AppIcon` diventa carta, inchiostro e pigmento al posto dei quadrati colorati; file e cartelle come §6.4.
4. **Nomi**: «Rubrica» del tastierino diventa «Contatti».
5. **Grassetto**: valutare Atkinson Hyperlegible Bold (55 KB) al posto di quello ricavato.

## 12. Come si cambia

1. Colori: si cambia `colori.py`, si lancia `python3 design/manuale/colori.py` e la prova deve dire «fallite 0».
2. Icone: si cambia `icone.js`, poi `node design/manuale/esporta.js`.
3. Tavole: si cambia `manuale.html` (o `tavole.js`), poi `node design/manuale/foto.js 1` e si guardano le tavole toccate. Si corregge finché non vanno bene; `foto.js 2` per le immagini da mostrare.
4. Una regola nuova si scrive qui e nella tavola che la mostra, nello stesso PR.
