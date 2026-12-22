# Analisi UI/UX del sistema (20/12/2026)

> Richiesta di Ivan (20/12/2026): «analisi UI e UX ora che abbiamo qualche app in più; sistemare le cose
> grafiche poco convincenti e poco funzionanti; aggiungere le funzioni comode e utili».
> Metro: [carta-e-luce.md](carta-e-luce.md) (regole e piano in 8 fasi) e [manuale-design.md](manuale-design.md)
> (2ª edizione, «chiara di giorno, Luce di sera»). Confronto con macOS 26, Windows 11, KDE Plasma 6, GNOME 49.
> Schermate prima/dopo: `design/screens/analisi/`.

## 1. Cosa funziona già bene

- Una grammatica sola: menu del tasto destro come Windows 11, ☰ con i frequenti, Cerca e Indice con una porta
  sola, riga in fondo con tasti ed eco, «Che cos'è?», sigillo che chiude e sigilla con «Annulla» per 8 s.
- Orizzonte a linguette, Tavoli con nome che tornano dopo lo spegnimento, fascicoli a schede.
- Salvataggio continuo, Ctrl+S che sigilla, Alt+Tab, Super+frecce, Stamp = Cattura, Ctrl+Alt+Canc.
- Colori della 2ª edizione nella scrivania (giorno chiaro cobalto, sera scura ciano), Inter, tessere piene.

## 2. Cosa non convince (grafica)

| # | Dove | Problema | Correzione |
|---|---|---|---|
| G1 | Calcolatrice | Copia della calcolatrice dell'iPhone: fondo grigio scuro anche di giorno, tasti arancioni | Carta e luce: carta, tasti `control`, operatori in luce, «=» pieno |
| G2 | Cestino (Orizzonte, File) | Di giorno è bianco su carta: si vedono solo tre righine grigie | Tessera piena d'ardesia col secchio bianco, come le altre |
| G3 | Orizzonte | Linguette inattive senza bordo: con 3-4 fogli i titoli galleggiano in un vuoto di 220 px | Separatore sottile tra le linguette |
| G4 | Nomi | Restano nomi del Mac e d'altri: «Zoom», «Impostazioni del Dock…», «Non disturbare», «Modo scuro» | «Ingrandisci», «Impostazioni dell'Orizzonte…», «Silenzio», «Luce di sera» (regola 5) |
| G5 | Schermata di blocco | Dice «admin» mentre la scrivania dice «utente» | Più avanti con gli account veri |
| G7 | Pannello rapido di sera | Pillole ciano col testo bianco (contrasto 1,9:1), come il «=» della Calcolatrice | Testo scuro sul ciano (`Theme::on`) |
| G8 | Barra di sistema sugli schermi stretti | Sotto 480 punti nome del tavolo, data e ora si sovrapponevano | Solo l'ora a sinistra, come sui telefoni |
| G6 | Avvisi | Biglietti 4,5 s (la regola dice 9 s); tutti subito, nessun livello | Carta quieta: biglietti 9 s; persone (Messaggi, Posta, Telefono, Calendario) e risposte ai gesti (File, Impostazioni) subito, il resto in Avvisi e un biglietto solo alle 9, 16 e 19; raffica (più di 3 in un minuto) = la fonte tace 2 minuti; sveglie sempre |

## 3. Cosa manca (funzioni comode)

Confronto con le scorciatoie che una persona si aspetta da Windows, KDE e GNOME:

| # | Funzione | Windows / KDE / GNOME | HaikuOS prima | Ora |
|---|---|---|---|---|
| F1 | Chiudi foglio | Alt+F4 | solo Ctrl+W | Alt+F4 |
| F2 | Apri File | Super+E (Win, KDE) | no | Super+E |
| F3 | Pannello rapido | Win+A, GNOME Super+S | solo clic | Super+A |
| F4 | Avvisi e calendario | Win+N, GNOME Super+V | solo clic | Super+N |
| F5 | Vassoio degli appunti | Win+V, Klipper | un solo testo copiato | Super+V: ultime 8 cose copiate |
| F6 | Apri il preferito n | Super+1…9 (Win, KDE, GNOME) | no | Super+1…9 |
| F7 | Elenco dei tasti | GNOME Ctrl+?, KDE «Scorciatoie» | solo Maiusc+F1 per un elemento | Super+/ : foglio dei tasti del sistema |
| F8 | Lente | Win+più/meno, GNOME Zoom | no | Super+più/meno |
| F9 | Contrasto alto | Win, GNOME, KDE | no (§10 del manuale lo promette, 7:1) | Pannello rapido e Super+Alt+C, resta nelle scelte della persona |
| F10 | Movimento ridotto | tutti | solo da Avanzate | resta nelle Impostazioni |
| F11 | Trascina un file su un'app | tutti | solo sul Cestino | su una tessera, una linguetta o un foglio: apre con quell'app; anche i file portati fuori da File (`App::carried`), col segno del file accanto al puntatore e un filo di luce su dove cade; sul Cestino ci vanno (`design/screens/analisi/porta-su-app.png`) |
| F16 | Frecce ovunque | Win+T, frecce sulla scrivania e in Visualizzazione attività; GNOME e KDE uguali | frecce solo nei menu, nell'Indice e nel Pannello rapido | anche icone della scrivania, Orizzonte (Super+T: ←→, Invio apre, Esc torna), Tavoli (Super+Tab: frecce tra i fogli, Invio) e Avvisi (↑↓, Invio apre l'app, Canc toglie; anche il clic su una carta apre); filo di luce sulla scelta e il lettore la dice (`design/screens/analisi/frecce.png`) |
| F17 | Barra di sistema protetta | UAC sul desktop sicuro (Windows), «Esc per uscire» dei browser a schermo intero | password in un riquadro scuro in mezzo, uguale a quello che un'app potrebbe disegnare; a schermo intero nessuna scritta per uscire | la password pende dalla barra di sistema, che ricompare anche sopra lo schermo intero e resta chiara mentre il resto si vela (Super non la chiude: un riquadro finto sparisce sotto l'Indice); entrando a schermo intero «Esc o F11 per uscire» per 2,5 s, e a schermo intero F11 è del sistema prima che dell'app; passando sopra un'intestazione vera si accende la sua linguetta nell'Orizzonte, una finta non accende niente (`design/screens/analisi/protetta.png`) |
| F18 | Apri con e app predefinite | «Apri con ›» e «Scegli un'altra app: Sempre / Solo una volta» (Windows 11), «Apri con» e App predefinite (GNOME), Associazioni di file (KDE) | solo «Apri con Anteprima» in File; nessuna scelta dell'app per tipo; nessun menu sulle icone della scrivania | tasto destro su un file (File o scrivania, anche col tasto Menu): «Apri con ›» apre accanto al menu, come KDE, Windows e macOS, le app che sanno aprirlo con la loro tessera, «predefinita» scritta sulla prima (testi: Testo e Anteprima; immagini: Anteprima e Foto, che ora apre la foto data); in fondo la casella «Usa sempre per i file .jpg» rende l'app scelta la predefinita dell'estensione, per persona e anche dopo il riavvio (prima: tre liste una al posto dell'altra, senza icone, Ivan 21/12 «fai meglio la scelta»); la lista resta aperta andando in diagonale verso di lei (triangolo come sul Mac), → ci entra e ← ne esce con la tastiera; Impostazioni › App predefinite elenca le scelte e le toglie (`design/screens/analisi/apri-con.png`) |
| F19 | Menu del file intero e Proprietà | Proprietà (Alt+Invio) di Windows, Ottieni informazioni (Cmd+I) del Finder, Proprietà di Dolphin; menu del file con Apri, Apri con, Taglia, Copia, Rinomina, Duplica, Copia percorso, Proprietà | sulla scrivania il menu del file aveva solo Apri, Apri con e Cestino; in File «Proprietà» apriva solo l'ispettore di lato (che resta, ora con Ctrl+Alt+I) e Taglia e Copia restavano dentro File | lo stesso menu del file sulla scrivania e in File, entro le 12 voci: in fila Taglia, Copia, Rinomina…, Invia a…, Cestino; poi Apri, Apri con ›, Anteprima rapida, Copia percorso e in fondo Proprietà (Duplica resta a Ctrl+D e «Sigilla ora» sta nelle Proprietà: il posto è andato a F20); i tasti come sugli altri sistemi anche sulla scrivania (F2, Ctrl+X/C/V/D, Alt+Invio) e un solo appunto dei file tra scrivania e File; le Proprietà stanno in una finestra a parte, una per file, che si sposta e se ne aprono più d'una (scelta di Ivan 21/12 tra isola, finestra e scheda in mezzo; la prima prova a scheda in mezzo non lo convinceva): miniatura, nome da cambiare (clic o F2), schede Generale (tipo, «Si apre con» con la sola app predefinita, perché un tipo ha una sola app, posizione coi nomi di File che apre File sul file, dimensione e byte, data, etichette) e Dettagli (pixel, righe e parole, titolo, artista e durata, versioni con «Sigilla ora», commento); Esc chiude, sulla PSP si stringe (`design/screens/analisi/proprieta.png`) |
| F20 | Imposta come sfondo, Comprimi ed Estrai | «Imposta come sfondo» di Windows e del Finder, «Comprimi in file ZIP» ed «Estrai tutto» di Windows, «Comprimi» del Finder, «Comprimi…» ed «Estrai qui» di GNOME File e Dolphin | lo sfondo si cambiava solo nelle Impostazioni, fra tre disegni; nessun archivio | nel menu di una foto «Imposta come sfondo»: la foto riempie lo schermo ritagliata al centro, resta nei tavoli della persona, Ctrl+Z torna allo sfondo di prima e nelle Impostazioni compare la scelta «Immagine»; «Comprimi» fa «Nome.zip» accanto (in File anche più file insieme: «Archivio.zip»), uno ZIP vero con DEFLATE e nomi in UTF-8 che apre qualunque sistema: le foto ci entrano in JPEG o PNG, ciò che qui non ha byte veri (musica e filmati di prova) porta anche una ricetta nel campo extra «HK» e torna identico; su un archivio c'è «Estrai qui» al posto di Comprimi, e Apri lo estrae e apre quel che n'esce, come GNOME File e il Mac; una cosa sola in cima esce così com'è, più cose vanno in una cartella col nome dell'archivio; «..» non esce dalla cartella, i resti del Mac restano fuori, le voci rovinate (CRC) si saltano (`design/screens/analisi/archivi.png`) |
| F15 | Appunti condivisi | ovvio ovunque | Testo e Documenti avevano appunti propri: copiare lì e incollare nel Terminale non andava | un appunto solo per tutte le app |
| F12 | Diario annullabile della scrivania | (nessuno) | Annulla solo dentro File | Ctrl+Z senza fogli davanti, o «Annulla «…»» nel menu della scrivania: Cestino (anche Canc), nuova cartella, contrasto, Luce di sera, Silenzio |
| F13 | Lettore di schermo | Assistente vocale, Orca | no | Super+Ctrl+Invio: dice cosa ha il fuoco (voce di menu con spiegazione e tasto, scelta dell'Indice, foglio davanti) come sottotitolo e a voce: `voce/` (haiku-voce: pezzi di voce vera letti da Kokoro-82M, ricuciti in Rust con TD-PSOLA, no_std, interi, 1,2 MB; un riconoscitore vocale capisce l'81% delle parole e il 96% delle lettere, eSpeak 63% e 88%, Kokoro intero 90% e 97%) suona sull'AC97: la scheda mette in coda solo voce vera, la fine della frase esce subito e una frase nuova butta la coda di quella di prima (`x86/scripts/test-voce.sh`) |
| F14 | Foglio del giorno, ritagli, cartellini | widget | dati finti («12° sereno») | Foglio del giorno (Super+N): avvisi per app, mese, eventi del Calendario e prossima sveglia; cartellini dei timer di Orologio appesi alla barra a destra (al massimo 3, entro 8 ore, «5 min» e nell'ultimo minuto i secondi, ridisegnati solo loro; un clic apre Orologio sui timer, `design/screens/analisi/cartellini.png`) |

## 4. Priorità

1. **Subito, PR piccole** (questo giro): G1-G4, F1-F11. Codice nella scrivania (`desk/`), nessuna app nuova toccata.
2. **Fase 7** di Carta e luce: carta quieta (G6), diario annullabile (F12), Foglio del giorno e cartellini (F14).
3. **Fase 8**: lettore di schermo (F13), frecce ovunque (F16), barra di sistema protetta (F17), GBA.

Regole seguite: ogni funzione ha il gesto classico (regola 2), passa dall'elenco dei verbi (si trova in Cerca e
nel foglio dei tasti), non aggiunge disegni ogni fotogramma (regola 3, macchina lenta).
