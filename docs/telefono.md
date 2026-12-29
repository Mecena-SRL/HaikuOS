# Il telefono

Ivan (17/12/2026): «come la faresti l'interfaccia su un telefono?», con un'identità per dispositivo come
iPhone/iPad/Mac o Android/Samsung. Parte di [forme.md](forme.md) (regole, soglie, passi 1-4) e
[carta-e-luce.md](carta-e-luce.md) (identità). Qui: la forma telefono (< 600 punti, tocco).

**Principio.** Un foglio alla volta, tutti i comandi sotto il pollice, la stessa grammatica della
scrivania, nessun gesto nascosto senza un modo visibile equivalente.

![Inizio, Indice, Cerca](../design/screens/identity/telefono-inizio.png)

## 1. Schermate (360×780, `HAIKU_TOUCH=1 preview 360 780 DIR telefono`)

| Schermata | Com'è | File |
| --- | --- | --- |
| Inizio | Il tavolo: sfondo con la luce dell'ora, file e Ritagli sul tavolo (nessuna pagina di icone), barra di sistema in alto, **lineetta** in basso (§2) | `telefono-inizio.png` |
| Indice e Cerca | Si apre dal tasto Indice dell'Orizzonte. Il campo Cerca è in cima ma la tastiera sale dal basso; le categorie (Recenti, Nuovo, App, Luoghi, Comandi, Impostazioni) sono una fila scorrevole sotto il pollice; scrivere filtra app, file e comandi | `telefono-indice.png` |
| App aperta | A tutto schermo, da bordo a bordo: nessuna intestazione né riga in fondo. In cima la **riga del titolo** (§5): titolo grande, a destra i verbi dell'app col solo segno e il ☰; nelle pagine interne ‹ e il titolo della pagina | `telefono-app.png` |
| Cambio foglio | Lineetta tirata su e ferma (fogli aperti) o di lato (foglio vicino); con la barra riaccesa, le sue linguette | `telefono-fogli.png` |
| Avvisi | Foglio del giorno dall'orologio: avvisi (Persone subito, resto agli appuntamenti 9/16/19), calendario, Oggi | `telefono-avvisi.png` |
| Impostazioni rapide | Pannello dalla zona di stato: volume, luminosità, Wi-Fi, Bluetooth, Modo scuro, Non disturbare, Uso in aereo, media, Impostazioni, Blocca | `telefono-rapide.png` |

![Riga del titolo](../design/screens/identity/telefono-app.png)
![Fogli](../design/screens/identity/telefono-fogli.png)
![Avvisi](../design/screens/identity/telefono-avvisi.png)
![Impostazioni rapide](../design/screens/identity/telefono-rapide.png)

## 2. Gesti del tocco

Regola: **ogni gesto ha un posto visibile equivalente** e nessun gesto è l'unico modo.

| Gesto | Fa | Equivalente visibile |
| --- | --- | --- |
| Tocco | Conferma | — |
| Tocco lungo (0,4 s, come il sigillo) | Menu dell'oggetto (stessa lista della scrivania, con la fila di segni in cima) | ☰ del foglio; Maiusc+F10 |
| Scorri dal bordo sinistro | Indietro (vale per il foglio; sul primo schermo di un'app chiude) | tasto ‹ nell'intestazione |
| Tira su la lineetta | Inizio | Orizzonte, se riacceso |
| Tira su la lineetta e tieni | Fogli aperti | linguette dell'Orizzonte |
| Scorri la lineetta di lato | Foglio precedente/successivo | linguette |
| Scorri dall'alto, a sinistra / a destra | Avvisi / Impostazioni rapide | tocco sull'ora / sui segni di stato |
| Scorri in lista | Scorre; mai cancella da solo | menu dell'oggetto › Sposta nel Cestino, con «Annulla» |
| Pizzica | Zoom nelle app che lo dichiarano (Foto, Anteprima, Browser) | verbi Zoom avanti/indietro |

**Ivan, 19/12/2026: solo gesti, con la lineetta.** Sul telefono a tocco l'Orizzonte è spento e in fondo resta
una lineetta (alta 20 punti, segno 112×4 color inchiostro): ogni app guadagna la riga più comoda per il pollice.
Chi preferisce i tasti riaccende la barra in Impostazioni › Schermo; il primo avvio insegna i tre gesti. Il
tablet tiene l'Orizzonte.

Niente gesto a più dita, niente scossa, niente doppio tocco sul retro. Tutto è `Key`/`Mods` già
esistenti: il sistema traduce il gesto in Esc, Super, Alt+Spazio, così le app non lo sanno.

**Nel codice (19/12/2026)**: `Desk::lineetta` (telefono a tocco e `Config::barra` spenta), `work()` lascia 20
punti in fondo, `Drag::Gesto` parte dalla striscia o dagli 8 punti del bordo sinistro e `Desk::gesto` al
rilascio decide: su = Inizio (fogli ridotti, come «Mostra la scrivania»; dall'Inizio apre l'Indice, come il
cassetto delle app di Android), su e fermo 0,3 s = fogli aperti, di lato oltre 40 punti = foglio vicino in
ordine di apertura, dal bordo verso destra = Esc. Impostazioni › Schermo e testo › «Barra dei fogli sul
telefono» riaccende l'Orizzonte. Mancano: tocco lungo, scorrere dall'alto, pizzico, e la lezione del primo
avvio. Prova `sul_telefono_a_tocco_la_lineetta_fa_i_gesti`.

## 3. La stessa app, tre identità

Patto app-sistema invariato: l'app dichiara verbi, elenchi, stato e **cosa mostra** (`Ctx::forma` solo per
disporre il contenuto); il sistema disegna le parti. Nomi e verbi non cambiano mai.

| | Telefono | Tablet | Scrivania |
| --- | --- | --- | --- |
| Foglio | uno, tutta area | 1-2 affiancati | liberi |
| Verbi dell'app | barra in fondo | intestazione | intestazione |
| Elenco + dettaglio (File, Posta, Contatti, Musica) | due schermate: elenco, poi dettaglio con ‹ | due colonne | tre colonne con anteprima |
| Menu oggetto | tocco lungo | tocco lungo | tasto destro |
| Bersagli | ≥ 44 punti | ≥ 44 | righe compatte |
| Tastiera | sale dal basso, il foglio scorre sopra | idem | fisica |

Così un'app scritta una volta (come i cuori `apps/*core`) mostra l'identità giusta senza codice per
forma: cambia solo la disposizione che l'app stessa dichiara per larghezza (< 600, 600-840, ≥ 840).

## 4. Da iOS, Android e One UI: cosa sì e cosa no

| Da | Prendiamo | Lasciamo |
| --- | --- | --- |
| iOS/iPadOS | Zona del pollice in basso; tocco lungo per il menu; un solo ritmo di animazione; Cerca come porta unica | Pagine di icone e cartelle; gesto di Indietro come unico modo; Home senza tasto; notch e isola come elemento di interfaccia |
| Android | Indietro dal bordo + tasto; classi di finestra (600/840); impostazioni rapide; avvisi a livelli; barre che nascondono lo scorrimento di sistema | Tre tasti fissi; drawer laterale di ogni app; widget che girano codice da soli; avvisi senza limite per app |
| One UI | **Raggio del pollice**: titoli grandi in alto, comandi in basso (modalità a una mano = mano sinistra o destra in Impostazioni); barra di stato rapida con pannello diviso | Edge panel (gesto nascosto), doppio tocco sul retro, gestione multi finestra a fluttuanti |

Identità **Carta e luce** (nessuna copia): fogli di carta, sigillo, luce dell'ora, terracotta solo per
l'attenzione; Ritagli (solo dati, 4 taglie) al posto dei widget; Foglio del giorno e Pannello rapido
al posto di Centro notifiche e Centro di controllo.

## 5. Misure e regole

- Bersaglio ≥ 44 punti (WCAG 2.5.5), a destra e a sinistra a scelta (`mano`); nulla di importante
  nei 24 punti in alto (zona di stato) né vicino al bordo di Indietro (16 punti).
- Il bordo sinistro è di Indietro anche quando l'app ha un cassetto: l'app non può reclamarlo.
- Tastiera: il foglio scorre perché il campo resti visibile.
- Orientamento: in orizzontale ≥ 600 punti diventa Tablet; sotto resta Telefono con barra più bassa.
- Un'app a schermo intero (Scena, giochi) usa `App::bare`; Indietro lunga o i tre punti di sistema
  tornano sempre: nessun foglio senza uscita.
- Giochi: tasti virtuali sono dell'app (`Ctx::forma`); il sistema si apre con il bordo basso tenuto 0,4 s.

### 5.1 Riga del titolo (Ivan, 19/12/2026: «tutto schermo come le immagini di prima»)

Sul telefono a tocco ogni app è a tutto schermo, come nelle tavole di Telefono e Contatti: niente
intestazione del foglio (linguetta, glifo, sigillo, angolo piegato), niente righe di separazione, niente
riga in fondo; sotto c'è solo la lineetta. La barra di stato prende il colore della pagina e tiene solo
l'ora a sinistra (tocco = Avvisi) e i segni a destra con la carica (tocco = Impostazioni rapide).

La prima riga della pagina, alta 56 punti, la disegna il sistema (`Desk::paint_riga`) con quel che l'app
dichiara:

| Parte | Da dove | Com'è |
| --- | --- | --- |
| Titolo | `App::title`; nelle pagine interne `App::pagina` (record 8 per le app isolate) | grande (1,7 volte il testo, grassetto) a 16 punti dal bordo; quello della pagina più piccolo (1,2 volte), accanto a ‹; vuoto = nessun titolo, quando la pagina ha già il nome in grande (chiamata, scheda di una persona) |
| ‹ (o ×) | il verbo di `App::head` col segno Indietro (o Chiudi) | a sinistra, 44×44; il tocco esegue il verbo: l'app torna indietro come con Esc o dal bordo sinistro |
| Verbi | gli altri verbi di `App::head`, in ordine | a destra, col solo segno, 44×44, finché lasciano al titolo metà riga (di solito 2, al massimo 3); un verbo senza segno è un pulsante pieno di luce con la parola («Fatto») |
| ☰ | sempre | ultimo a destra: tutti i comandi (`App::menus`), «Cerca un comando» e «Chiudi» |

L'azione principale di una pagina, se ce n'è una (Telefono: «Tastiera»), la disegna l'app come pulsante
grande in basso a destra, sotto il pollice. Senza tocco (PSP col mouse) resta l'intestazione di sempre
e i verbi stanno nella sua zona libera. Prova `sul_telefono_i_verbi_stanno_nella_riga_del_titolo_e_alt_apre_il_menu`.

## 6. Stato e prossimo

- **Fatto**: forma, Indice, Avvisi, Pannello rapido (anteprime sopra), lineetta coi gesti al posto dell'Orizzonte (§2), app a tutto schermo con la riga del titolo al posto dell'intestazione e della barra dei verbi in basso (§5.1).
- **Da fare, in ordine**: 1) gli altri gesti del tocco (§2); 2) elenco/dettaglio a due
  schermate nelle app a colonne; 3) tastiera a schermo e scorrimento sopra di essa; 4) prova sul
  telefono vero (`telefono-hardware`).

## 7. L'app Telefono in ogni forma (19/12/2026)

Ivan: «mostrami l'app telefono con il tastierino numerico su telefono, su tablet e desktop» (prima versione,
#720), poi: «un'app molto avanzata», con registrazione e anti spam; il tastierino tondo «non mi fa impazzire»,
via la barra in basso (scelta: solo gesti, §2), tablet e scrivania da rifare. Pagina
`design/screens/telefono-app/telefono-app.html`, tavole `00-tasti`, `01-tocco`, `02-protezione`, `03-tablet`,
`04-scrivania` (`PAGINA=… OUT=… node design/manuale/foto.js 1`).

| | Tastierino 240×320 | Telefono 384×640 | Tablet 960×600 | Scrivania 1280×800 |
| --- | --- | --- | --- | --- |
| Pagina | linguette Componi, Chiamate, Contatti | Chiamate: preferiti, filtri, elenco | colonna del telefono + persona scelta | laterale, elenco, chiamata in corso |
| Cifre | tasti veri | tessere da 56 in un vassoio che sale da «Tastiera» | tessere da 44 nella colonna | tastiera del computer; tessere da 38 per il mouse |
| Chiama | verde (e OK) | pillola verde al centro, sotto le cifre | idem | idem, Invio |
| Termina | rosso | pillola corallo in fondo | idem | idem, Ctrl+Invio |
| In fondo | tasti funzione | lineetta | Orizzonte | riga in fondo e Orizzonte |

Funzioni, tutte sul dispositivo (voci e testi non vanno in rete):
- **Filtro chiamate**: agli sconosciuti e al sospetto spam risponde l'assistente, chiede nome e motivo e
  scrive dal vivo; Rispondi, Rifiuta e blocca, risposte pronte lette ad alta voce. Tastierino: OK = Filtra.
- **Spam e Protezione**: segnalazioni con numero e categoria, oltre 50 non squilla; Protezione conta le
  chiamate fermate e raccoglie filtro, numeri bloccati, Registro delle opposizioni.
- **Registrazione**: Registra fra i comandi in chiamata (corallo, «REG» o «Registrazione · 03:51» in alto);
  **avviso all'altra persona acceso di serie**; file cifrato sul telefono; trascrizione dal vivo, «In breve»
  con Al Calendario e Promemoria. In Italia chi partecipa può registrare, ma diffondere per nuocere è reato
  (art. 617-septies c.p.) e il GDPR limita l'uso: da qui l'avviso e il file che non esce.
- **Menu vocale a pulsanti**: il «premi 1, premi 2» diventa pulsanti. **Aspetta per me**: in attesa la linea
  resta in silenzio e il telefono suona quando risponde una persona.

Regole:
- **Chiama verde (`bene`), Termina corallo (`distintivo`)** in ogni forma e luce; il verde sta sotto le cifre.
- Vicino al numero compare chi ce l'ha in Contatti (cifre già scritte in grassetto); le cifre trovano anche i
  nomi (4-4-8 → «Giulia»).
- Una pagina sola, **Chiamate** (non più Recenti): il verde a numero vuoto la apre. In chiamata il rosso è
  Termina (`App::claims`), fuori resta Super = Indice ([tastierino.md](tastierino.md)).
- Ogni riga dice cosa è successo: verso (↗ ↙), durata, registrata (punto corallo), filtrata (scudo), persa
  (corallo), segreteria (vassoio).
- Da portare nel manuale: segni `cancella` (⌫) e `vieta` (blocca un numero), tessere e vassoio, pillole,
  lineetta, filtri, `rec`, comandi in chiamata, menu vocale (componenti.css e bundle.css del design system).

### 7.1 Nel programma (19/12/2026, approvato da Ivan: «molto molto bene, vuoi scrivere il programma»)

Cuore `apps/telefonocore` (`haiku-telefono`, no_std + alloc, 9 prove): `Telefono` sopra `Phone<SimModem>`
di `haiku-phonecore`, disegno a comandi in `draw.rs` per forma (larghezza: < 300 tasti, < 600 telefono,
< 1000 tablet, poi scrivania), dichiarazione con ☰, verbi, stato e promemoria (record 7). Lo usano l'app
isolata `apps/telefono` (file `telefono` nella sua cartella, ora da `Call::Time`, 1040×660) e l'involucro
della scrivania `desk/src/apps/phone.rs`. Gli SMS sono diventati l'app **Messaggi** (`AppKind::Messages`,
`desk/src/apps/messages.rs`, prima voce del menu del telefono a tasti). Sul telefono a tasti il rosso in
chiamata è Termina: `App::rosso`, chiesto prima dell'Indice.

Dal 28/12/2026 nel sistema vero non c'è più niente di inventato: senza una linea le chiamate non partono
(«Nessuna linea»), la cronologia comincia vuota e cercando si trova chi è in rubrica. Modem, chiamate e
dati delle tavole restano solo in prove e anteprime.

Cosa c'è e manca oggi, e le chiamate con un account SIP: [telefono-app.md](telefono-app.md).

Cosa manca ancora: il modem (`SimModem` fa da coda dei comandi), la voce (trascrizione, assistente
e menu vocale ricevono frasi da `Telefono::voce`, non c'è ancora un motore che ascolti), l'audio delle
registrazioni (il lettore conta il tempo e segue la trascrizione), le segnalazioni di spam (solo quelle di
questo telefono). Non ancora: «Al Calendario», «Aggiungi» in chiamata, la persona scelta a destra sul
tablet (verrà con la scheda di Contatti). La scrivania è ancora alla prima edizione di Carta e luce.

Anteprime: `HAIKU_TOUCH=1 preview 384 640 DIR telefono_app` (e 960 600 tablet, 1280 800 scrivania, 240 320
a tasti; `HAIKU_SCALE=2` per i pixel doppi). Tavole in `design/screens/telefono-app/programma-*.png`.

Lo stesso giorno, Ivan: «non mi fa impazzire adesso, con la barra superiore dell'app, tutto schermo come le
immagini di prima». Sul telefono a tocco l'intestazione del foglio è diventata la riga del titolo (§5.1):
il cuore non disegna più la sua barra «‹ titolo» né lo scudo accanto a Cerca, ma dichiara sulla prima
pagina il verbo Protezione (scudo) e nelle altre il verbo Indietro (segno 4, voce 41) col titolo della
pagina (record 8: Tastiera, il nome nella scheda, Protezione, Numeri bloccati; vuoto in chiamata, dove ‹
c'è solo con la tastiera aperta).
