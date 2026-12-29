# Manuale di design · Carta e luce

Il manuale dice com'è fatto ogni pezzo visibile di HaikuOS: colori, caratteri, spazi, angoli, movimento, icone, componenti e schermate, in tutte le forme (scrivania, telefono, tablet, tastierino, Game Boy, TV e console, terminale). Nasce per il telefono e vale anche per la scrivania, che lo adotta un passo alla volta (§11).

**Seconda versione, 18 dicembre 2026: più decisa.** Chiara di giorno, Luce di sera: dall'alba al tramonto la carta è chiara e calda e la luce è cobalto; dalle 19 alle 6 la carta si fa quasi nera e la luce si accende di ciano. Forme, caratteri (Inter) e posti sono gli stessi a ogni ora.

**Aggiornata il 21 dicembre 2026** con le scelte di Ivan sulla scrivania: i tre comandi del foglio (corallo, ambra, luce), l'intestazione con gli strumenti al centro e il nome a destra, la barra in alto a isole, le isole in basso e le Regolazioni «Cinque, sette, cinque» (§4, §5, §7).

Le 29 tavole in `design/manuale/tavole/` sono la versione da guardare; questo testo è la versione da consultare. Quando i due non vanno d'accordo, vince la fonte da cui nascono entrambi:

| File | Cosa tiene |
|---|---|
| `design/manuale/colori.py` | Genera i colori di ogni luce cercando il contrasto minimo, e la prova (`prova-contrasto.md`). |
| `design/manuale/tokens.json`, `tokens.css` | Tutti i nomi: colori, caratteri, spazi, angoli, aloni, durate, misure. Generati: non si toccano a mano. |
| `design/manuale/icone.js` | 173 segni, 30 tessere, 14 file, 9 cartelle: la sola fonte delle icone. |
| `design/icone/*.svg` | Gli stessi disegni in fogli di simboli SVG (`node design/manuale/esporta.js`). |
| `design/manuale/componenti.css` | I componenti, scritti solo con i nomi. |
| `design/manuale/manuale.html`, `tavole.js`, `tavole.css` | Le tavole; `node design/manuale/foto.js [scala]` le fotografa. |

Lo stesso manuale si sfoglia anche come design system, con i componenti dal vivo in tutte le luci: [HaikuOS · Carta e luce](https://claude.ai/artifact/UL4toGMmxdQytoEtVFzBAR) (gettoni da `tokens.json`, componenti da `componenti.css` e `icone.js`).

![Copertina](../design/manuale/tavole/00-copertina.png)

## 1. Sette principi

Valgono per ogni pixel, in ogni forma. Se due regole sembrano in conflitto, vince il principio più in alto.

1. **Carta e luce.** Fogli su un tavolo, sotto la luce dell'ora: carta calda e cielo dall'alba al tramonto, la Luce scura e accesa di sera. Forme, nomi e posti non cambiano mai.
2. **Familiare, un livello sopra.** Il gesto resta quello che conosci (tasto destro, Ctrl+Z, ×, Super); cambia quello che succede. Ogni gesto nuovo ha sempre anche quello classico.
3. **L'app dichiara, il sistema disegna.** Ogni app dice verbi, avvisi e ritagli come dati; intestazione, menu, barre, avvisi e Cerca li disegna il sistema, uguali dappertutto.
4. **Parole con pochi segni.** Nelle barre segno e parola, nei menu quasi solo parole. Un segno da solo ha sempre il suo nome nel cartellino.
5. **Due colori parlano.** La luce (cobalto, ciano di sera) dice «scelto, qui c'è il fuoco». Il sigillo (corallo) dice «guarda qui»: allarme, app ferma. Mai solo colore: anche forma e parola. Fanno parte a sé i tre comandi del foglio, coi loro colori fissi (§7), e l'ambra della barra in alto, che dice «qualcosa guarda o registra».
6. **Una grammatica, sei forme.** Conferma, Indietro, Menu, Cerca, Sistema: dal tastierino al terminale cambiano le misure, non i nomi né i posti.
7. **Leggero.** Ogni disegno si calcola una volta e torna dalla cache. Niente trasparenze continue, niente ombre ricalcolate, numeri interi.

## 2. Colore

![Tavolozza](../design/manuale/tavole/02-colori.png)

**Quattro nomi fanno l'identità**, ognuno con la voce del giorno e quella della sera: `carta` (#FFFCF7 · #12161D), `inchiostro` (#0D1B2E · #EEF2F6), la **luce** `accento` (cobalto #2B59E8 · ciano #33C8F5: scelta, fuoco, pulsante principale, occhielli) e il `sigillo` (corallo #C03A20 · #FF6A4D, solo l'attenzione). La `sabbia` (#EFCE8C) resta per evidenziatore e cartelle.
**Cinque pigmenti** riempiono le tessere e dicono la famiglia di un'app: sabbia (scrivere e file), lago (parlare), salvia (tempo e strumenti), glicine (guardare e giocare), ardesia (sistema).
**L'accento** di base è la luce; se ne possono scegliere altri cinque (mare, viola, ambra, rosa, inchiostro). Ognuno ha il suo testo sopra (`su-accento-*`) che regge 4,5:1; per le parole color luce c'è `accento-testo`.

### 2.1 Le sei luci

| Luce | Quando | Carattere |
|---|---|---|
| Alba | 6–9 | Carta viva: carta chiara, cielo dal lilla alla pesca |
| Giorno | 9–16 | Carta viva: carta calda, cielo azzurro pieno, luce cobalto (la luce di riferimento) |
| Tramonto | 16–19 | Carta viva: carta più calda, cielo dall'arancio alla crema |
| Sera | 19–6 | Luce: carta quasi nera, inchiostro chiaro, luce ciano, un sole arancio basso nel cielo |
| Notte | scelta | Luce più scura, cielo blu notte con un velo viola |
| Contrasto alto | scelta | carta bianca, inchiostro nero, ogni testo almeno 7:1 |

Ogni luce dà gli stessi nomi con valori suoi; tra due luci c'è una dissolvenza di tre minuti (`durata-luce`). Le app usano solo i nomi, mai un valore.

![Le sei luci](../design/manuale/tavole/03-luci.png)

### 2.2 Regole d'uso

- **Il cielo sta solo dietro ai fogli.** Sul cielo si scrivono solo l'ora grande e la data dell'Inizio, in inchiostro (almeno 4,5:1 in ogni luce); ogni altro testo sta su carta, carta incavata o carta viva.
- **Carta** per il contenuto, **carta incavata** per ciò che sta attorno (barra laterale, strumenti, riga in fondo, Orizzonte), **carta viva** per ciò che si scrive o si preme (campi, pulsanti).
- **Tre inchiostri**: `inchiostro` per il testo, `inchiostro-2` per ciò che accompagna, `inchiostro-3` per metadati e date. `inchiostro-spento` (sotto soglia apposta) solo per ciò che non si può usare.
- **Velo** (`velo`) al passaggio: un velo d'inchiostro, non un colore nuovo. **Scelta morbida** (`accento-velo`): un velo di luce con le parole in `accento-testo`. **Velo sotto** quando un foglio sale dal basso.
- **Sigillo** solo come forma (allarme, distintivo che serve te); come testo si usa `sigillo-testo`. I tre comandi del foglio hanno colori propri, uguali a ogni ora: `comando-chiudi` (corallo #E8482B, × bianca), `comando-riduci` (ambra #FFC61A, riga d'inchiostro), `comando-ingrandisci` (luce #2E6CF6, angoli bianchi), con `-passa` e `-premuto` più profondi e `comando-dietro` grigio sui fogli dietro. L'ambra sulla carta chiara sta a 1,5:1: la riconoscono la riga d'inchiostro (10:1) e il cartellino. Stessa cosa per `avviso`/`avviso-testo` e `bene`/`bene-testo`.
- **La luce di un'app** (Ivan, 22/12/2026): ogni app segue l'ora; in Impostazioni › Aspetto › Luce si fissa chiara o scura, per tutto il sistema o per un'app sola, e le eccezioni stanno lì sotto in elenco, ognuna con la × che torna alla regola. Dove si giudica un'immagine si parte da Scura, a ogni ora: Moviola, Lumen, Fotocamera e, in Foto, l'immagine aperta (la galleria segue l'ora). Nella pagina Colore anche le carte diventano grigi neutri, perché un grigio tinto inganna l'occhio. Diapason segue l'ora.
- **Fuoco** di luce (`fuoco` = `accento`): anello pieno di 2 punti staccato di 2. Ogni accento sceglibile regge almeno 3:1 su carta e carta incavata, quindi l'anello si vede sempre.

### 2.3 La prova del contrasto

Ogni coppia che il manuale usa è misurata in ogni luce (WCAG 2.2): testo almeno 4,5:1, segni e forme almeno 3:1, Contrasto alto 7:1. **314 prove, 0 fallite** (`prova-contrasto.md`, rigenerata da `colori.py`). Il filo attorno a campi, tasti, segmenti e interruttori è leggero per scelta (`linea`, 1,3:1; Ivan, 21/12/2026: «Leggero, com'è oggi»): il controllo lo dicono il fondo, il pomo e la parola. Chi lo vuole netto accende il Contrasto alto, dove `linea` sale a 4,7:1 (di giorno e di sera, come nel sistema).

Cinque colori del codice di oggi (`desk/src/theme.rs`) non passavano sulla carta del giorno e sono corretti:

| Ruolo | Oggi | Rapporto | Nuovo | Rapporto |
|---|---|---|---|---|
| Note, date, metadati | `text3` #9CA2A9 | 2,53 | `inchiostro-3` #636A75 | 5,33 |
| Sigillo come forma | `seal` #DE7B63 | 2,90 | `sigillo` #C03A20 | 5,31 |
| Testo d'errore | `red` #C8553D | 4,28 | `sigillo-testo` #C03A20 | 5,31 |
| Testo d'avviso | `yellow` #D9A441 | 2,21 | `avviso-testo` #88641F | 5,28 |
| Testo «fatto» | `green` #5E9B62 | 3,26 | `bene-testo` #0F7768 | 5,32 |

`bene` vira verso il blu: senza rosso e verde (deuteranopia) il sigillo diventa bruno e il bene grigio-azzurro, e i due si distinguono (§10).

![Prova del contrasto](../design/manuale/tavole/04-contrasto.png)

### 2.4 Tutti i nomi

Valori di Giorno, Sera, Notte e Contrasto alto; Alba e Tramonto sono in `tokens.json`.

| Nome | Giorno | Sera | Notte | Contrasto alto | Uso |
|---|---|---|---|---|---|
| `carta` | #FFFCF7 | #12161D | #0B0E13 | #FFFFFF | Fondo dei fogli (finestre), dei menu e dei biglietti: carta calda di giorno, quasi nero di sera. Ci si scrive con `inchiostro`, `inchiostro-2`, `inchiostro-3`. |
| `carta-incavo` | #F2ECE4 | #1F232A | #191C21 | #F2EEEB | Fondo incavato: barra laterale, barre, riga in fondo, fumetti ricevuti. Di giorno una carta più calda, di sera un tono sopra la carta. Regge gli stessi inchiostri. |
| `carta-viva` | #FFFFFF | #282C33 | #22252A | #FFFFFF | Campi di testo e controlli (di giorno bianco pieno, di sera un tono sopra la carta). Sempre col filo `linea`. |
| `inchiostro` | #0D1B2E | #EEF2F6 | #EEF2F6 | #000000 | Testo principale, titoli, segni e tratti delle icone. Su `carta`, `carta-incavo`, `carta-viva`, e sul cielo solo per l'ora grande e la data. |
| `inchiostro-2` | #505966 | #A6AAAF | #9FA2A7 | #4F4F4F | Testo secondario (sottotitoli, metadati, voci spente da spiegare). Almeno 6:1 su tutte e tre le carte. |
| `inchiostro-3` | #636A75 | #91959A | #8A8D92 | #4F4F4F | Note e suggerimenti (segnaposto, tasti nella riga in fondo, didascalie). Almeno 4,6:1 su tutte e tre le carte: è il tono più chiaro ammesso per il testo. |
| `inchiostro-spento` | #A6A9AD | #4E5258 | #4A4E52 | #949494 | Solo controlli spenti (esenti da WCAG 1.4.3): un verbo spento dice sempre perché nel cartellino. |
| `linea` | #E0DFDD | #2F3339 | #292C31 | #737373 | Il filo, uno solo e leggero: contorno di fogli, menu, domande e isole, di campi, tasti, segmenti e interruttori, filetti tra righe e zone. Col Contrasto alto è netto, almeno 3:1. |
| `linea-forte` | #848990 | #696D72 | #64676C | #6C6C6C | Una linea che si deve vedere da sola, senza parola né fondo: la maniglia di ciò che sale dal basso, gli assi e le tacche di un disegno. Almeno 3:1 su `carta` e `carta-incavo`. Mai attorno ai controlli, che hanno `linea`. |
| `sigillo` | #C03A20 | #FF6A4D | #FF6A4D | #A8260E | Corallo: solo ciò che chiede attenzione (allarme, microfono o fotocamera accesi, app che non risponde, la × al passaggio). Forme e segni, mai testo. Almeno 3:1 sulle carte. |
| `sigillo-testo` | #C03A20 | #FF6A4D | #FF6A4D | #99230D | Parole d'attenzione ed errori sulla carta (almeno 4,6:1). Sempre con un segno accanto, mai solo colore. |
| `distintivo` | #C03A20 | #FF6A4D | #FF6A4D | #99230D | Fondo pieno del distintivo d'attenzione (cifra o punto); ci si scrive con `su-distintivo`. |
| `su-distintivo` | #FFFFFF | #12161D | #0B0E13 | #FFFFFF | Cifra sul `distintivo`. |
| `sabbia` | #EFCE8C | #B8955A | #B8955A | #EFCE8C | Evidenziatore del testo, cartelle, terzo verso del logo. Ci si scrive con `su-sabbia`. |
| `su-sabbia` | #102139 | #102139 | #102139 | #102139 | Testo sulla `sabbia`. |
| `bene` | #0F7768 | #3DDC97 | #3DDC97 | #0F7869 | Forma di esito riuscito (spunta, barra piena di un'attività finita). Vira verso il blu: senza rosso e verde il sigillo diventa bruno e il bene grigio-azzurro; di sera è più chiaro del sigillo. |
| `bene-testo` | #0F7768 | #3DDC97 | #3DDC97 | #0F5A4C | Parole di esito riuscito sulla carta, sempre con la spunta. |
| `avviso` | #D9A441 | #F5B83D | #F5B83D | #D9A441 | Forma di avvertenza (triangolo, batteria bassa). Di giorno solo con un bordo o un segno d'inchiostro sopra. |
| `avviso-testo` | #88641F | #F5B83D | #F5B83D | #674B12 | Parole d'avvertenza sulla carta, sempre col triangolo. |
| `pigmento-sabbia` | #C97C14 | #F5B83D | #F5B83D | #C97C14 | Fondo pieno delle tessere (icone delle app), piega e segno dei file: famiglia «sabbia». Mai per testo o controlli. |
| `pigmento-lago` | #2B6FD8 | #33C8F5 | #33C8F5 | #2B6FD8 | Fondo pieno delle tessere (icone delle app), piega e segno dei file: famiglia «lago». Mai per testo o controlli. |
| `pigmento-salvia` | #208F5A | #3DDC97 | #3DDC97 | #208F5A | Fondo pieno delle tessere (icone delle app), piega e segno dei file: famiglia «salvia». Mai per testo o controlli. |
| `pigmento-glicine` | #7653D6 | #B68CFF | #B68CFF | #7653D6 | Fondo pieno delle tessere (icone delle app), piega e segno dei file: famiglia «glicine». Mai per testo o controlli. |
| `pigmento-ardesia` | #5A6A80 | #93A0B2 | #93A0B2 | #5A6A80 | Fondo pieno delle tessere (icone delle app), piega e segno dei file: famiglia «ardesia». Mai per testo o controlli. |
| `su-pigmento` | #FFFFFF | #0A0D12 | #0A0D12 | #FFFFFF | Segno sopra le tessere piene: bianco di giorno, quasi nero di sera. |
| `accento-luce` | #2B59E8 | #33C8F5 | #33C8F5 | #254DCA | Accento sceglibile «luce», quello di base (Impostazioni › Aspetto): pulsante principale, selezione, interruttore acceso, fuoco. Almeno 4,5:1 sulla carta. |
| `su-accento-luce` | #FFFFFF | #12161D | #0B0E13 | #FFFFFF | Testo e segni sopra `accento-luce`. |
| `accento-mare` | #0B7A80 | #2DD4BF | #2DD4BF | #096368 | Accento sceglibile «mare» (Impostazioni › Aspetto): pulsante principale, selezione, interruttore acceso, fuoco. Almeno 4,5:1 sulla carta. |
| `su-accento-mare` | #FFFFFF | #12161D | #0B0E13 | #FFFFFF | Testo e segni sopra `accento-mare`. |
| `accento-viola` | #6A45D0 | #B68CFF | #B68CFF | #623FBF | Accento sceglibile «viola» (Impostazioni › Aspetto): pulsante principale, selezione, interruttore acceso, fuoco. Almeno 4,5:1 sulla carta. |
| `su-accento-viola` | #FFFFFF | #12161D | #0B0E13 | #FFFFFF | Testo e segni sopra `accento-viola`. |
| `accento-ambra` | #A35F00 | #F5B83D | #F5B83D | #834C00 | Accento sceglibile «ambra» (Impostazioni › Aspetto): pulsante principale, selezione, interruttore acceso, fuoco. Almeno 4,5:1 sulla carta. |
| `su-accento-ambra` | #FFFFFF | #12161D | #0B0E13 | #FFFFFF | Testo e segni sopra `accento-ambra`. |
| `accento-rosa` | #C2336F | #FF7AB6 | #FF7AB6 | #A02A5C | Accento sceglibile «rosa» (Impostazioni › Aspetto): pulsante principale, selezione, interruttore acceso, fuoco. Almeno 4,5:1 sulla carta. |
| `su-accento-rosa` | #FFFFFF | #12161D | #0B0E13 | #FFFFFF | Testo e segni sopra `accento-rosa`. |
| `accento-inchiostro` | #0D1B2E | #EEF2F6 | #EEF2F6 | #0D1B2E | Accento sceglibile «inchiostro» (Impostazioni › Aspetto): pulsante principale, selezione, interruttore acceso, fuoco. Almeno 4,5:1 sulla carta. |
| `su-accento-inchiostro` | #FFFFFF | #12161D | #0B0E13 | #FFFFFF | Testo e segni sopra `accento-inchiostro`. |
| `accento-testo` | #2852D4 | #33C8F5 | #33C8F5 | #2145B6 | Testo color luce: occhielli, orari, collegamenti, linguetta scelta. Almeno 5,5:1 sulle carte di giorno, 4,5:1 di sera. |
| `cielo-alto` | #4F8FDB | #1D1A33 | #0D1120 | #4F8FDB | Cielo del tavolo in alto: segue l'ora (viola all'alba, blu di giorno, arancio al tramonto, quasi nero di sera). Ci si scrivono solo l'ora grande e la data, d'inchiostro. |
| `cielo-basso` | #E6EDF0 | #0A0D12 | #05070A | #E6EDF0 | Cielo del tavolo in basso, verso le colline. |
| `cielo-sole` | #FFF6DC | #FF8848 | #5B4BC4 | #FFF6DC | Bagliore del cielo in alto: il sole di giorno, l'ultima luce di sera, la luna di notte. Solo sfondo. |
| `alone` | #2B3F5C | #000000 | #000000 | #000000 | Colore dell'alone sotto fogli, menu e biglietti: l'ombra presa dall'ora di giorno, nera di sera. |
| `comando-chiudi` | #E8482B | #E8482B | #E8482B | #E8482B | Cerchio pieno da 20 dell'intestazione: chiude, con la × bianca. Uguale a ogni ora; al passaggio più profondo, sui fogli dietro grigio. |
| `comando-chiudi-passa` | #CF3A20 | #CF3A20 | #CF3A20 | #CF3A20 | `comando-chiudi` al passaggio del puntatore (150 ms). |
| `comando-chiudi-premuto` | #B32F18 | #B32F18 | #B32F18 | #B32F18 | `comando-chiudi` premuto. |
| `su-comando-chiudi` | #FFFFFF | #FFFFFF | #FFFFFF | #FFFFFF | Segno sopra `comando-chiudi`. |
| `comando-riduci` | #FFC61A | #FFC61A | #FFC61A | #FFC61A | Cerchio pieno da 20 dell'intestazione: riduce, con la riga d'inchiostro (giallo = gira ma non lo vedi); sulla carta chiara regge per la riga (10:1) e il cartellino. Uguale a ogni ora; al passaggio più profondo, sui fogli dietro grigio. |
| `comando-riduci-passa` | #F7B400 | #F7B400 | #F7B400 | #F7B400 | `comando-riduci` al passaggio del puntatore (150 ms). |
| `comando-riduci-premuto` | #DE9A00 | #DE9A00 | #DE9A00 | #DE9A00 | `comando-riduci` premuto. |
| `su-comando-riduci` | #0D1B2E | #0D1B2E | #0D1B2E | #0D1B2E | Segno sopra `comando-riduci`. |
| `comando-ingrandisci` | #2E6CF6 | #2E6CF6 | #2E6CF6 | #2E6CF6 | Cerchio pieno da 20 dell'intestazione: ingrandisce, con due angoli bianchi. Uguale a ogni ora; al passaggio più profondo, sui fogli dietro grigio. |
| `comando-ingrandisci-passa` | #1F58DE | #1F58DE | #1F58DE | #1F58DE | `comando-ingrandisci` al passaggio del puntatore (150 ms). |
| `comando-ingrandisci-premuto` | #1947BB | #1947BB | #1947BB | #1947BB | `comando-ingrandisci` premuto. |
| `su-comando-ingrandisci` | #FFFFFF | #FFFFFF | #FFFFFF | #FFFFFF | Segno sopra `comando-ingrandisci`. |
| `comando-dietro` | #898C90 | #9FA3A8 | #9DA1A5 | #83817F | I tre cerchi sui fogli dietro: grigi, col segno color carta (`su-comando-dietro`). |
| `su-comando-dietro` | #FFFCF7 | #12161D | #0B0E13 | #FFFFFF | Segno sopra `comando-dietro`. |
| `accento` | {accento-luce} | {accento-luce} | {accento-luce} | {accento-luce} | Accento di base, la luce: cobalto di giorno, ciano di sera. Cambia se la persona sceglie un altro accento. |
| `su-accento` | {su-accento-luce} | {su-accento-luce} | {su-accento-luce} | {su-accento-luce} | Testo sopra `accento` (pulsante principale, selezione piena). |
| `fuoco` | {accento} | {accento} | {accento} | {accento} | Anello del fuoco da tastiera e pad: 2 punti pieni color luce, staccato 2 punti dal controllo; almeno 3:1 su ogni carta. |
| `accento-velo` | rgba(43,89,232,.12) | rgba(51,200,245,.16) | rgba(51,200,245,.16) | rgba(37,77,202,.12) | Fondo morbido della cosa scelta: luogo aperto, linguetta attiva, foglio davanti nelle isole, file scelto, scelta rapida spenta al passaggio. |
| `velo` | rgba(13,27,46,.06) | rgba(238,242,246,.10) | rgba(238,242,246,.10) | rgba(0,0,0,.06) | Passaggio del puntatore su righe e pulsanti quieti. |
| `velo-scelta` | rgba(13,27,46,.14) | rgba(238,242,246,.22) | rgba(238,242,246,.22) | rgba(0,0,0,.14) | Selezione non a fuoco (riga scelta in un elenco che non ha il fuoco). |
| `selezione` | rgba(43,89,232,.25) | rgba(51,200,245,.32) | rgba(51,200,245,.32) | rgba(37,77,202,.25) | Testo scelto, sotto le parole che restano d'inchiostro: campi, documenti, Terminale, pagine web. Senza fuoco diventa `velo-scelta`. |
| `trovato` | rgba(217,164,65,.43) | rgba(245,184,61,.43) | rgba(245,184,61,.43) | rgba(217,164,65,.43) | Ogni occorrenza trovata da Cerca; quella dove sei è `avviso` pieno con l'inchiostro sopra. |
| `velo-sotto` | rgba(13,27,46,.28) | rgba(0,0,0,.6) | rgba(0,0,0,.6) | rgba(0,0,0,.28) | Sotto un foglio che sale e chiede tutta l'attenzione (☰ e domande sul telefono). Mai sulla scrivania. |
| `velo-vetro` | rgba(255,252,247,.55) | rgba(18,22,29,.65) | rgba(11,14,19,.65) | rgba(255,255,255,1) | Il velo di carta sullo sfondo sfocato, quando l'Indice aperto si apre dalle isole trasparenti; ci si scrive solo con `inchiostro`. Col contrasto alto è carta piena. |

### 2.5 Terminale e Game Boy

Il terminale usa 16 colori ANSI ricavati dagli stessi nomi (0 inchiostro, 1 sigillo, 2 bene, 3 avviso, 4 luce per la scelta, 5 viola, 6 mare, 7 carta incavata, 8 inchiostro 3, 9–14 le stesse più leggibili, 15 carta), in versione giorno e notte. Il Game Boy Advance ha 15 bit per colore (BGR555): ogni colore ha il suo valore a 15 bit in `prova-contrasto.md`.

## 3. Caratteri

![Caratteri](../design/manuale/tavole/05-caratteri.png)

| Voce | Carattere | Per |
|---|---|---|
| Titoli e testo | Inter | Tutta l'interfaccia, in tre pesi: 200 per l'ora e i numeri grandi, 400 il testo, 600 titoli, occhielli e la sola cosa forte di un gruppo. Mai tutto maiuscolo, tranne gli occhielli. |
| Codice | JetBrains Mono | Terminale, percorsi, valori esatti. Legature spente. |
| Lettura | Source Serif 4 | Solo dentro i documenti da leggere a lungo (Documenti, Anteprima, Dizionario), mai nell'interfaccia. |

Inter è un solo file variabile (856 KB in `fonts/Inter/`): i pesi si scelgono, non si ricavano. Le cifre dell'ora e dei numeri grandi si usano a larghezza fissa (`tabular-nums`), così non ballano. Il corsivo non si usa. Grassetto: una sola cosa per gruppo («Apri» in cima al menu, il nome scelto). L'**occhiello** è l'etichetta in maiuscolo spaziato (+0,12 em) color luce, con una riga sotto: sta sopra gruppi, ritagli e barre laterali. Corpi minimi: scrivania 11, telefono 13, tastierino 11, TV 16.

**Una scala sola** (Ivan, 21/12/2026: «una coerenza profonda di dimensione, grassetti, colori»; tavola `design/banco/testi.html`, fatta di foto del sistema vero). Nella cornice del foglio e nel sistema si usano solo **testo 13** e **nota 11**. Testo è tutto ciò che si legge: nome del foglio, casella di Cerca, nomi dei file e della barra laterale, voci dei menu, valori, percorso, ora, fogli nelle isole in basso; nota è ciò che accompagna: tasti, etichette sopra i valori, conteggi, cartellini, occhielli, riga in fondo. I titoli 15, 19 e 26 stanno solo dentro il contenuto, il 44 per l'ora e i numeri grandi. Pesi: 400 o 600, niente vie di mezzo; 600 per una cosa sola per gruppo, quella davanti (il nome del foglio, la cartella dove sei, «Apri», il foglio davanti in basso). Le app chiedono `stile::corpo` e `stile::nota`, mai un numero: cambiando la scala cambiano tutte. Colori del testo: inchiostro per ciò che si legge, inchiostro 2 per le frasi intorno (stato, eco, spiegazioni), inchiostro 3 per gli aiuti (segnaposto, l'app dopo il punto, tasti, etichette, conteggi), spento per ciò che ora non si può usare, luce per dove si va (occhielli, scelta, collegamenti). Un **collegamento** ha la misura del testo intorno; dentro una frase ha anche un filo sotto, così si vede senza colori. Nei menu e nei cartellini i tasti si scrivono senza + («Ctrl C»); nelle frasi col + (Ctrl+C).

**Scrivania**

| Stile | Corpo / riga | Peso | Carattere | Uso |
|---|---|---|---|---|
| `scr-display` | 44/44 | 200 -0,04em | Inter | Ora e numeri grandi: ritaglio dell'ora, Foglio del giorno, batteria. |
| `scr-titolo-1` | 26/32 | 600 | Inter | Titolo di una pagina (pannello delle Impostazioni, primo avvio). |
| `scr-titolo-2` | 19/26 | 600 | Inter | Titolo di sezione dentro un foglio. |
| `scr-titolo-3` | 15/20 | 600 | Inter | Titolo di un gruppo dentro il contenuto, titoli dei biglietti. Il nome del foglio nell'intestazione è testo forte (13/600). |
| `scr-testo` | 13/20 | 400 | Inter | Testo dell'interfaccia: voci, etichette, elenchi. |
| `scr-testo-forte` | 13/20 | 600 | Inter | Una sola cosa per gruppo: «Apri» in cima al menu, il nome scelto. |
| `scr-nota` | 11/16 | 400 | Inter | Metadati, tasti, didascalie, riga in fondo. |
| `scr-occhiello` | 11/16 | 600 0,12em, maiuscolo | Inter | Occhiello sopra un gruppo, un ritaglio o una barra laterale: color luce, con la riga sotto (nelle isole senza riga). |
| `scr-codice` | 13/20 | 400 | JetBrains Mono | Terminale, Testo per il codice, percorsi. |

**Telefono e tablet**

| Stile | Corpo / riga | Peso | Carattere | Uso |
|---|---|---|---|---|
| `tel-display` | 104/100 | 200 -0,04em | Inter | L'ora grande dell'Inizio, sul cielo. |
| `tel-titolo-1` | 30/36 | 600 | Inter | Titolo grande dell'app in cima al foglio. |
| `tel-titolo-2` | 20/26 | 600 | Inter | Titolo di sezione e dei ritagli. |
| `tel-testo` | 16/22 | 400 | Inter | Testo delle righe, dei fumetti e dei pulsanti. |
| `tel-nota` | 13/18 | 400 | Inter | Seconda riga, metadati. |
| `tel-occhiello` | 11/16 | 600 0,12em, maiuscolo | Inter | Occhiello dei ritagli e dei gruppi. |

**Tastierino**

| Stile | Corpo / riga | Peso | Carattere | Uso |
|---|---|---|---|---|
| `tas-ora` | 48/48 | 300 -0,04em | Inter | Ora dello standby a 240×320 (300: più sottile non regge i pixel). |
| `tas-titolo` | 15/18 | 600 | Inter | Titolo della schermata. |
| `tas-testo` | 13/16 | 400 | Inter | Righe e tasti funzione. |
| `tas-nota` | 11/14 | 400 | Inter | Seconda riga e barra di stato. |

**TV e console**

| Stile | Corpo / riga | Peso | Carattere | Uso |
|---|---|---|---|---|
| `tv-display` | 96/96 | 200 -0,04em | Inter | Ora e numeri a tre metri. |
| `tv-titolo-1` | 36/44 | 600 | Inter | Titolo a tre metri (base 960×540). |
| `tv-titolo-2` | 28/34 | 600 | Inter | Sezione. |
| `tv-testo` | 20/28 | 400 | Inter | Voci col fuoco. |
| `tv-nota` | 16/22 | 400 | Inter | Riga dei tasti del pad. |

**Lettura**

| Stile | Corpo / riga | Peso | Carattere | Uso |
|---|---|---|---|---|
| `let-testo` | 17/28 | 400 | Source Serif 4 | Solo dentro i documenti (Documenti, Anteprima, Dizionario): le grazie per leggere a lungo, mai nell'interfaccia. |

**Come si scrive**: virgolette basse «…» (alte “…” dentro), apostrofo tipografico ’, puntini come un carattere (…), lineetta negli intervalli (9–16), due punti nelle ore (17:16), virgola decimale e punto delle migliaia (4,5 MB · 1.240 file), date come «17 dicembre 2026» o «17/12», tasti coi nomi italiani uniti dal + (Ctrl+Maiusc+T), maiuscola solo all'inizio («Salva come…»).

## 4. Spazi, griglie e misure

![Spazi e griglie](../design/manuale/tavole/06-spazi.png)

Tutto si misura in multipli di 4 punti (con 2 per gli scarti minimi): `spazio-2`, `-4`, `-8` (l'unità), `-12` (dentro pulsanti e campi), `-16` (margine del foglio), `-24` (tablet, tra sezioni), `-32`, `-48` (TV), `-64`.

| Altezze | Scrivania | Telefono, tablet | Tastierino | TV, console | Terminale |
|---|---|---|---|---|---|
| Riga di elenco e menu | 32 | 44 | 22 | 48 | 1 cella |
| Intestazione del foglio | 40 | 52 | 20 | 48 | 1 cella |
| Comandi del foglio | 20, passo 25 | 22 sul tablet, nessuno sul telefono | — | — | — |
| Barra di sistema | 30 (isole 26) | 28 | 14 | — | 1 cella |
| Orizzonte | 38 (isole 44) | 48 | 22 (tasti funzione) | 48 (riga del pad) | 1 cella |
| Segno | 16 | 24 | 16 | 24–32 | 1 carattere |
| Corpo del testo | 13 | 16 | 13 | 20 | 8×16 |
| Bersaglio minimo | 24 | 44 | un tasto | il fuoco | una cella |

Un bersaglio non è mai più piccolo di 24 punti col puntatore e di 44 col dito, anche quando il disegno è più piccolo: conta il margine invisibile.

**Griglie**: scrivania 1280×800 a 12 colonne (margine 24, intervallo 16); tablet 8 colonne (24, 16); telefono 360×780 a 4 colonne (16, 12); tastierino 240×320 e Game Boy 240×160 a una colonna (6 e 4); TV 960×540 a 12 colonne dentro il 5% di margine sicuro; terminale 80×24 celle da 8×16. Le soglie tra le forme sono quelle di `docs/forme.md` (telefono < 600 punti, tablet 600–840, scrivania ≥ 840).

## 5. Angoli, aloni e movimento

![Angoli, aloni e movimento](../design/manuale/tavole/07-forme.png)

| Angolo | Per |
|---|---|
| 0 | Terminale (celle) e linguette che toccano un bordo. |
| 3 | Tasti disegnati, caselle da spuntare, celle scelte. |
| 6 | L'angolo del fumetto verso chi parla. |
| 8 | Riquadri dentro un'isola o nel contenuto (14 meno 6): file scelti nella griglia, anteprime, campi su più righe, righe a due righe scelte. |
| **14** | Contenitori dentro o sopra il foglio (20 meno 6): isole della barra laterale e dell'ispettore, menu, domande, Indice, biglietti, ritagli, carte del telefono e fogli che salgono dal basso. |
| 18 | Fumetti dei messaggi (l'angolo verso chi parla resta 6). |
| **20** | Il foglio sulla scrivania e sul tablet: concentrico al primo dei tre comandi (centro a 20 dall'angolo, 10 punti di carta intorno). |
| 34 | Le Regolazioni: 12 di margine più 22 dei cerchi da 44, concentrico. |
| 26% | Tessera delle app. |
| **capsula** | Tutto ciò che sta su una riga: pulsanti, campi a una riga, Cerca, segmenti (dentro, capsule concentriche), voci di menu e righe scelte, cartellini, etichette, interruttori, isole della barra in alto e in basso. La curva è metà dell'altezza, in ogni forma (anche tastierino e TV). |
| tondo | I tre comandi del foglio, i tasti tondi dell'intestazione, Invia, avatar e punti. |

**Due famiglie** (Ivan, 21/12/2026, «capsule ovunque»): i contenitori sono concentrici, ognuno con la curva di chi lo tiene meno la distanza dal suo bordo (foglio 20, isole e menu 14, riquadri 8); ciò che sta su una riga è una capsula. Non ci sono altri angoli per i controlli.

**Livelli**: tre e basta. Il foglio davanti ha il suo alone, profondo (`alone-foglio`); quello dietro, i menu, i biglietti e i ritagli uno corto (`alone-menu`, `alone-tessera`). Il filo è lo stesso per tutti, leggero (`linea`): davanti niente cornici di luce (Ivan, 21/12/2026), si riconosce dall'alone, dai tre cerchi colorati e dal nome d'inchiostro (dietro cerchi, nome e strumenti sono grigi, `inchiostro-3`, e la scelta un velo di luce), e l'anello di luce resta il segno del fuoco. Di giorno l'alone prende il colore dell'ora (blu notte, prugna all'alba, bruno al tramonto); di sera e di notte è nero, perché sul nero un alone colorato sembra una macchia. Ogni alone si disegna una volta sola.

| Durata | Valore | Cosa |
|---|---|---|
| `durata-passaggio` | 80 ms | Velo al passaggio del puntatore. |
| `durata-apertura` | 260 ms | Il foglio cresce dall'icona: apertura e ritorno. |
| `durata-posa` | 120 ms | Il foglio se ne va: chiusura. |
| `durata-comandi` | 150 ms | I tre comandi al passaggio: colore più profondo, il segno si muove, avanti e indietro. |
| `durata-foglio` | 200 ms | Fogli che salgono: Indice, menu del telefono, biglietti; l'isola dell'app che si allunga; le Regolazioni che scendono. |
| `durata-pagina` | 420 ms | L'Indice aperto: le tre isole crescono e si saldano in una pagina; per chiudersi 300 ms. |
| `durata-tenere` | 400 ms | Tenere premuto: sigillo, Conferma, tocco lungo. |
| `durata-eco` | 3 s | Eco del verbo nella riga in fondo. |
| `durata-biglietto` | 6 s | Un biglietto che non chiede niente passa nel Diario. |
| `durata-annulla` | 8 s | Biglietto «Annulla» dopo una chiusura o il Cestino. |
| `durata-luce` | 180 s | Dissolvenza tra due luci. |

Cosa arriva rallenta alla fine, cosa va via accelera, la luce scorre lineare. Niente molle, rimbalzi o zoom, con una eccezione (Ivan, 28/12/2026): **il foglio cresce dall'icona** che hai premuto, da trasparente a pieno, con un piccolo rimbalzo in fondo, e ci torna quando lo riduci. Con Movimento «calmo» dura 180 ms e non rimbalza. Si muovono solo rettangoli già disegnati. **Cambiando misura** (ingrandito, affiancato, rilasciato sul bordo, tornato com'era) il foglio non salta: scivola dalla cornice vecchia a quella nuova nel tempo dell'apertura, senza rimbalzo. **Riduci il movimento** porta tutte le durate a zero; la luce cambia lo stesso, a scatti di un minuto.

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

### 6.2 I 171 segni

Il nome è la chiave nel codice e la parola del cartellino (tavola 09).

- **Muoversi** (16): `indietro`, `avanti`, `su`, `giu`, `freccia-sinistra`, `freccia-destra`, `freccia-su`, `freccia-giu`, `chiudi`, `menu`, `cerca`, `schermo-intero`, `esci-schermo-intero`, `angolo`, `sigillo`, `sigillo-chiudi`
- **Verbi** (39): `apri`, `apri-con`, `nuovo`, `aggiungi`, `togli`, `taglia`, `copia`, `incolla`, `rinomina`, `invia-a`, `cestino`, `info`, `annulla`, `ripeti`, `modifica`, `sigilla`, `stampa`, `aggiorna`, `ruota-sinistra`, `scarica`, `carica`, `allega`, `cattura`, `ordina`, `filtra`, `preferito`, `zoom-avanti`, `zoom-indietro`, `ritaglia`, `regola`, `mostra`, `nascondi`, `blocca`, `sblocca`, `collegamento`, `posizione`, `etichetta`, `nuova-cartella`, `penna`
- **Vedere** (9): `vista-griglia`, `vista-elenco`, `vista-colonne`, `vista-dettagli`, `dividi`, `pannello`, `ispettore`, `schede`, `presenta`
- **Media** (20): `riproduci`, `pausa`, `ferma`, `precedente`, `successivo`, `passo-indietro`, `passo-avanti`, `entrata`, `uscita`, `casuale`, `ripeti-brani`, `volume`, `volume-basso`, `muto`, `microfono`, `microfono-spento`, `fotocamera`, `videocamera`, `registra`, `radio`
- **Parlare** (11): `chiama`, `riaggancia`, `messaggio`, `posta`, `invia`, `rispondi`, `inoltra`, `persona`, `persone`, `aggiungi-persona`, `contatti`
- **Tempo e luce** (9): `orologio`, `sveglia`, `cronometro`, `timer`, `calendario`, `sole`, `luna`, `alba`, `tramonto`
- **Stato** (21): `batteria`, `batteria-scarica`, `batteria-carica`, `segnale`, `segnale-debole`, `wifi`, `wifi-assente`, `bluetooth`, `aereo`, `campana`, `silenzio`, `sincronizza`, `aggiornamento`, `scudo`, `chiave`, `spegni`, `fatto`, `riuscito`, `avviso`, `errore`, `che-cose`
- **Sistema** (11): `indice`, `orizzonte`, `tavoli`, `finestra`, `pannello-rapido`, `foglio-del-giorno`, `cartellino`, `vassoio`, `diario`, `impostazioni`, `comandi`
- **Luoghi e file** (26): `casa`, `scrivania`, `documenti`, `immagini`, `musica`, `filmati`, `cartella`, `file`, `testo`, `codice`, `archivio`, `pacchetto`, `griglia`, `scena`, `disco`, `chiavetta`, `rete`, `server`, `caratteri`, `dizionario`, `globo`, `bussola`, `calcolatrice`, `terminale`, `anteprima`, `dado`
- **Dispositivi** (9): `schermo`, `tastiera`, `mouse`, `pad`, `croce`, `telefono`, `tablet`, `tastierino`, `cuffie`

![Prove](../design/manuale/tavole/10-prove-icone.png)

**Prove** (tavola 10): ogni segno a 12, 16, 20, 24, 32 e 48 punti; su carta, incavo, accento, sera, notte e contrasto alto; a un bit per punto, disegnato a bordi netti e acceso se coperto almeno a metà (Game Boy, inchiostro elettronico). Quattro segni non passavano e sono stati ridisegnati: `scrivania` (sembrava una A), `orizzonte` (macchia a 16), `schede` (uguale alla cartella), `fatto` (troppo leggero). A 12 punti `bussola` e `regola` lasciano il posto alla parola.

### 6.3 Tessere

Una tessera piena 40×40 su 48 (angolo 26%) nel pigmento della famiglia, col segno dell'app ingrandito una volta e mezza in bianco e una macchia più scura spostata di mezzo punto, come una stampa a due passaggi. Di sera i pigmenti si accendono, il segno diventa nero e la macchia più chiara. Sotto i 24 punti l'app si mostra col suo segno, senza tessera. Misure: 32 (tastierino), 48 (scrivania), 64 (telefono, TV).

- **sabbia**: File, Testo, Documenti, Griglia, Scena, Dizionario, Caratteri
- **lago**: Telefono, Messaggi, Posta, Contatti, Browser
- **salvia**: Calendario, Orologio, Calcolatrice, Strumenti
- **glicine**: Foto, Musica, Anteprima, Fotocamera, Studio, Giochi, Diapason, Moviola
- **ardesia**: Impostazioni, Terminale, Dischi, Server, Installa, Cestino, Informazioni, Aiuto

Un **gioco** può riempire la tessera con la sua illustrazione; forma, bordo e margine restano. Un'**app di altri sistemi** (Linux, Android, Windows) mette la sua icona al 70% su una tessera chiara, col segno del cuscinetto nell'angolo.

![Tessere](../design/manuale/tavole/11-tessere.png)

### 6.4 File e cartelle

Ogni file è un foglio con l'angolo piegato: angolo e segno prendono il pigmento della famiglia, il segno dice il tipo; l'estensione non si scrive sull'icona. A 16 punti il file è solo il suo segno; da 64 in su immagini, PDF e documenti mostrano la prima pagina dentro lo stesso foglio. Le cartelle sono d'ambra, col segno del posto.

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

Ogni componente esiste in quattro misure con gli stessi nomi: scrivania (riga 32, pulsante 28, segno 16), tocco (44, 44, 24), tastierino (22, 22, 16, angolo 3), TV (48, 48, 24). Gli stati sono sempre cinque: riposo, passaggio (velo), premuto (velo più forte), fuoco (anello di luce di 2 punti staccato di 2 e concentrico; 3 e 3 sulla TV; nei campi è il filo stesso che diventa di luce, doppio), spento (inchiostro spento, filo leggero). Li disegna il sistema: l'app dice che controllo è e il suo valore, il sistema sa dov'è il puntatore e chi ha il fuoco. Com'è oggi il sistema vero contro questa regola: tavola `design/banco/controlli.html`.

**Azioni** (tavola 13). Il pulsante è una capsula: una parola su carta viva con un filo. *Principale*: al più uno per foglio, colore dell'accento. *Normale*. *Quieto*: senza filo, nelle barre. *Grave*: testo e filo del sigillo, per ciò che non si annulla; il fuoco parte da «Annulla». Il verbo dice cosa succede («Svuota il Cestino», non «OK»). Posto fisso: sulla scrivania «Annulla» a sinistra e il verbo a destra; sul telefono il verbo sta in basso; sul tastierino sul tasto OK; sulla console su A. Un segno senza parola ha il cartellino (nome e tasto) dopo mezzo secondo. Anche i tasti di un tastierino (la Calcolatrice) sono capsule: cifre su carta viva, operazioni incavate, «=» di luce.

**Campi e scelte** (tavola 14). Il campo a una riga è una capsula di carta viva col filo leggero, lo stesso dei fogli (su più righe un riquadro da 8); scrivendo il filo diventa di luce. Etichetta sopra, anche nei moduli delle domande; aiuto ed errore sotto con un segno. La tendina è un campo a capsula col segno ⌄ a destra e apre un menu (tavola 15) con la voce scelta sotto il puntatore. L'errore compare quando lasci il campo, dice cosa fare e non dà la colpa. Il testo d'esempio non sostituisce mai l'etichetta. Cerca è una pillola incavata, e scrivendo diventa come ogni campo, carta viva col filo di luce pieno; appena c'è del testo, a destra compare la × di **Cancella** (Ivan, 21/12/2026): il segno `chiudi` d'inchiostro 3 in un tondo di 20 concentrico alla fine della capsula, velo al passaggio, cartellino «Cancella il testo · Esc»; un clic toglie tutto e lascia il cursore nella casella. Solo nelle caselle di Cerca, non nei campi dei moduli. L'interruttore vale subito (34×20); la casella vale quando confermi; la scelta tonda è una fra al più cinque; il cursore mostra il valore in numeri e va a passi del 5% (1% con Maiusc); i segmenti, una capsula con dentro capsule concentriche, scelgono una vista (parole da 13, peso 400 anche la scelta). Sono **piatti** (Ivan, 21/12/2026): la parte scelta è di luce, il pomo dell'interruttore è grigio da spento e bianco da acceso, quello del cursore è di luce con un anello di carta; niente ombre sui controlli, le ombre restano a fogli, menu e biglietti.

**Scrivere** (tavola `design/banco/editor.html`, foto del sistema vero). Un modo solo di scrivere, uguale in un campo e in un libro: ogni campo è un documento di una riga. Il **cursore** è una barra di luce di 2 punti alta quanto la riga (nel Terminale un blocco di luce), fermo perché la carta è quieta (lampeggia solo se lo chiedi in Accessibilità); senza fuoco il foglio non lo mostra, il Terminale ne lascia il contorno. La **selezione** è `selezione`, un velo di luce sotto le parole che restano d'inchiostro, a righe intere e angoli dritti; senza fuoco `velo-scelta`. Gesti: un clic mette il cursore, due la parola, tre la riga (il paragrafo nei documenti); Maiusc+clic allunga; trascinare la scelta la sposta, con Ctrl la copia. Tasti: frecce, Ctrl+frecce a parole, Inizio e Fine, con Maiusc scelgono; Backspace e Canc tolgono una lettera, con Alt o Ctrl la parola intera prima o dopo il cursore (Alt come l'Opzione del Mac, Ivan 21/12/2026); Ctrl+A, Ctrl+C, X, V, Ctrl+Z e Maiusc+Ctrl+Z; Super+V il vassoio. **Cerca** sta nel titolo (tavola 16): ogni occorrenza ha `trovato`, quella dove sei `avviso` pieno con l'inchiostro sopra; Invio va alla dopo, Maiusc+Invio alla prima, Esc torna al testo con l'occorrenza scelta; la riga Sostituisci (Ctrl+R) scende sotto il titolo, accanto alla Cerca, dove File mette le sue scelte (Ivan, 21/12/2026), e finché si sostituisce la Cerca resta aperta. Codice: numeri di riga in inchiostro 3 (quello della riga dove sei d'inchiostro) su una colonna incavata col filo, la riga dove sei col `velo`, i colori del Terminale (§2.5). L'ortografia, quando un'app la controllerà, è un'ondina corallo sotto la parola, mai un fondo.

**Puntatore e trascinamento** (tavola `design/banco/puntatore.html`, foto del sistema vero). Il puntatore dice cosa si può fare dove sta: l'app dice cosa c'è sotto (campo, collegamento, maniglia) e cosa si porta, il sistema sceglie la forma e disegna. Otto forme e nessun'altra: **freccia** di base, anche su pulsanti, schede e intestazioni (si preme, non si indica); **testo** dove si scrive, campi del sistema compresi; **collegamento**, solo sui collegamenti: la freccia con un tondo di luce e la catena bianca (Ivan 21/12/2026: niente mano); **frecce doppie** su bordi, presa e divisori; **mirino**, da solo, per istantanee, contagocce e la maniglia di Griglia; **attesa**, un anello di luce che gira accanto alla freccia, solo sopra il foglio che non risponde da 2 s; **copia**, un più in un tondo di luce, portando con Ctrl. Alto 20 punti, conta la punta; uguale a ogni ora (Ivan 21/12/2026, «Inchiostro a ogni ora»): inchiostro del giorno col filo bianco di 1,4 e l'ombra corta, anche di sera (`puntatore`, `puntatore-filo`); i tondi di attesa, copia e collegamento stanno nello stesso posto, sotto e a destra della punta, di luce col segno bianco; in Accessibilità si ingrandisce (1,5 e 2 volte); sparisce mentre scrivi e torna appena muovi il mouse; col dito, col pad e sulla TV non c'è mai. **Trascinare**: si prende premendo e spostandosi di 4 punti (col dito si tiene premuto 0,4 s e si muove; se non muovi esce il menu). Dentro il foglio la cosa stessa, intera, si solleva dove l'hai presa con l'alone corto e segue la punta, e dove stava resta l'incavo; se sono di più vanno in pila col numero in una capsula di luce. Fuori dal foglio diventa un gettone del sistema (miniatura tonda e nome, come le pillole dell'Orizzonte) sotto e a destra della punta, in fondo allo schermo sopra. Sotto, un cartellino dice cosa succede se lasci: «Sposta in Viaggi», «Copia in Documenti», «Apri con Anteprima», «Nel Cestino». Dove cade si accende l'anello di luce del fuoco; in un elenco ordinato una riga di luce col pallino segna il posto e gli altri si scostano in 200 ms; un foglio portato sul bordo mostra il posto che prenderà come velo di luce con l'anello, sotto di sé. Le app fissate in basso fanno posto mentre se ne trascina una: le altre scivolano in 150 ms e resta il vuoto dove cadrebbe; fuori dalla barra il vuoto si chiude («Togli dall'Orizzonte»), Esc rimette tutto com'era. Fermo 0,8 s sopra una cartella la apre, sopra una pillola dell'Orizzonte porta davanti quel foglio, sopra una linguetta la sceglie; vicino al bordo l'elenco scorre. Lasciato, si sposta (sullo stesso disco) o si copia (altrove), con Ctrl copia sempre, col tasto destro si sceglie nel menu del sistema («Sposta qui», «Copia qui»; il menu di un file col destro si apre lasciando il tasto, o tenendolo fermo 300 ms; tenuto, si porta sulla voce e lasciandolo la si sceglie): niente domande, perché si annulla («3 file spostati · Annulla» per 8 s). Si chiede solo per ciò che non torna: **svuotare il Cestino** mostra il biglietto «Svuotare il Cestino? Non si torna indietro · Svuota» per 8 s, e cancella soltanto il suo «Svuota» o lo stesso comando ripetuto. Esc, o lasciare dove non si può, rimanda la cosa al suo posto in 200 ms. Il lazo è un velo `selezione` col filo di luce.

**Player** (tavola `design/banco/player.html`, foto del sistema vero). Un riproduttore solo, disegnato dal sistema: l'app dice cosa suona (file, titolo, autore, copertina, durata, a che punto), il sistema disegna tasti, tempo e volume, uguali in Musica, nell'anteprima rapida, nelle Regolazioni, sul telefono e domani nelle pagine web e nei video di Appunti e Scena. Tre misure: **barra** in fondo ai fogli larghi, sopra la barra sotto (copertina e titolo a sinistra; Casuale, Precedente, Riproduci, Successivo, Ripeti al centro col tempo sotto; il volume a destra); **riga** sotto i 560 punti e nelle Regolazioni (copertina, titolo, tre tasti, sotto il tempo con Casuale e Ripeti piccoli ai due capi, Casuale in mezzo sotto la copertina e Ripeti alla stessa distanza dall'altro capo, d'inchiostro e di luce se accesi; il volume nel menu dell'app), sul telefono con Riproduci e Successivo a 44 punti e il tempo come filo in cima, e toccata sale in 240 ms il riproduttore intero (copertina larga, tempo coi tempi ai capi, titolo, autore, cinque tasti da 44 con Riproduci da 60; nel titolo l'album; Indietro o il dito verso il basso lo abbassano), dove stanno Casuale e Ripeti; **sopra il video**. Riproduci/Pausa è il tasto principale, in un tondo pieno di luce col segno bianco (Ivan 21/12/2026, «Tondo di luce»), anche sopra il video (non nel visore delle app Pro, piatto); Precedente, Successivo e gli altri sono segni d'inchiostro senza fondo (bianchi sopra il video); Casuale e Ripeti sono di luce quando accesi; ogni tasto ha il suo nome per il lettore di schermo e il cartellino col tasto. Il tempo è il cursore del sistema (pieno di luce, pomo di luce con l'anello) coi tempi in cifre che non ballano, trascorso a sinistra e durata a destra (un clic dice quanto manca); sopra un video, passandoci, il fotogramma e il tempo in un cartellino; dove mostra soltanto è un filo senza pomo. **Il video sta al buio**: il suo foglio prende i colori della sera (carta, inchiostro e luce), a ogni ora, e il video lo riempie; i tasti stanno su un velo in fondo, a 10 punti dai bordi come il cerchio corallo in alto (il tondo di Riproduci col centro sulla diagonale della curva; Ivan 21/12/2026: «equilibrato rispetto alla curva»), compaiono al movimento e spariscono dopo 2 s mentre suona (in pausa restano); doppio clic o F schermo intero, Esc esce. Il volume, passandoci, si allarga sul posto in un cursore di 72 punti, come la lente di Cerca, col numero in fondo alla capsula come ogni cursore del sistema (mai in un cartellino, che finirebbe sulla riga del tempo; Ivan 21/12/2026); un clic sul segno è muto. Tastiera ovunque: Spazio suona e ferma; ← → 5 s; Ctrl+← → brano o capitolo; ↑ ↓ volume (Ctrl+↑ ↓ dove le frecce scelgono in un elenco); M muto. Uno alla volta: se parte altro, il primo si ferma; Regolazioni e tasti multimediali comandano chi suona; niente avvisi «In riproduzione». L'anteprima rapida (Spazio in File) è un foglio come gli altri (Ivan 21/12/2026), curva 20 e alone del foglio: nella testa da 40, a sinistra il cerchio corallo per chiudere e, a 32 punti tra i centri (fra il cerchio e il tondo del segno la stessa aria del bordo, 10; Ivan 22/12/2026: 25 «troppo vicino», 40 «troppo lontani»), il segno **Apri con** (`apri-con`, un riquadro con la freccia che esce; il cartellino dice con quale app, «Apri con Musica»), a destra il nome del file come in ogni foglio, che finisce dove finisce la curva (20 dal bordo; Ivan 22/12/2026). La carta prende il colore della cosa: un video riempie il foglio, al buio, e la testa diventa un velo sfumato in alto (Ivan 21/12/2026: niente fascia piena) che va e viene coi tasti, mentre il cerchio corallo resta sempre; un brano mostra la copertina a 28 punti dai lati (284, curva 10), subito sotto il tempo largo uguale, poi una riga coi tempi ai capi e il titolo in mezzo, l'autore e i tre tasti (Precedente e Successivo passano al brano accanto nella cartella; Ivan 22/12/2026: copertina e barra «un pochino più piccole», «titolo più vicino alla barra», «tutto più proporzionato»), sulla copertina stessa sfocata, fatta una volta sola da una copia di 8×8 punti con un velo d'inchiostro al 35% (niente vetro né sfocature continue). Suona subito; Spazio chiude e ferma. Nelle app Pro (Moviola, Fotocamera) il visore è uno strumento, non un player (Ivan 21/12/2026: «meno da player consumer, più piatta e focus, ordinata, chiara»): al buio come il video, una riga sola da 32 sotto l'immagine, piatta e in ordine, con fili tra i gruppi: a sinistra il tempo in ore:minuti:secondi:fotogrammi in cifre mono; al centro inizio, un fotogramma indietro, Riproduci, un fotogramma avanti, fine, fra Entrata e Uscita, segni uguali senza fondo, Riproduci di luce solo mentre va (niente tondo); il passo uno è una stanghetta piena col triangolino (`passo-indietro` ◂I, `passo-avanti` I▸; Ivan 21/12/2026, «I>»), mentre in inizio e fine il triangolo grande batte sul filo, e le frecce ‹ › restano Indietro e Avanti dei fogli; Entrata e Uscita sono le parentesi dei montatori, [ e ] (`entrata`, `uscita`; Ivan 21/12/2026: «semplicemente [ ]»), segni e non lettere, ai due lati dei comandi che incorniciano come la parte scelta nel righello; a destra la durata scelta. Sotto, il righello: la parte scelta velata di luce, la testina di luce col pallino. J K L e I O da tastiera.

**Elenchi e menu** (tavola 15, fatta di foto del sistema vero). Riga con segno, parola e a destra un dato in inchiostro 3. Scelta viva (accento pieno) quando il foglio è davanti, scelta morbida (velo di luce, parole color luce e una barra di 3 punti nella laterale) quando è dietro. I gruppi della laterale hanno l'occhiello. Menu del tasto destro: fila di segni in cima (Taglia, Copia, Incolla, Rinomina, Invia a, Cestino), poi solo parole; «Apri» in cima in grassetto, «Proprietà» in fondo, al più 12 voci, sottomenu con ›; le voci spente restano. Il ☰ mette in cima al più 4 frequenti e in fondo «Cerca un comando…». Col dito: righe da 44, lettere guida, iniziali sull'avatar. **Forma dei menu** (21/12/2026, per la coerenza chiesta da Ivan): ogni menu, del tasto destro, dell'isola dell'app, del ☰ o sottomenu, è carta del sistema con la curva delle isole (14) e 6 di margine; le righe sono quelle degli elenchi (32, col dito 44) e la voce sotto il puntatore sta in una capsula di luce piena con le parole bianche, come la riga scelta della barra laterale; il tasto a destra in inchiostro 3. I menu li disegna sempre il sistema: anche le sottocartelle e il rilascio in File e i campi a scelta delle pagine web sono il menu di sistema. **Albero** (22/12/2026): un filo di inchiostro leggero per ogni livello, rientro 16, una freccia sola che apre; freccia destra apre e poi entra, sinistra chiude o sale; sulla riga scelta i fili tacciono. **Tabella**: i titoli ordinano, il titolo che ordina è in grassetto con la freccia; i bordi fra i titoli si tirano (diventano di luce) e due clic li rimettono; i numeri stanno a destra; le colonne che non ci stanno spariscono dall'ultima, mai troncate; i gruppi si piegano dal loro titolo col conto; il totale resta in fondo mentre l'elenco scorre. **Scelta multipla**: con più cose scelte i comandi vengono in basso al centro, in una capsula di carta col conto, al più due comandi a parole, gli altri a segno col cartellino, e una × che lascia la scelta (anche Esc); Ctrl e Maiusc col clic aggiungono, il tondo sulle immagini compare al passaggio. Vale per File e Foto, e chi scrive un'app dice solo i verbi (`App::scelti`). **Filtri a gettone** (22/12/2026): nella Cerca del titolo quello che cerchi diventa un gettone, una capsula di velo di luce con la sua ×; il foglietto sotto la casella propone i filtri dell'app col segno e quante cose lasciano (sei a casella vuota, quattro mentre scrivi: l'ultima parola sceglie il filtro e ne prende il posto), poi «Salva questa ricerca» e i comandi. Un gettone è un pezzo intero: Backspace lo toglie, un clic pure, i filtri si sommano. A casella vuota in cima ci sono le ricerche salvate, app per app. Nel testo un filtro è una parola coi due punti («non:letti», `haiku_testo::filtri`), quindi si può anche scrivere, copiare e annullare. L'app dice solo i suoi (`App::filtri`): oggi Posta, File, Foto (la casella è salita nel titolo) e Contatti. **Elenco con anteprima** (22/12/2026): ritratto da 36 con le iniziali, il nome e a destra quando, sotto l'oggetto o la prima riga; quel che è nuovo è in grassetto col pallino di luce, che tace se c'è già un numero; la riga aperta è velo e filo, come in ogni contenuto, mai la capsula piena. Il ritratto è anche la casella della scelta: un clic lì (o Ctrl) mette la riga fra le scelte e il ritratto diventa una spunta. Col dito la riga si tira di lato e scopre un'azione sola per parte, col segno e la parola: a destra quella che conserva (Archivia, Fissa, Chiama), a sinistra quella che toglie; oltre un terzo si fa, prima torna a posto. **Fatto e Annulla**: quel che un'app toglie o sposta lo dice un biglietto in basso al centro, con «Annulla», per 8 secondi; Ctrl+Z vale anche dopo. Vale per Posta, Messaggi, Telefono, Contatti e gli avvisi. **Tre colonne** (22/12/2026): cartelle, elenco e contenuto fianco a fianco; sotto i 760 punti le cartelle vanno nel cassetto, sotto i 560 elenco e contenuto diventano due pagine e ‹ torna indietro. L'elenco tiene fra 230 e 340 punti e lo divide dal contenuto un filo solo; ogni colonna scorre per conto suo. Le misure le dà il sistema (`Metrics::elenco`), l'app non le sceglie. **Lato a pagine e sezioni** (22/12/2026): nella barra laterale un titolo d'occhiello è una sezione; se sono più d'una si piegano premendo il titolo. A riposo si legge solo il nome; la freccia e il conto compaiono al passaggio e restano su una sezione piegata (col dito la freccia c'è sempre); il «+» in fondo al titolo aggiunge una cosa a quella sezione, al posto della riga «Nuova…». Se il lato ha più pagine si scelgono in cima, in una capsula a parti uguali coi soli segni e il nome nel cartellino: la pagina aperta è velata, perché piena è la riga scelta lì sotto. Al più quattro pagine. Oggi: Indice e Trovati in Testo e Carta (cercando si passa da soli a Trovati), Miniature, Sommario e Segnalibri in Anteprima; sezioni in File, Appunti, Gestionale. Lo fa tutto il sistema (`Posti::con`, `Lato::occhiello`, `lato::El::Occhiello`): l'app dà i nomi e le righe.

**Testata di una persona o di una cosa** (22/12/2026): il ritratto (64, tondo con le iniziali; la copertina per un album, fino a 120), il nome in grassetto una volta e mezza il testo, una riga sola in inchiostro 2 e i comandi più usati, al più cinque, in tondi incavati da 32 (44 col dito) con la parola sotto: tutto in mezzo al foglio. Un comando che è anche uno stato (Preferito, Fissata, Verificata, Blocca) resta acceso: velo e inchiostro della luce. In un foglio basso (sotto i 320 punti) ritratto e nome stanno a sinistra e i tondi a destra, sulla stessa riga. Quello che sta nella testata non si ripete: né il nome nel titolo, né la stella fra gli strumenti, né pulsanti in fondo. Oggi: la persona in Contatti, la chiamata in Telefono, la conversazione aperta in testa in Messaggi, l'album in Musica (`draw::testata`, `anteprima::testata`).

**Conversazione** (22/12/2026): le mie frasi a destra sul colore della luce, quelle degli altri a sinistra sul fondo incavato. La bolla è larga quanto il testo, al più il 78% e 520 punti; margini 13 e 6, angoli 16, e l'ultima di un blocco ha stretto a 6 l'angolo verso chi parla. Fra due bolle della stessa persona 3 punti, fra due persone 8. L'ora, piccola, sta in coda all'ultima riga; va sotto solo se non ci entra. **Il campo** è un fondo incavato con angoli 14: vuoto o su una riga ha la graffetta a sinistra e Invia a destra; quando il testo va a capo sale sopra i comandi e cresce fino a sei righe, poi scorre. Invia è solo un segno tenue finché non c'è niente da mandare, poi un tondo pieno. Invio manda, Maiusc+Invio va a capo. Il microfono arriva quando ci saranno i messaggi a voce: un comando che non fa niente non si disegna. Gli altri cinque stili di bolla restano nel menu. Oggi in Messaggi (`Messaggi::composi`, `draw::tondo`, `Metrics::a_capo`).

**Strumenti accanto alla scelta** (22/12/2026): scelto un pezzo di testo, i quattro o cinque comandi di quel momento stanno in una capsula appena sopra (8 punti), al centro della scelta; sotto se sopra non c'è posto; se la scelta è più alta del foglio, in cima al foglio, mai sull'intestazione. Alta 34, angoli 10, tasti da 26 con angoli 7, un filo fra i gruppi. Grassetto, Corsivo e Sottolineato si scrivono con la loro lettera, com'è il testo che faranno; il comando già dato resta sul velo di luce. Compare a scelta finita, mai mentre si trascina, e se ne va appena si scrive. Le voci sono quelle del menu dell'app: niente comandi che vivono solo lì. Carta, Appunti, Scena. Codice: `App::scelti` con `accanto`.

**Suggerimenti** (22/12/2026): quel che può finire la parola che si sta scrivendo, in un foglietto (angoli 14, righe da menu, al più sette) 6 punti sotto; le lettere in colonna con la parola, o largo quanto il campo. Compaiono da soli e **nessuno è scelto**: Invio e Tab restano quelli di sempre finché con ↓ o col mouse non se ne prende uno. Solo quando l'elenco è stato chiesto («/» e «[[» in Appunti) il primo è già scelto. Esc li manda via per quella parola. Davanti il ritratto, il segno o le lettere; in fondo, piccola, la nota. L'app dice quali (`App::suggeriti`), il sistema li mostra e li fa scegliere: Testo le parole già scritte da tre lettere in su (si spengono da Strumenti), Posta le persone dei messaggi, Griglia le funzioni e i testi della colonna, Appunti i blocchi e le note, Browser segnalibri e visite. In «A» ogni persona è un gettone col ritratto; Backspace lo toglie intero.

**Formula a colori** (22/12/2026): mentre si scrive una formula ogni cella o intervallo ha un colore (luce, verde, corallo, viola, poi da capo), lo stesso nelle lettere e nel bordo sulla tabella; citato due volte resta quello.

**Segnalazione sulla riga** (22/12/2026): uno sbaglio si legge dov'è, mai in fondo alla finestra. Sotto la parola un'onda di corallo alta 3 punti; quando il cursore la tocca, 6 punti sotto esce un cartellino (foglietto, angoli 10) con il triangolo corallo, che cos'è in due o tre parole, e nel velo di luce come si scrive: si preme il cartellino o Alt+Invio, e il cursore non si sposta. Senza un rimedio sicuro il cartellino lo dice e basta. La parola che si sta scrivendo non è ancora sbagliata. Testo e Carta segnano accenti sbagliati o mancanti («perche», «piu»; «pero» no, è un albero), apostrofi, parole doppie e spazi (non c'è un dizionario: quel che non sa non lo segna); nel codice la prima parentesi che non torna; Griglia la cella con un errore, col nome di funzione più vicino e la parentesi che manca, solo se così dà un numero. «Segna gli sbagli» nel ☰ li spegne.

**Scelta del colore** (22/12/2026): una sola, uguale ovunque si scelga un colore; l'app dice che cosa colora e il sistema apre il foglietto lì sotto (sopra se non c'è posto). Dall'alto: «senza colore» quando si può, i colori che il documento usa già, poi i sette pigmenti (inchiostro, lago, salvia, sabbia, sigillo, glicine, ardesia), in tondi da 22 con l'anello di luce su quello di adesso; il campo libero; il contagocce, la striscia della tinta e il numero. Un tocco dà il colore e il foglietto resta, per provarne un altro; trascinando si dà quando si lascia, e i passi di fila in Scena sono uno solo di Annulla. Il contagocce prende un punto qualunque dello schermo: accanto al puntatore una lente di nove punti per nove col suo numero; col dito si tocca e basta. Con la tastiera Tab passa fra i pezzi, le frecce scelgono, una cifra comincia il numero, Invio dà e chiude, Esc chiude. In Carta colora le parole scelte (la «A» con la riga del suo colore, salvata anche in Word e LibreOffice), in Appunti la scheda della lavagna (il pallino nel suo angolo), in Scena i fili e i pallini di tutta la presentazione. Di sera un colore scuro sulla carta scura si schiarisce quanto basta per leggerlo, e nel documento resta quello scelto.

**Tela con le guide** (22/12/2026): spostando una cosa libera, a meno di 6 punti da un bordo o dal mezzo di un'altra si aggancia e compare la linea corallo che le unisce, sottile un punto, che passa sotto alle schede e non barra le parole; se fra le due c'è del vuoto, nel mezzo c'è quanto, in numeri. Lasciando, spariscono. Le frecce spostano di un punto, con Maiusc di venti. La cosa scelta sta sempre sopra alle altre. Le righe che non entrano in una scheda non escono dal bordo: restano tre puntini nell'angolo. Oggi è sulla lavagna di Appunti.

**Inizio con modelli** (22/12/2026): avviata senza un documento, un'app che ne fa mostra pagine vere in piccolo: «Comincia da» con al più quattro modelli, il primo sempre vuoto (un più di luce) e già scelto, e sotto «Ultimi», i cinque aperti o nati per ultimi, col nome e quando. Un clic, o frecce e Invio, e la pagina prende il posto dell'inizio nella stessa finestra; chi scrive o incolla subito scrive nel foglio vuoto senza perdere una lettera; Esc è il foglio vuoto. Un modello è un documento con il suo nome («Lettera») che non lascia file finché non lo si tocca, e fa già il suo mestiere: la data di oggi, i conti fatti, le diapositive in ordine. Le pagine stanno a 28 punti (16 sotto i 600), al centro, e si stringono fino a un settimo se così ne sta una in più per riga. Carta: lettera, relazione, verbale; Griglia: spese del mese, preventivo, ore di lavoro; Scena: progetto, lezione, racconto. Il codice è `apps/inizio.rs`; un'app ne ha uno se risponde a `App::modelli`.

**Versioni sul filo del tempo** (22/12/2026): un documento si riguarda com'era senza uscire dal suo foglio. «Versioni…» (foglietto del documento, ☰, Ctrl+Maiusc+S) mette al posto dell'app la pagina com'era, senza strumenti né cursore, e sotto una striscia alta 76 col **filo**: un punto per versione, da sinistra, quella scelta in luce con l'anello, «Adesso» verde in fondo; da quella scelta ad adesso il filo è acceso, ed è ciò che si perderebbe tornando lì. I punti stanno metà a passo uguale e metà secondo il tempo, così due versioni vicine non si toccano e una pausa lunga si vede. A sinistra quando, in grassetto, e quanto è diversa («3 paragrafi diversi»); a destra «Confronta», «Riporta qui» (principale) e la ×. Si tira il dito sul filo, o frecce, Invio, C, Esc. Guardare non cambia niente; riportare sigilla prima com'era, quindi si torna sempre indietro. Versioni: 16 per documento, poi si diradano quelle di mezzo; restano la prima e le ultime quattro, anche dopo lo spegnimento (`~/Library/Seals`, `sigilli.rs`). Sotto i 600 punti il filo va su una riga sua; dove è basso resta il filo e «Confronta» è il tasto C. Codice: `apps/versioni.rs`.

**Confronto** (22/12/2026): com'era a sinistra e com'è a destra, uno solo per le versioni, per due file (in File, scelti due documenti dello stesso genere: «Confronta») e per ogni app che verrà. Tolto in rosso e aggiunto in verde, a velo (10%); le parole esatte più forti (33%), solo se la riga è ancora la stessa riga; di fronte a una riga che dall'altra parte non c'è resta il suo posto vuoto. Le righe uguali lontane si piegano («24 righe uguali», un clic le apre), tre restano intorno a ogni pezzo. Ogni pezzo si riporta da solo: il tondo sta nel canale fra le due colonne e compare al passaggio o sul pezzo scelto, col dito sempre; ↑ ↓ vanno da un pezzo all'altro, Invio riporta. A destra, accanto alla barra, dove stanno i pezzi in tutto il documento. Sotto i 620 punti una colonna sola, prima com'era e poi com'è. Testo in Mono coi numeri, Carta coi suoi grassetti e colori, le tabelle con un filo fra le celle; le diapositive si guardano e basta. Codice: `apps/confronto.rs`, `diff.rs` (lo stesso di `diff` nel Terminale).

**Commenti a margine** (scelta di Ivan, 22/12/2026; Carta, Griglia, Scena): la parola commentata resta solo **evidenziata**, senza numeri né segni. Toccandola una linea la sottolinea ed esce fino alla nota, che sta accanto alla pagina (la pagina si fa da parte se il margine non basta) o sotto la parola nei fogli stretti; un altro tocco, uno altrove o Esc e tutto sparisce. Si commenta dagli strumenti accanto alla scelta, da Inserisci o con Ctrl Alt M; dove un commento c'è già si risponde. «Invia» o Invio, a capo con Maiusc; chiudendo quel che si è scritto non si perde. **Risolvi** toglie il commento, e Annulla lo rimette. La terza pagina del lato li elenca tutti. Il commento sta nelle lettere: tagliando e incollando le segue, scrivendo in mezzo si allarga, in fondo no. Si salva nel documento e va in Word e in OpenDocument con le risposte. In **Griglia** si commenta la cella: ne resta evidenziato il fondo, la nota le sta di fianco, e ordinando o tagliando il commento va con lei. In **Scena** le parole della diapositiva; la miniatura porta un segno, e chi guarda la presentazione non vede nulla. In tutte e due ci sono anche nel menu, con «Prossimo commento» e «Risolvi il commento», e vanno in Excel e PowerPoint.

**Opera divisa** (22/12/2026; Testo, Carta, Griglia): due metà nello stesso foglio, per guardare due punti di un documento o due documenti insieme. «Dividi in due» (Ctrl Alt D, menu del titolo, ☰, casella Cerca); lo stesso comando riunisce e resta la metà dove si scrive. Le metà stanno una accanto all'altra, o una sotto l'altra se il foglio è più stretto di 600 punti, e si può cambiare. Una sola fila di strumenti, una sola riga in fondo, un solo titolo del foglio: sono sempre della metà dove si scrive. In cima a ogni metà il suo titolo, alto due righe di testo: in grassetto dove si scrive, grigio nell'altra; un clic sceglie il documento fra gli ultimi, la × («Chiudi questa metà») compare al passaggio, col dito sempre. Fra le due un filo con la presa di luce: si tira, fino a 200 punti per metà (110 in altezza). Un clic nell'altra metà o F6 e si scrive lì. Se il documento è lo stesso, ciò che si scrive di qua si vede di là alla prima pausa; cursore, posizione e zoom restano di ognuna, e Annulla vale per tutte e due. Un documento sta in un foglio solo: aprirlo porta alla metà che lo ha. Spento e riacceso il sistema, il foglio torna diviso com'era. Non c'è sul telefono e nella console, dove lo spazio è di uno.

**Accanto al codice** (22/12/2026; Testo): il margine dice, il testo resta pulito. A destra del numero una **barra** verde alta quanto la riga dove qualcosa è nuovo o cambiato da quando il documento è stato aperto o sigillato (Ctrl S), un trattino rosso dove qualcosa è stato tolto; «Riporta com'era» (Modifica) rimette quel pezzo. Un documento nato vuoto non ha segni: è tutto nuovo. Le **parti** (un blocco rientrato con la parentesi che lo chiude, o tutto ciò che sta sotto un titolo) si piegano col segno ⌄, che compare al passaggio sul margine; piegata, il segno › resta e dopo la riga una capsula dice «4 righe». Un clic sull'uno o sull'altra la riapre, e così scriverci dentro o cercare qualcosa che c'è. Ctrl Maiusc P piega quella intorno al cursore, «Piega tutto» (Visualizza) tutte: se una le contiene tutte si piegano quelle dentro. Le frecce saltano ciò che non si vede; una parte piegata copiata si copia intera. Nel margine il puntatore è la freccia.

**Console e variabili** (22/12/2026, scelta di Ivan; Testo, programmi `.js` e `.mjs`): un programma si esegue dove si scrive. ▶ «Esegui» (F5) sta fra i verbi; un clic sul numero di una riga (o Ctrl B) mette un **punto di sosta**, e il numero diventa una capsula di luce. Il posto sotto è quello di ogni app (si tira, due clic e va a tutta altezza, ×). La sua prima riga dice com'è andata con un tondo e una frase: «Fermo alla riga 17» ambra, «Errore alla riga 5» rosso, «Finito» verde, «Il programma è cambiato» grigio; a destra **solo i comandi che adesso fanno qualcosa**: fermo, Continua F5, La prossima riga F10, Dentro la funzione F11, Fuori Maiusc F11 (non fuori da ogni funzione), Ferma Maiusc F5; se no soltanto Esegui. Nel foglio la riga dov'è fermo ha il fondo ambra, quella sbagliata rosso tenue: appena si scrive spariscono, perché il programma non è più quello. A sinistra i **valori** come un albero («In questa funzione», «In tutto il programma»; le funzioni no): quel che è cambiato dall'ultima fermata è in luce e in grassetto. A destra la **console** e, in fondo, un campo per provare un'espressione lì dov'è fermo: la domanda col segno ›, la risposta sotto, ↑ ripropone quelle di prima. Provare **non cambia il programma**. Dove non c'è posto (sotto 560) valori e console stanno uno alla volta, e quando si ferma vengono avanti i valori. Senza valori da mostrare c'è solo la console.

**Chi presenta** (22/12/2026, scelta di Ivan; Scena): due schermi, due cose. Su quello che guardano gli altri va solo la diapositiva, da bordo a bordo, senza puntatore né avvisi; finito, torna nero. Sul proprio, al buio: **adesso** grande, a destra **Poi** con la prossima (o «È l'ultima») e sotto le **note**, più grandi del testo perché si leggono da lontano; sotto la diapositiva una riga sola di comandi: indietro, avanti, «2 di 18», il **tempo** (un clic e riparte da zero), fine. Il blocco sta in mezzo all'altezza; in verticale una cosa sotto l'altra, coi comandi in basso sotto il pollice. Le note lunghe scendono con la rotella o con le frecce su e giù, poi si va avanti. Con B e W lo schermo degli altri è nero o bianco, e qui c'è scritto come tornare. **Le note** si scrivono sotto la diapositiva, larghe quanto lei: un campo d'incavo che dice «Note per chi presenta» finché è vuoto (Tab: titolo, testo, note; si toglie da Vista). Restano nel `.pptx` come le note di PowerPoint. Con uno schermo solo F5 mostra la diapositiva, e «Prova con le note» (Alt F5) fa vedere questa vista per esercitarsi. Per un'altra app: `App::fuori` dice che ha qualcosa per l'altro schermo, `App::disegna_fuori` lo disegna, `Ctx::altro` se c'è.

**Il foglio** (tavola 16, fatta di foto del sistema vero: File a mezzogiorno, rifatte da `design/banco/fai.sh`). Undici parti, sempre negli stessi posti, e l'intestazione alta 40 con la linea sotto. A sinistra i **tre comandi**: cerchi pieni da 20 a passo 25, chiudi (corallo, ×), riduci (ambra, una riga: gira ma non lo vedi), ingrandisci (luce, due angoli); il primo ha il centro a 20 punti dall'angolo e la curva del foglio ha raggio 20, così cerchio e angolo sono concentrici. Colori fissi a ogni ora; al passaggio, in 150 ms avanti e indietro, il colore si fa più profondo e il segno si muove (la × si apre, la riga scende, gli angoli si allargano); sui fogli dietro sono grigi. Al centro gli **strumenti** dell'app, solo segni in una capsula (Indietro, Avanti, Cerca…), con la parola nel cartellino, anche per i tasti che l'app disegna da sé; un filo sottile separa i gruppi. Se l'app ha barra laterale o ispettore, il sistema ne mette i **tasti**: tondi di 30 come la capsula, la barra laterale 15 dopo i cerchi (F9), l'ispettore 15 prima del nome (Ctrl+Alt+I); acceso = pillola di luce tenue. Se l'app cerca, al centro la **casella di Cerca** (capsula di 30, fino a 280, i verbi passano accanto ai cerchi); dove non ci sta, o se salgono gli strumenti, una lente tonda 15 prima dell'ispettore: col clic si allarga lei stessa in casella spostando a sinistra quel che c'è, con un clic fuori o Esc torna lente (Ivan, 21/12/2026). È la sola ricerca dell'app: niente campi di Cerca propri né seconde lenti; sotto restano solo le scelte (Sostituisci con, Nome o Contenuto, tipo). A destra il **nome**, che finisce a 20 dal bordo, dove finisce la curva: il documento in grassetto e l'app in grigio («Senza titolo · Carta»), solo l'app se non c'è documento; il **punto** tra i due dice lo stato del documento e sta quieto finché va tutto bene (Ivan, 21/12/2026): inchiostro 3 se è tutto salvato, verde per un secondo dopo ogni salvataggio (poi torna grigio in 200 ms), anello ambra con modifiche non ancora scritte, mezzo pieno di luce se il file è cambiato altrove, pieno corallo se non si riesce a salvare; la forma cambia oltre al colore (rosso e verde si confondono) e il lettore di schermo lo dice a parole; è piccolo, 4 punti finché è quieto e 6 negli altri stati (anello di 1,4), a metà fra i due nomi e sul mezzo delle lettere minuscole (Ivan, 22/12/2026); col poco spazio (telefono a tasti) va via prima l'app, poi si stringono gli strumenti, il titolo per ultimo; un clic apre il foglietto (nome, posto, sigilli), il doppio clic ingrandisce; la tessera dell'app solo se scelta. **Barra unica**: se la barra degli strumenti dell'app ci sta intera nell'intestazione e il nome del documento resta intero, sale lì, al centro del foglio, con le voci alte 24 come i verbi; i verbi vanno accanto ai tre comandi, 15 punti dopo, e altri 15 punti dopo la capsula comincia la riga; se non ci sta resta sotto. Si muove in 200 ms: la riga scivola sotto l'intestazione col foglio, i verbi passano, gli strumenti compaiono nell'ultimo terzo; scendendo spariscono subito. Vale a finestra e a tutto schermo, su scrivania e tablet. Se gli strumenti non salgono stanno sotto, in una riga da 42 sulla carta con la linea sotto. Poi **barra laterale** a sinistra e **ispettore** a destra (isole di carta incavata staccate 6 dai bordi, angoli concentrici al foglio, colonne 220 e 280; occhielli sopra i gruppi, riga scelta a pillola piena di luce; l'ispettore con la sua × e l'etichetta sopra il valore; foglio stretto: F9 apre la barra sopra il contenuto), contenuto (carta, margine 16), riga in fondo (tasti usati, eco, stato) e la **presa** in basso a destra per ridimensionare: sei puntini tondi a triangolo, il primo sulla diagonale a 6 dalla curva dell'angolo (centro a 10 dai bordi), lo stato finisce 16 prima e i tasti della riga cominciano a 20, dove finisce la curva. Fuori dalla curva del foglio si vede quel che c'è davvero sotto (un altro foglio, l'alone), mai lo sfondo dipinto sopra. Sulla scrivania i menu stanno nell'isola dell'app in alto; su tablet, telefono e console il ☰ resta nel foglio, dopo il nome. Un fascicolo tiene più fogli in una cornice, ed è anche il modo delle **schede** (Ctrl+T nelle app che le vogliono, o un foglio lasciato sull'intestazione di un altro): le linguette compaiono solo se i fogli sono più d'uno, al posto del nome finché ci stanno; poi passano in una riga propria alta 36 sotto l'intestazione (capsule da 28, × al passaggio, «+» in fondo; troppe si stringono, poi scorrono). Una seconda riga, su incavo, tiene le **schede fissate** (Ivan, 21/12/2026: tasto destro › Fissa la scheda, o trascinandola giù): restano tra un avvio e l'altro, Ctrl+W non le chiude e la riga c'è solo se ce n'è almeno una. **Strumenti che non ci stanno** (Ivan, 22/12/2026): nella capsula al più tre verbi, quattro se fra loro si sceglie; gli altri, e quelli che la finestra stretta spinge fuori, scendono coi loro nomi sotto i **tre puntini**, un tondo a 10 punti dalla capsula. Nessuno sparisce e nessuna riga va a capo. **Luce dell'app** (Ivan, 22/12/2026): ogni app segue l'ora come il sistema, o resta sempre chiara o sempre scura; si sceglie dal menu del titolo o in Impostazioni › Aspetto, dove le eccezioni sono elencate con la ×. La Fotocamera (e Moviola e Lumen, quando ci saranno) nasce scura: `AL_BUIO` in `desk.rs`. **Cartellino grande** (Ivan, 22/12/2026): fermandosi un secondo di più sul comando il nome diventa spiegazione, un foglietto da 310 con la figura (104 × 96, pochi pezzi uguali per tutte e un accento solo: la cosa che cambia), il nome, il tasto e una frase, la stessa di «Che cos'è?» e di Cerca (`verbs.rs`, figure in `figure.rs`). Un clic lo toglie. Dov'è basso restano le parole. **Comandi nella Cerca** (Ivan, 22/12/2026): dalla terza lettera, sotto la casella un foglietto propone al più quattro comandi dell'app, con le lettere scritte in grassetto e il tasto a destra. Se l'app non ha trovato niente il primo è già scelto e Invio lo esegue; se ha trovato, Invio resta alla ricerca e ai comandi si scende con ↓ (oltre l'ultimo il foglietto si chiude). Eseguito il comando la casella si chiude. **Fascia sotto il titolo** (Ivan, 22/12/2026): una cosa che riguarda tutto il foglio, in una riga alta 40 con angolo 14 a 6 punti dai bordi: segno, frase, un verbo solo, la × se si può lasciar perdere; fondo di luce, o ambra se c'è da stare attenti; dove è stretto la frase va su due righe piccole. Non copre niente: il contenuto scende. La disegna il sistema (`App::fascia`), e di suo dice «Questo documento è nel Cestino · Rimettilo a posto» in ogni app. **Vuoto**: quando non c'è niente, un tondo d'incavo da 52 col segno, che cosa manca in grassetto, una frase su che cosa succede qui e al più un tasto (`ui::vuoto`). **Barre su misura** (Ivan, 21/12/2026; tavola `design/banco/barre.html`): tasto destro sull'intestazione › Personalizza la barra… apre sotto l'intestazione un cassetto con quello che l'app sa fare: un clic mette o toglie, trascinando si porta dentro, fuori o in un altro posto; ogni verbo si toglie anche dal tasto destro; la barra in fondo è per app: nessuna, una riga (lo stato) o due (il percorso sopra lo stato). A tutto schermo i tre comandi entrano nell'isola dell'app e gli angoli dell'ultimo puntano verso dentro. La domanda si usa solo per ciò che non si annulla: titolo come domanda, poi la conseguenza, poi «Annulla» e il verbo grave. **Quando si stringe**: sotto i 560 punti la barra laterale lascia la colonna e il suo tasto la apre sopra il contenuto, con l'ombra (Esc o un clic la chiudono); l'ispettore sta a fianco finché al contenuto restano 320 punti, se no il suo tasto lo apre sopra il contenuto, da destra e con l'ombra, come la barra laterale (Ivan, 21/12/2026: una regola per i due lati, in ogni app; il tasto c'è sempre; sopra ne sta uno alla volta); gli strumenti salgono solo interi, se no scendono e Cerca torna casella; sul telefono il foglio è lo schermo (nome grande, Cerca e ☰ a destra, niente cerchi). **Comportamenti**: si sposta dall'intestazione, dove non ci sono tasti; al bordo sinistro o destro prende metà schermo, in un angolo un quarto, in alto tutto (Affianca); lasciato sull'intestazione di un altro foglio fa un fascicolo; Ctrl+W chiude e per 8 s «Foglio chiuso · Annulla» lo riapre; Super+↑ ingrandisce, Super+↓ riduce, Super+← e → mezzo schermo; F11 tutto schermo, Esc per uscire.

**Le finestre dentro un'app** (23/12/2026, da due osservazioni di Ivan su Diapason; valgono anche per Moviola). Un effetto, un plugin, un blocco staccato dal banco sono finestre, e si leggono come un foglio: a sinistra il **cerchio** che chiude (corallo su quella in mano, grigio sulle altre; con la testata da 28 è largo 14, col centro a 14 dai bordi), accanto i suoi strumenti, a destra il **nome** o le linguette. Un cerchio solo: non si riducono e non si ingrandiscono. In mezzo, negli effetti, Prima e Dopo con Differenza. A destra niente ×: di più linguette se ne chiude una dal ⋯. I pannelli fissi di un banco e i foglietti non sono finestre, e tengono la × a destra.

**Quattro posti** (22/12/2026, dallo studio chiesto da Ivan su Xcode, Visual Studio, Final Cut, Premiere, Avid, DaVinci Resolve, Motion, Logic, GarageBand, Pro Tools, Reaper, iWork, Office, Google Docs, Mail, Messaggi e Telefono; tavole `design/banco/linguaggio.html` e, sulle nostre app, `design/banco/app-domani.html`). Sotto nomi diversi hanno le stesse quattro parti; da noi ognuna ha un posto fisso, uguale in ogni app: il **materiale** a sinistra (filmati, file, caselle, indice), l'**opera** al centro, l'**aspetto** a destra (le proprietà di ciò che è scelto), il **tempo o il risultato** sotto (linea del tempo, note, console). Materiale e aspetto sono la barra laterale e l'ispettore del foglio; il posto sotto è un'isola uguale, coi suoi strumenti nella prima riga e il suo tasto (`pannello-sotto`) prima di quello dell'ispettore. Le ossature sono tre: **foglio solo** (Carta, Griglia, Scena, File, Musica, Foto), **elenco e dettaglio** (Posta, Messaggi, Telefono, Contatti, Impostazioni: tre colonne, poi due, poi una), **banco di lavoro** con tutti e quattro i posti (Moviola, Diapason, Testo, Officina, Lumen). Ogni posto si chiude dal suo tasto e lascia lo spazio all'opera; il bordo si trascina, due clic lo rimettono alla misura di partenza, due clic sulla testa portano il posto a tutta altezza; i posti stanno accanto all'opera e non galleggiano, niente pannelli da agganciare; se la finestra si stringe si chiude prima l'aspetto, poi il materiale, mai l'opera; righe da 28 nei banchi di lavoro, 32 nelle altre app, 44 col dito; sul telefono ogni posto è una pagina. Una **disposizione** (quali posti, quanto larghi) si salva con un nome e un tasto (Montaggio, Colore, Suono): la vista semplice è solo la prima salvata, non un'altra app. Gli **strumenti** di Carta, Griglia e Scena stanno a destra, nell'aspetto (Ivan, 22/12/2026), a pagine (Testo, Paragrafo, Pagina), e i pochi più usati compaiono accanto alle parole scelte. Sulla **linea del tempo** i pezzi sono un velo del pigmento della traccia (20%) con la barra piena di 3 a sinistra, l'onda e le note nel pigmento e il nome d'inchiostro (Ivan, 22/12/2026: «Velo del colore e barra»), così spiccano il pezzo scelto (anello di luce di 2 e due maniglie) e la testina; i filmati mostrano i fotogrammi, col nome in una capsula. Guide e segnalibri di glicine, mai corallo. Gli altri elementi, 27 standard e 27 di mestiere, stanno disegnati nella tavola, ognuno con la regola in una frase, chi lo usa e a che punto è: quando uno entra nel sistema, la sua regola passa qui.

**Avvisi e stato** (tavola 17). Biglietto: chi, cosa, al più due verbi; se chiede qualcosa resta, gli altri passano nel Diario dopo 6 s; l'allarme ha il filo del sigillo ed è il solo che suona. «Annulla» al posto delle domande, per 8 s (poi Ctrl+Z). Il cartellino pende dal bordo dello schermo finché dura la cosa insolita (microfono, fotocamera, schermo registrato, app ferma); sulla scrivania fotocamera e registrazione accendono anche la capsula ambra della barra in alto, col loro segno. Distintivo di luce = cose nuove, del sigillo = serve te, punto = è cambiato qualcosa. Etichette a pillola. Avatar con le iniziali su glicine. «Annulla» è un biglietto rovesciato, uno solo per la scrivania e per le app: capsula d'inchiostro pieno alta 36, cosa è successo in testo di carta, il verbo in grassetto nella sua capsula da 28 (velo di carta al 20%), al centro in basso. Attesa: se non si sa quanto manca, i tre versi del logo (5, 7, 5) si riempiono uno dopo l'altro; se si sa, la barra e il tempo in parole. Il **Foglio del giorno** (un clic sull'ora) tiene i biglietti raggruppati per app e il calendario, oggi di luce; Silenzio è l'interruttore del sistema; niente biglietto «In riproduzione»: chi suona sta nelle Regolazioni (tavola `design/banco/sistema.html`). Lo **schermo bloccato** è di carta come tutto il resto, niente vetro: data e ora, i biglietti con l'alone corto (chi e cosa), la riga del player se qualcosa suona, in fondo l'avatar e la password in una capsula.

**Superfici del sistema** (tavola 18). Quattro cose sono sempre del sistema: la barra in alto, l'Orizzonte in basso (sulla scrivania tre isole: Indice e preferiti, i fogli aperti, Scaricati e Cestino; nelle altre forme una linguetta di carta per ogni foglio), Indice (le categorie Recenti, Nuovo, App, Luoghi, Comandi e Impostazioni nei segmenti del sistema, le voci in colonna, nelle App gli scaffali della persona, all'inizio le famiglie in ordine alfabetico; si apre con Super, col suo segno o tenendo B sul pad) e Cerca (scrivendo nell'Indice: app, file, comandi dei menu e voci delle Impostazioni, con le lettere trovate in grassetto e il primo risultato già scelto). **Una ricerca sola** (21/12/2026, tavola `design/banco/sistema.html`): Super+Spazio apre l'Indice già su Cerca, le lettere battute in Attività o sulla scrivania vanno lì; non ci sono altri pannelli di ricerca.

**L'Indice aperto** (scelto da Ivan il 21/12/2026 dopo lo studio degli otto launcher di oggi; tavola `design/banco/indice-grande.html`, S2 lo studio, S3 il disegno a grandezza vera; si prova in `design/banco/indice-aperto-prova.html`) è l'Indice a tutto schermo: una pagina da bordo a bordo, non una finestra, senza curve né ombre. Finché è aperta finestre e icone della scrivania non ci sono e sotto non si ridisegna niente. Le isole in basso diventano la pagina: tessere, nomi e pallini non si spostano di un punto e le fanno da piede, col velo dietro l'icona dell'Indice; la barra in alto diventa della pagina, voci nude senza isole né linea, con «Indice» a sinistra e accanto il segno che torna al piccolo. Super, Esc o il tondo chiudono. Un asse solo: ora, Cerca (480 per 32, a 44 dal bordo), app e fogli aperti sulla mezzeria. Sotto, a 96 dal bordo, i segmenti del piccolo aperti in tre colonne: a 36 da sinistra i Recenti (248), al centro le App (672, sette celle da 96 per 92 con la tessera da 48; titolo e nomi degli scaffali sul bordo della prima tessera), a 36 da destra Nuovo e Luoghi (200). Scrivendo, le colonne lasciano il posto ai risultati, sotto la casella e larghi quanto lei. Persona, Blocca e Spegni non hanno una riga loro: stanno dietro il segno Spegni in alto.

**Come si apre** (`durata-pagina`; i tempi sono in `APERTURA` di `design/banco/indice-aperto.js`). Un tempo solo, da 0 a 420 ms, con la curva della scrivania (1 − (1 − u)³). Ognuna delle tre isole cresce dal suo posto, a sinistra, al centro e a destra, fino alla sua colonna (parte a 70, 40 e 90 ms; 170 in largo, 280 in alto), con un filo di luce attorno. I fogli aperti, dal primo, tornano ognuno nel suo nome in basso (220 ms, uno ogni 22). Il velo passa all'icona dell'Indice: si accende lì nei primi 60 ms e a 150 si spegne dietro il foglio dov'eri, che resta in grassetto perché è lì che si torna. Prima la carta, poi l'inchiostro: righe e tessere compaiono dove l'isola è già arrivata, mai tagliate da un bordo (170 ms, salendo di 8 punti o di 16). La lente si allarga nella casella di Cerca, e si scrive dal primo istante. A 270 ms le isole si saldano e la pagina tocca i bordi. Si chiude all'indietro in 300 ms, ogni isola al suo posto, e si può girare a metà senza scatti. Con la barra unica le tre colonne crescono dalla striscia; con Riduci il movimento la pagina compare e basta.

**Lo sfondo della pagina è quello delle isole.** Isole o barra unica: carta opaca. Trasparenti: un **vetro**, cioè lo sfondo della scrivania sfocato (circa 20 punti: niente deve restare grande come una parola) sotto il `velo-vetro`, carta del tema al 55% di giorno e al 65% di sera. Il velo è fisso e basta per ogni sfondo: anche tutto nero di giorno, o tutto bianco di sera, il testo sta a 5:1. È un'immagine sola, calcolata quando cambia lo sfondo e tenuta da parte: aprendo si copia, non si sfoca. Sul vetro si scrive solo con `inchiostro`, niente grigi né parole di luce; di carta restano la casella di Cerca, la cartella aperta e i menu; la cartella chiusa è un velo (carta al 55% di giorno, inchiostro al 14% di sera). Le voci, in alto e in basso, passano dal colore che avevano sullo sfondo a `inchiostro` nei primi 60 ms, e il velo dietro quella davanti è `inchiostro` al 12%. Il vetro c'è solo nella pagina: a riposo le isole trasparenti restano nude (Ivan, 21/12/2026). Con Contrasto alto la pagina è sempre di carta.

**Tante app.** Le tessere restano da 48. Finché le app stanno in una pagina non c'è niente da sfogliare; se no gli scaffali vanno interi, uno dopo l'altro, in più pagine (uno più lungo di una pagina continua nella dopo, col suo nome) e i pallini dei tavoli diventano quelli delle pagine: stesso posto, stessa forma, il cartellino dice quali scaffali ci sono. Si volta solo la colonna delle app, in 240 ms, e ogni tessera si spegne da sé vicino al bordo: rotella o due dita, i pallini, trascinando, PagSu e PagGiù, L e R sul pad, le frecce oltre l'ultima riga. Un'app o uno scaffale fermo 0,8 s sul bordo della colonna o su un pallino volta pagina. Scrivendo si cerca in tutte; riaprendo si riparte dalla prima.

**L'ordine delle app è della persona**: gli scaffali partono dalle cinque famiglie (il colore della tessera, che un'app nuova dichiara nel pacchetto), poi si rinominano con un clic sul nome, si spostano prendendoli dal nome, e uno nuovo nasce portando un'app nello spazio vuoto in fondo. Un'app si prende e si porta senza un modo «modifica»: tra due, la riga di luce col pallino e «Sposta qui»; sopra un'altra, l'anello e «Fai una cartella»; sulle app fisse in basso, il gettone e «Fissa qui». La **cartella di app** è un incavo grande come una tessera con le prime quattro app tonde, come nelle isole; aperta si allarga sul posto (carta, curva 20, il nome sopra, la prima app dove stava la cartella), il resto non si muove né si sbiadisce; con un'app sola si scioglie. Senza mouse: «Sposta» nel menu dell'app, frecce, Invio, Esc. «Annulla» per 8 s; tasto destro sulla pagina › «Rimetti in ordine» torna alle famiglie. Il sistema non sposta mai niente: un'app installata va in fondo al suo scaffale con un punto di luce per tre giorni. Lo stesso ordine vale nell'Indice piccolo.

**L'Indice piccolo e Alt+Tab.** Le categorie dell'Indice sono i segmenti del sistema, e il segno in alto apre la pagina; la riga scelta è la capsula di luce dei menu; nel campo la × di Cancella (d'inchiostro senza fondo, il velo solo al passaggio), ed Esc toglie le lettere e, a casella vuota, chiude. **Alt+Tab** mostra le tessere delle app in un pannello; la scelta sta in un incavo grigio, col nome sotto (com'è oggi: Ivan 21/12/2026, «mi piaceva di più il vecchio»).

**La barra in alto a isole** (tavola 18; solo sulla scrivania, le altre forme tengono la striscia e il ☰ nel foglio). Tre isole di carta sul cielo, tutte sulla stessa riga: alte 26 col filo, a 2 punti dal bordo in alto e a 6 dai lati. Dentro, ogni parte che si preme è una pillola alta 20, 3 punti dentro l'isola: velo al passaggio, inchiostro se apre qualcosa (una sezione, le Regolazioni, il Foglio del giorno). Menu e Regolazioni scendono 6 punti sotto l'isola, col bordo sul suo. A sinistra l'**isola dell'app**: il nome e la freccia ›; un clic la allunga con le sezioni dei menu (Archivio, Modifica, Vista…) in 200 ms, la freccia corre in fondo girandosi in ‹ e un clic la richiude (anche Esc o un clic fuori); la sezione aperta è una pillola d'inchiostro e passando sulle altre si cambia sezione; Alt da solo apre l'elenco completo. Al centro l'**ora**, col punto corallo se ci sono avvisi: apre il Foglio del giorno; quando l'isola lunga la toccherebbe, l'ora scivola accanto allo stato insieme all'isola. A destra l'**isola dello stato**: Cerca, i segni in più solo se accesi (Silenzio, Contrasto, Lente, Lettore; oltre due dietro una freccia ‹ che allunga l'isola verso sinistra), rete, volume, batteria (percentuale a scelta) e Spegni; con le Regolazioni aperte i segni stanno in una pillola d'inchiostro. Mentre la fotocamera o la registrazione sono accese, in testa all'isola dello stato compare la **capsula ambra** col loro segno, la prima pillola dell'isola; un clic su Registra la ferma. **Le attività lunghe** (un'installazione, una copia, un'esportazione; Ivan 22/12/2026: nella barra del sistema, non nel titolo dell'app) hanno un'isola loro, 10 punti a sinistra di quella dello stato e solo finché ce n'è una: l'anello di quanto è fatto e «2 attività», sotto i 1100 punti e nelle altre forme il solo anello. Un clic apre il foglietto: per ogni lavoro il nome, il tempo che resta (lo calcola il sistema dal passo tenuto; prima «4 di 31» o la percentuale), una riga di luce alta 4 e la × che lo ferma; un clic sulla riga porta davanti il foglio che lo fa; frecce, Invio e Canc. L'app dice solo nome e percento (`App::lavori`). Mai una finestra che blocca. I tavoli non stanno nella barra, come sul Mac: Super+Tab o Attività. Impostazioni › Aspetto: **isole**, **unica** (una striscia di carta) o **trasparente** (niente isole, tutte le sezioni sempre in vista sul cielo, voci chiare o scure secondo lo sfondo; passaggio e sezione aperta sono del colore delle voci); nascondi la barra. A tutto schermo la barra esce portando il puntatore in alto, del colore dell'intestazione dell'app, coi tre comandi nell'isola dell'app.

**L'Orizzonte a isole** (tavola 18; solo sulla scrivania, le altre forme tengono la riga di linguette). Tre isole come in alto, alte 44 a 6 punti dal bordo in basso e dai lati, angolo 22: a sinistra l'Indice e le app fisse, al centro i fogli aperti, a destra Scaricati (la cartella d'ambra) e il Cestino. Dentro tutto è concentrico: pillole alte 36 a 4 punti dal bordo (angolo 18), tessere tonde da 28 a 4 punti dalla pillola (angolo 14). Ogni foglio è una pillola col nome intero (tessera, 8, nome, 14; al più 176 punti), larga già quanto il suo grassetto, così l'isola non si muove mai. **Il foglio davanti** (Ivan, 21/12/2026: «più discreto ed elegante») ha un velo di luce, `accento-velo`, come la linguetta attiva delle altre forme, e il nome in grassetto, dello stesso colore degli altri: si trova subito e non pesa. Il velo è uno solo: cambiando foglio scorre dietro il nome nuovo in 200 ms. Lo stesso velo, tondo, sta dietro l'icona dell'Indice quando è aperto; con Contrasto alto ha anche un filo di luce. Col poco spazio prima si accorciano i nomi, poi restano le tessere, poi escono i fogli più vecchi. Impostazioni › Dock › «Nomi dei fogli» spento: una tessera per app, sotto una linea (10) se ha un foglio, due o tre pallini (3, passo 6) se ne ha di più; davanti la linea è lunga 14 e d'inchiostro, ridotta è sbiadita; un clic sulla tessera davanti passa al foglio dopo. Dopo 400 ms sopra un foglio o un'app escono le **anteprime** come su Windows: carta con angolo 22, una voce 216×165 (angolo 14) per foglio con la miniatura vera 200×125; un clic apre il foglio, il cerchio corallo lo chiude. I **tavoli** sono pallini senza isola sopra l'isola al centro (6 punti, quello dove sei lungo 18), solo con due tavoli o più; un clic cambia tavolo e i fogli ingranditi si fermano sopra. Stili come in alto: isole, unica (una striscia di carta alta 56) o trasparente (niente carta, voci chiare o scure secondo lo sfondo sotto ogni isola, in alto come in basso; il velo è del colore delle voci al 20%, o di quello opposto se lo sfondo è di mezzo tono, luce media tra 84 e 155: così il nome davanti non scende mai sotto 4,5:1; al passaggio 10%). A tutto schermo le isole escono portando il puntatore sul bordo in basso, sempre di carta con l'ombra, e rientrano quando sale.

**Regolazioni, ritagli, comandi delle forme piccole** (tavola 19). Le **Regolazioni** (il pannello rapido, Super+A o un clic sull'isola dello stato) seguono i versi, «Cinque, sette, cinque»: cinque cerchi da 44 (Wi-Fi, Bluetooth, Aereo, Silenzio, Luce di sera; pieni color luce se accesi), due cursori del sistema per luce e volume, come nelle Impostazioni (il segno a sinistra, che con un clic dà muto o la luce al minimo, il pomo di luce con l'anello, il valore in numeri a destra), altri cinque cerchi (Contrasto, Lente, Registra, Blocca, Impostazioni), la musica in evidenza solo se suona (la riga del riproduttore, vedi «Player») e la batteria in fondo. Un foglio solo, angolo 34 (12 di margine più 22 dei cerchi), che scende di 10 punti in 200 ms; frecce, Invio e Spazio lo usano da tastiera, col fuoco ad anello. Niente riquadri come sul Mac. I ritagli sono pezzi di un'app posati sul tavolo in quattro taglie fisse: piccolo 160×160, largo 340×160, grande 340×340, riga 340×72; angolo 14 e alone corto. Il tastierino ha tre tasti funzione in fondo (sinistro ☰, centro OK = Conferma, destro Indietro); la console la riga del pad (A Conferma, B Indietro, Start ☰, Select Cerca, L e R passano da un foglio all'altro); sulla TV il fuoco è un anello di luce di 3 punti, mai un puntatore.

![Il foglio](../design/manuale/tavole/16-foglio.png)

## 8. Composizioni per forma

| Forma | Tavola | Regole |
|---|---|---|
| Scrivania 1280×800 | 20 | Tre isole in alto; fogli liberi sul tavolo coi tre comandi; menu vicino all'oggetto; ritagli posati; luce dell'ora nel cielo e negli aloni. |
| Telefono 360×780 | 21 | Un foglio alla volta; Inizio = l'ora grande sul cielo, poi il tavolo con ritagli, file posati e una fila di quattro tessere preferite, nessuna pagina di icone; intestazione 52 con titolo grande; i tre verbi scendono nella barra dei verbi (56) sopra l'Orizzonte; ☰ sale dal basso sopra un velo; Indietro = scorrere dal bordo sinistro. |
| Tablet 1024×720 | 22 | Al più due fogli affiancati e fermi; misure del dito; gli strumenti tornano nell'intestazione, al centro, coi tre comandi a sinistra e il ☰ dopo il nome. Con tastiera e mouse diventa scrivania. |
| Tastierino 240×320 e Game Boy 240×160 | 23 | Niente puntatore: frecce, OK, Indietro. Menu a icone (tre per riga) o a elenco; scrittura coi tocchi ripetuti; sul Game Boy segni a 12 e 16 e niente tessere. Sul tastierino «Rubrica» si chiama «Contatti», come dappertutto. |
| TV e console 960×540 | 24 | Tutto in un foglio dentro il 5% di margine sicuro; testo 20, righe 48; fuoco di luce di 3 punti; a destra l'anteprima della voce col fuoco; riga del pad in fondo. |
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

**Le nostre parole**: foglio (non finestra), tavolo (area di lavoro), Orizzonte (dock, barra delle applicazioni), Indice (Start, Launchpad), Cerca, ritaglio (widget), biglietto (notifica), Diario (centro notifiche), «si salva da sola» e «Sigilla una versione» (Salva), i tre comandi (chiudi, riduci, ingrandisci), ☰ letto «Menu», isole (la barra in alto), Regolazioni (pannello rapido), persona (utente), Casa (Home), Scaricati (Download), distintivo (badge), Contatti (anche sul tastierino).

## 10. Accessibilità

Non è una modalità a parte: è com'è fatto tutto il resto. Dieci impegni, ognuno con la sua prova.

| Impegno | Cosa | Prova |
|---|---|---|
| Contrasto | Testo 4,5:1, segni 3:1; col Contrasto alto 7:1 e fili a 3:1. | 314 prove su 6 luci |
| Bersagli | 24 punti col puntatore, 44 col dito, il fuoco sulla TV. | Misure per forma (§4) |
| Tastiera dappertutto | Tab, frecce, Invio ed Esc arrivano ovunque; il fuoco si vede sempre. | Anello di 2 punti, 3:1 |
| Mai solo colore | Ogni stato ha un segno e una parola. | Etichette, biglietti, terminale |
| Testo più grande | Fino al 200%: crescono anche righe e bersagli, i fogli scorrono. | Nessuna parola tagliata |
| Movimento ridotto | Tutte le durate a zero, niente che scorre da solo. | `durata-*` = 0 |
| Lettore di schermo | Ogni segno ha il nome del suo cartellino; l'ordine di lettura è quello del fuoco. | Nomi in `icone.js` |
| Mano sinistra | Tasti del mouse scambiati, pollice a sinistra sul telefono. | Impostazioni › Persone |
| Suoni con parole | Ogni suono ha un biglietto o un cartellino. | Allarme: anche il filo |
| Tempo per leggere | Ciò che chiede qualcosa non sparisce; «Annulla» resta 8 s, poi Ctrl+Z. | `durata-biglietto`, `durata-annulla` |

La simulazione senza rosso e verde (Machado 2009, tavola 27) mostra che sigillo e avviso si somigliano: per questo ogni stato ha anche segno e parola, e `bene` vira verso il blu.

## 11. Dal manuale al codice

| `theme.rs` | Oggi | Nome nuovo | Giorno | Sera |
|---|---|---|---|---|
| `window` | #FFFDF8 | `carta` | #FFFCF7 | #12161D |
| `text` | #102139 | `inchiostro` | #0D1B2E | #EEF2F6 |
| `text2` | #646E7C | `inchiostro-2` | #505966 | #A6AAAF |
| `text3` | #9CA2A9 | `inchiostro-3` | #636A75 | #91959A |
| `sep` | #E5E5E3 | `linea` | #E0DFDD | #2F3339 |
| `control`, `field` | #FFFFFF | `carta-viva` | #FFFFFF | #282C33 |
| `hover` | inchiostro 14/255 | `velo` | rgba(13,27,46,.06) | rgba(238,242,246,.10) |
| `sel_soft` | inchiostro 20/255 | `accento-velo` | rgba(43,89,232,.12) | rgba(51,200,245,.16) |
| `seal` | #DE7B63 | `sigillo` | #C03A20 | #FF6A4D |
| `red` | #C8553D | `sigillo-testo` | #C03A20 | #FF6A4D |
| `yellow` | #D9A441 | `avviso` | #D9A441 | #F5B83D |
| `green` | #5E9B62 | `bene` | #0F7768 | #3DDC97 |
| (accento) | inchiostro | `accento` | #2B59E8 | #33C8F5 |
| `shadow` | alone 110/255 | `alone-foglio`, `alone-menu` | colore dell'ora | nero |
| `glass`, `glass_border` | vetro | — | tolti | |

I tre comandi non stanno in `Theme`: `CTL_COL` in `desk/src/desk.rs` tiene `comando-*` (riposo, passaggio, premuto, segno), `Desk::win_rad` l'angolo 20 e `Desk::ctl` il movimento di 150 ms. Le isole sono `Desk::paint_isole`, quelle in basso `Desk::paint_isole_basso` (misure in `horizon_isole`, tessere tonde `Icons::tonda`), le Regolazioni `Desk::paint_control`.

Passi, uno per PR, ognuno provato nel kernel (QEMU) prima del merge:

1. **Colori**: i valori nuovi in `Luce::tinte` e nei campi di `Theme`, generati da `tokens.json` (per ogni luce, Notte e Contrasto alto compresi). La Sera diventa scura come la Notte.
2. **Segni**: `Sym` ridisegnati dalla griglia di 16 di `icone.js` (stessi nomi), con le quattro correzioni di §6.2.
3. **Tessere**: `AppIcon` diventa la tessera piena del pigmento col segno bianco; file e cartelle come §6.4.
4. **Nomi**: «Rubrica» del tastierino diventa «Contatti».
5. **Caratteri**: Inter al posto di Source Serif 4 e Atkinson Hyperlegible, in tre pesi fissi (200, 400, 600) ridotti ai caratteri latini, perché il kernel legge meglio file piccoli e statici; Source Serif 4 resta per la lettura.

**Lo strato di sistema** (docs/interfaccia-di-sistema.md; i valori standard stanno in `desk/src/stile.rs`: la barra laterale sta a fianco dai 560 punti di foglio, per tutte le app). Le parti ripetute si dichiarano, non si disegnano: l'app dà l'elenco e il sistema mette misure, tessere, scelta e scorrimento. Oggi per la **barra laterale** (`desk/src/lato.rs`): riga alta 32 (a due righe `corpo·5/2+14`), passo 2; segno nudo, oppure **tessera tonda piena** col segno bianco concentrica alla pillola; punto di stato a destra (in riga scelta prende l'inchiostro); occhielli e fili; riga fitta (alta 30, senza spazio) per gli elenchi lunghi; barra d'uso sotto il nome dei dischi. Cambiare una di queste misure in `lato.rs` le cambia in tutte le app con la barra: Impostazioni, File, Server, Dischi, Caratteri, Telefono, Posta, Appunti, Password, Gestionale, Officina e Calendario (22/12/2026). Col dito la riga sale a 46 e il segno resta 24. Negli elenchi del contenuto (file, persone, note, messaggi) la riga scelta è un velo col filo di luce e curva 8; la capsula piena è solo di barre laterali e menu.

## 12. Come si cambia

1. Colori: si cambia `colori.py`, si lancia `python3 design/manuale/colori.py` e la prova deve dire «fallite 0».
2. Icone: si cambia `icone.js`, poi `node design/manuale/esporta.js`.
3. Tavole: si cambia `manuale.html` (o `tavole.js`), poi `node design/manuale/foto.js 1` (la tavola 16 usa le foto del sistema vero: prima `design/banco/fai.sh`) e si guardano le tavole toccate. Si corregge finché non vanno bene; `foto.js 2` per le immagini da mostrare.
4. Una regola nuova si scrive qui e nella tavola che la mostra, nello stesso PR.
