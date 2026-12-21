# Interfacce moderne per schermi piccoli, medi e da telefono

Ivan (17/12/2026): prendere il meglio di Android, Windows Mobile e Phone, Apple (anche «iPhone Duo»,
inteso come Surface Duo a doppio schermo: se intendeva altro, si corregge), GNOME e Symbian, e
riscriverlo in chiave moderna per tre taglie. Segue [telefoni-storici.md](telefoni-storici.md),
[telefono.md](telefono.md), [tastierino.md](tastierino.md) e l'identità
[telefono-identita.md](telefono-identita.md) («Carta e luce»).

Le immagini sono bozze disegnate (non ancora la scrivania vera): [piccolo](../design/screens/telefono-moderno/piccolo.png),
[medio](../design/screens/telefono-moderno/medio.png), [telefono](../design/screens/telefono-moderno/telefono.png),
[doppio schermo](../design/screens/telefono-moderno/doppio-schermo.png).
Anteprime di qualità (HTML con i caratteri veri, `anteprime.html`, fotografate a 2×): [piccolo](../design/screens/telefono-moderno/hq-piccolo.png),
[medio](../design/screens/telefono-moderno/hq-medio.png), [telefono](../design/screens/telefono-moderno/hq-telefono.png),
[doppio schermo](../design/screens/telefono-moderno/hq-doppio.png).

## Cosa prendere da chi

| Da | Prendiamo | Lasciamo |
| --- | --- | --- |
| **Symbian / Nokia** | Tasti funzione con parole; cifre = scorciatoie; griglia 3×4 con la scelta in evidenza; standby attivo (riga viva sotto l'ora) | Menu profondi a livelli, nomi tecnici |
| **Windows Phone / Mobile** | La tipografia come identità (titoli grandi, serif da noi); tessere vive = **Ritagli**; elenco «tutte le app» con **salto per lettera** (A-Z) | Tessere a colori pieni (da noi carta); hub pesanti |
| **Android** | Classi di finestra (piccolo/medio/grande); ricerca **in basso** (pollice); avvisi a livelli; Indietro da bordo con tasto visibile; riga di ricerca nel cassetto | Tre tasti fissi; il colore preso dallo sfondo (da noi accento fisso) |
| **Apple (iOS/iPadOS)** | Dock con pochi preferiti; widget in pila e a 2 taglie; schermata di blocco con ora grande; tocco lungo per il menu | Pagine di icone; vetro; gesti nascosti |
| **GNOME** | «Panoramica» con ricerca in cima e griglia in pagine; app che si adattano alla larghezza (lista-dettaglio); un solo menu ☰ | Niente tasti funzione: da noi restano dove c'è tastierino |
| **Surface Duo** | App su due schermi: lista a sinistra, dettaglio a destra attraverso la cerniera; il foglio si «estende» | Doppio schermo obbligatorio: è solo una forma in più |
| **BlackBerry / webOS** | Tasto Menu = lista dei comandi dell'oggetto; Hub unico per gli avvisi; carte dei fogli aperti | Il trackball; gesti dal basso come unica via |

## Un'identità, tre taglie

Stessi quattro segni su tutte (vedi [telefono-identita.md](telefono-identita.md)): **sigillo** (ancora
sotto il pollice, centro in basso), **foglio** (carta, bordi), **luce** (cielo che segue l'ora) e
**Ritagli** (dati, non codice), con icone a tratto d'inchiostro a due tinte (inchiostro e sabbia).

| | Piccolo 240×320 (tasti) | Medio 320×480 (tocco e tasti) | Telefono 360×780 |
| --- | --- | --- | --- |
| Home | **Standby attivo**: ora serif, riga viva («2 messaggi · Prossimo: Anna 18:00»), 4 scorciatoie, tasti Menu / sigillo OK / Rubrica | Ora, **Ritagli** a 2 colonne (Oggi, Posta, Musica, Meteo), dock di 4 + sigillo | Data grande, Ritagli in pila (Oggi, Musica/Posta, Foto), dock di 4 + sigillo |
| Menu | Griglia 3×4, scelta = tessera d'inchiostro con alone; elenco su richiesta; cifre 1-9 | Ricerca in cima, griglia 4×4 a pagine | **Indice**: foglio dal basso, ricerca in basso col sigillo, categorie, elenco con **salto A-Z** |
| Indietro | Tasto funzione destro | ‹ + bordo sinistro | ‹ + bordo sinistro |
| Comandi dell'app | Tasto sinistro = ☰ | Barra in basso | Barra in basso (verbi) |
| Avvisi | Riga viva; biglietto 9 s | Foglio del giorno dall'alto | Foglio del giorno / impostazioni rapide |

Il **doppio schermo** (due 360×500 con cerniera) usa la stessa grammatica: lista di Rubrica a sinistra,
scheda a destra con i verbi (Chiama, Scrivi, Sito), niente codice dell'app per forma.

## Regole comuni

1. **Una riga viva** in ogni home: tre cose che contano adesso (messaggi, prossimo appuntamento, meteo),
   mai di più; arriva dai Ritagli dichiarati dalle app.
2. **Sigillo sempre al centro in basso** su tocco; sul tastierino è il tasto OK al centro.
3. **Nomi sotto le icone** a tutte le taglie (Nokia/Apple); la scelta è sempre evidente e mai solo
   colore.
4. **Cerca in basso** dove c'è il pollice; in cima solo nel medio (la griglia sta sotto).
5. Ogni gesto ha il suo posto visibile; i gesti dal bordo sono solo scorciatoie.

## Nel codice (passi proposti)

1. `Forma`: oggi Telefono è < 600 punti. Aggiungere la soglia **Compatto/Medio** a ~ 340 punti (stessa
   forma, misure e griglia diverse) e la forma **Doppio** (due aree con cerniera, `Ingressi::schermi`).
2. Home del tastierino a scelta (**Standby / Standby attivo / Oggi**, `Config::home_tasti`), di base
   Standby attivo: riga viva da `App::status` e Ritagli.
3. Home del telefono con Ritagli e dock, Indice con ricerca in basso e salto per lettera.
4. Griglia a pagine nel Medio.
5. Lista-dettaglio nelle app a colonne (Rubrica, Posta, File) con il Doppio come estensione.
