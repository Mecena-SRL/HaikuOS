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
| Inizio | Il tavolo: sfondo con la luce dell'ora, file e Ritagli sul tavolo (nessuna pagina di icone), barra di sistema in alto, **Orizzonte** in basso | `telefono-inizio.png` |
| Indice e Cerca | Si apre dal tasto Indice dell'Orizzonte. Il campo Cerca è in cima ma la tastiera sale dal basso; le categorie (Recenti, Nuovo, App, Luoghi, Comandi, Impostazioni) sono una fila scorrevole sotto il pollice; scrivere filtra app, file e comandi | `telefono-indice.png` |
| App aperta | Il foglio riempie l'area. Intestazione sottile (titolo, ☰, sigillo); i **verbi dell'app** (`App::head`, max 3) scendono in una **barra in fondo** con segno e parola | `telefono-app.png` |
| Cambio foglio | Linguette dell'Orizzonte (un tocco) o selettore dei fogli (oggi Alt+Tab; tasto Fogli e scorrimento dell'Orizzonte sono da fare, §2) | `telefono-fogli.png` |
| Avvisi | Foglio del giorno dall'orologio: avvisi (Persone subito, resto agli appuntamenti 9/16/19), calendario, Oggi | `telefono-avvisi.png` |
| Impostazioni rapide | Pannello dalla zona di stato: volume, luminosità, Wi-Fi, Bluetooth, Modo scuro, Non disturbare, Uso in aereo, media, Impostazioni, Blocca | `telefono-rapide.png` |

![Verbi in fondo](../design/screens/identity/telefono-app.png)
![Fogli](../design/screens/identity/telefono-fogli.png)
![Avvisi](../design/screens/identity/telefono-avvisi.png)
![Impostazioni rapide](../design/screens/identity/telefono-rapide.png)

## 2. Gesti del tocco (da fare: il «Prossimo» di forme.md)

Regola: **ogni gesto ha un posto visibile equivalente** e nessun gesto è l'unico modo.

| Gesto | Fa | Equivalente visibile |
| --- | --- | --- |
| Tocco | Conferma | — |
| Tocco lungo (0,4 s, come il sigillo) | Menu dell'oggetto (stessa lista della scrivania, con la fila di segni in cima) | ☰ del foglio; Maiusc+F10 |
| Scorri dal bordo sinistro | Indietro (vale per il foglio; sul primo schermo di un'app chiude) | tasto ‹ nell'intestazione |
| Scorri dal basso (dall'Orizzonte) | Indice | tasto Indice dell'Orizzonte |
| Scorri l'Orizzonte di lato | Foglio precedente/successivo | linguette |
| Scorri dall'alto, a sinistra / a destra | Avvisi / Impostazioni rapide | tocco sull'ora / sui segni di stato |
| Scorri in lista | Scorre; mai cancella da solo | menu dell'oggetto › Sposta nel Cestino, con «Annulla» |
| Pizzica | Zoom nelle app che lo dichiarano (Foto, Anteprima, Browser) | verbi Zoom avanti/indietro |

Niente gesto a più dita, niente scossa, niente doppio tocco sul retro. Tutto è `Key`/`Mods` già
esistenti: il sistema traduce il gesto in Esc, Super, Alt+Spazio, così le app non lo sanno.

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
- Tastiera: il foglio scorre perché il campo resti visibile; la barra dei verbi sale con la tastiera.
- Orientamento: in orizzontale ≥ 600 punti diventa Tablet; sotto resta Telefono con barra più bassa.
- Un'app a schermo intero (Scena, giochi) usa `App::bare`; Indietro lunga o i tre punti di sistema
  tornano sempre: nessun foglio senza uscita.
- Giochi: tasti virtuali sono dell'app (`Ctx::forma`); il sistema si apre con il bordo basso tenuto 0,4 s.

## 6. Stato e prossimo

- **Fatto**: forma, barra dei verbi in basso, Orizzonte, Indice, Avvisi, Pannello rapido (anteprime sopra).
- **Da fare, in ordine**: 1) gesti del tocco (§2, `desk/src/input.rs` → `Key`); 2) elenco/dettaglio a due
  schermate nelle app a colonne; 3) tastiera a schermo e scorrimento sopra di essa; 4) mano sinistra
  della barra dei verbi; 5) prova sul telefono vero (`telefono-hardware`).

## 7. L'app Telefono in ogni forma (anteprime del 19/12/2026)

Ivan: «mostrami l'app telefono con il tastierino numerico su telefono, su tablet e desktop», il telefono sia
a tasti (come il nuovo 3310) sia a tocco grande come un Nexus 4. Seconda edizione del manuale. Pagina
`design/screens/telefono-app/telefono-app.html`, tavole `00-tasti`, `01-tocco`, `02-tablet`, `03-scrivania`
(`PAGINA=… OUT=… node design/manuale/foto.js 1`).

| | Tastierino 240×320 | Telefono 384×640 | Tablet 960×600 | Scrivania 1280×800 |
| --- | --- | --- | --- | --- |
| Viste | linguette Componi, Recenti, Contatti | schede in alto (come Android 4) | Recenti, Preferiti, Contatti a sinistra; tastiera a destra | laterale, tastiera, corrispondenze e Recenti |
| Cifre | tasti veri | tondi da 62 | tondi da 60 | dalla tastiera (cifre o nome); tondi da 56 per il mouse |
| Chiama | tasto verde (e OK) | tondo verde al centro della barra in basso | tondo verde sotto le cifre | pillola verde sotto le cifre, Invio |
| Termina | tasto rosso | tondo corallo, al posto di Chiama | idem | idem |
| Altri verbi | Opzioni (☰) | Messaggio, Aggiungi ai contatti in basso | zona libera | zona libera |

- **Chiama è verde (`bene`), Termina è corallo (`distintivo`)** in ogni forma e luce, come i tasti fisici; il
  verde sta sempre sotto le cifre.
- Sotto il numero compare chi ce l'ha in Contatti (cifre già scritte in grassetto); tocco, freccia giù o clic.
- Verde a numero vuoto = Recenti. In chiamata il rosso è Termina (l'app lo prende con `App::claims`), fuori
  resta Super = Indice ([tastierino.md](tastierino.md)).
- In chiamata: nome, numero e durata in `cifre`; comandi tondi con la parola (Muto, Tastiera, Vivavoce,
  Aggiungi, Attesa, Video); Indietro lascia la chiamata in corso nell'Orizzonte («Mamma · 04:32»).
- Da portare nel manuale quando Ivan approva: segno `cancella` (⌫, ora solo nella pagina), tastiera
  numerica, tasti verde e corallo, comandi in chiamata, pulsanti della zona libera da 40 sul tocco.
