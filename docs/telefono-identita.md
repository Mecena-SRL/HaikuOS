# Identità mobile: ricerca e proposta

Ivan (17/12/2026): ricerca su tutte le interfacce mobile e un'identità forte, da fondere poi con la
scrivania. Segue [telefono.md](telefono.md) e [carta-e-luce.md](carta-e-luce.md). Le note sulle versioni
attuali (iOS 26, Android 16) vengono da confronti di stampa; il resto è storia nota.

## 1. Cosa ha fatto ogni famiglia

| Famiglia | Idea forte | Lezione per noi |
| --- | --- | --- |
| Palm OS, Symbian, BlackBerry 7 (1996-2010) | Poche cose, tasti fisici, tutto in 2 tocchi; app leggerissime | Velocità e poche voci battono la ricchezza. Un tasto sempre uguale (Indietro) |
| iPhone OS → iOS (2007-oggi) | Icone in griglia, un solo tasto Home, manipolazione diretta; poi gesti dal bordo, Liquid Glass in iOS 26 (vetro traslucido) | Il gesto è bello ma invisibile; il vetro costa luce e batteria e leggibilità. Non copiare griglia e vetro |
| Android (2008-oggi) | Indietro/Home/Recenti; Material: carta, elevazione, poi Material You (colore dallo sfondo) e Material 3 Expressive in Android 16 (forme e colore) | Il sistema di **classi di finestra** (600/840) e la carta sono utili; l'espressività da sola non è un'identità |
| One UI (Samsung) | **Viewing area**: titoli grandi in alto, comandi in basso per il pollice; una mano; pannello rapido diviso | Il raggio del pollice è la mossa giusta, già nostra |
| webOS (2009) | **Carte** come fogli: scorri via per chiudere; gesti dall'area sotto lo schermo; notifiche non invasive | Il paragone più vicino ai nostri fogli. Ha ispirato gli stessi gesti di iOS X |
| Windows Phone / Metro (2010) | Tipografia al posto delle icone, tessere vive, panorama | Un'identità riconoscibile viene dal **carattere e dal vuoto**, non dalle icone. Le tessere vive sono i nostri Ritagli |
| BlackBerry 10 (2013) | Scorri dal basso, «Hub», tutto in un posto | Un posto per tutti gli avvisi; il gesto nascosto ha però bisogno di insegnamento |
| Sailfish, Ubuntu Touch (2013) | Gesti dai quattro bordi, nessun tasto; app «ambient» | Quattro bordi con significati diversi sono **troppi**: l'utente li dimentica. Massimo due |
| Firefox OS, KaiOS (2013-oggi) | Web come sistema; tastierino numerico, softkey sinistra/destra | **Softkey**: Conferma e Indietro (come la nostra grammatica sul GBA) funzionano anche con 12 tasti |
| HyperOS, Nothing OS, Pixel | Nothing: punti, monocromo, pochi colori e un carattere; HyperOS: coerenza con altri dispositivi dello stesso marchio | Pochi colori e un segno distintivo (i punti di Nothing) bastano a farsi riconoscere in un secondo |
| Fuchsia, HarmonyOS | Un sistema per telefono, tablet, TV, orologio | Stessa idea di «un sistema, cinque forme»: l'identità deve stare in pochi elementi che sopravvivono ovunque |

**Cinque cose che si ripetono:** (1) il pollice vuole comandi in basso; (2) i gesti nascosti si
dimenticano: serve sempre il gesto visibile; (3) l'identità sta in tipografia, colore e *un* segno, non
nell'ombra o nel vetro; (4) un solo «posto sicuro» che porta sempre a casa; (5) più avvisi non è meglio.

## 2. Proposta: «Carta e luce» sul telefono

Non un'altra identità: il telefono è dove **Carta e luce** diventa più forte, perché ha poco spazio e
quindi pochi elementi. Quattro elementi firma, tutti già nel disegno del sistema:

1. **Il sigillo è il pollice.** Un tondo d'inchiostro con una H di carta, in basso al centro, sempre lo
   stesso, sempre nello stesso punto. Tocco = Indice (e da un'app, torna alle app); tocco lungo (0,4 s) =
   menu del foglio; scorrere verso l'alto = Cerca. Terracotta solo con un puntino quando qualcosa chiede
   attenzione. Sulla scrivania è il sigillo della finestra e il tasto Indice dell'Orizzonte: stesso
   segno, stessi gesti (tenere = menu).
2. **Il foglio si posa e si sfoglia.** Ogni app è un foglio: angolo piegato in alto a sinistra (= Indietro,
   anche come tocco), a destra i **bordi dei fogli sotto** (più bordi = più fogli aperti, massimo 3). Il cambio
   foglio è una pagina che si volta, 0,12 s, nessun rimbalzo. Sulla scrivania: angolo piegato e linguette
   dell'Orizzonte.
3. **Titolo grande, comandi in basso.** Il titolo del foglio è in Source Serif 4 grande (come One UI e
   Metro), si riduce scorrendo; i verbi dell'app stanno in una barra in fondo con il sigillo in mezzo:
   due verbi a sinistra, ☰ e uno a destra. Sulla scrivania gli stessi verbi stanno nell'intestazione.
4. **La luce dell'ora.** Sfondo con cielo che segue l'ora (alba, giorno, tramonto, sera calda) e carta che
   si attenua la sera; niente vetro, niente ombre: un alone sottile del colore dell'ora. È il segno che si
   riconosce tra mille, e costa poco (si calcola una volta).

![Bozza: inizio, foglio, Indice](../design/screens/identity/telefono-bozza.png)

Bozza disegnata (`telefono-bozza.py`, non è ancora la scrivania vera): inizio col tavolo e i Ritagli,
foglio con titolo grande, angolo piegato, bordi dei fogli e barra in fondo, Indice che sale come un foglio.

Cosa **non** prendiamo: vetro e traslucenza (iOS 26), forme e colori espressivi dal wallpaper (Android
16, scelte nostre fisse), pagine di icone, tre tasti, quattro bordi attivi (Sailfish), edge panel
nascosti. Un solo gesto per bordo: sinistro = Indietro, basso = sigillo/Indice; l'alto è Avvisi e
Impostazioni rapide (due mezzi schermi, con il tocco sulle icone di stato come alternativa).

## 3. Come si fonde con la scrivania

| Elemento | Telefono | Scrivania | Perché è lo stesso |
| --- | --- | --- | --- |
| Sigillo | Basso centro, tocco/tenere/su | Sigillo dei fogli; Indice a sinistra dell'Orizzonte | Un gesto = Conferma/Menu/Cerca |
| Foglio | Pieno schermo con bordi dei fogli | Finestra con angolo piegato e linguetta | Stessa carta, stessa regola «× sigilla» |
| Titolo | Serif grande che si riduce | Serif nell'intestazione | Stessa famiglia, scala diversa |
| Verbi | Barra in fondo | Zona libera dell'intestazione | `App::head` uguale |
| Luce | Cielo a tutta altezza | Sfondo e Orizzonte | Una tavolozza `Luce` |
| Ritagli | Tavolo di inizio | Foglio del giorno / tavolo | Dati, mai codice |

Regola di fusione: **la scrivania eredita dal telefono il sigillo come punto fermo e il titolo grande
quando c'è spazio; il telefono eredita dalla scrivania gli stessi nomi e posti dei verbi.** Nessun
elemento esiste in una sola forma.

## 4. Passi (da approvare)

1. Sigillo-pollice e bordi dei fogli nel telefono (Orizzonte telefono → barra col sigillo, `desk/src/desk/`).
2. Gesti del tocco con equivalenti visibili (vedi [telefono.md](telefono.md) §2).
3. Titolo grande che si riduce, come verbo di sistema (`App::head` e `Theme::tocco`).
4. Sigillo come punto fermo anche sulla scrivania (Indice a sinistra dell'Orizzonte uguale al telefono).
5. Prova su PSP simulata: tempi invariati (regola del progetto) e su un telefono vero.
