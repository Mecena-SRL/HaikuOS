# HaikuOS — primi passi

Benvenuto in HaikuOS. Questa guida ti accompagna nei primi minuti sulla scrivania: dove
sono le cose, come si aprono le app e quali tasti fanno risparmiare tempo. Si legge in
dieci minuti e si ritrova sempre in **Biblioteca**, nella raccolta *Manuali di HaikuOS*.

> Il tasto **Cmd** è il tasto Super (quello col logo); anche **Ctrl** funziona al suo posto.

## La scrivania in un colpo d'occhio

La scrivania ha tre parti fisse:

- **La barra in alto.** A sinistra il logo e i menu dell'app attiva (Archivio, Vista…), al
  centro data e ora (un clic apre notifiche e calendario), a destra la ricerca e la pillola
  di stato con rete, volume e batteria.
- **Il Dock.** In basso, fluttuante: le app preferite, un puntino sotto quelle aperte, il
  Cestino in fondo. Passa sopra con il mouse e le icone si ingrandiscono.
- **Le finestre.** Semafori a sinistra (chiudi, riduci, schermo intero), barra degli
  strumenti fusa nel titolo, angoli arrotondati.

## Aprire un'app

Ci sono quattro strade, scegli la tua:

1. Un clic sull'icona nel **Dock**.
2. **Cmd Spazio** apre Spotlight: scrivi le prime lettere («bib» per Biblioteca) e premi
   Invio. Spotlight trova anche i file e il testo *dentro* i documenti.
3. **F4** apre il Launchpad, la griglia di tutte le app; trascina un'app su un'altra per
   farne una cartella.
4. Un doppio clic su un file in **File**: si apre con l'app giusta (un `.epub` in
   Biblioteca, una foto in Kairos, un brano in Musica).

## Le finestre

| Gesto | Cosa fa |
|---|---|
| Trascina la barra del titolo | Sposta la finestra |
| Trascina un bordo o un angolo | Ridimensiona |
| Doppio clic sulla barra | Ingrandisci |
| Trascina contro un bordo dello schermo | Affianca a metà schermo |
| Semaforo verde | Schermo intero, su una scrivania propria |

Le scorciatoie: **Cmd W** chiude la finestra, **Cmd Q** esce dall'app, **Cmd M** la riduce
nel Dock, **Cmd H** la nasconde, **Ctrl Cmd F** passa a schermo intero.

## Più scrivanie

Con tante finestre aperte conviene dividerle:

- **Super** da solo, oppure **Ctrl ↑**, apre *Mission Control*: tutte le finestre in
  miniatura e le scrivanie in alto. Trascina una finestra su un'altra scrivania.
- **Ctrl ←** e **Ctrl →** passano da una scrivania all'altra.
- **Ctrl ↓** mostra solo le finestre dell'app attiva.
- **Cmd Tab** passa da un'app all'altra, **Alt Tab** tra le finestre con le miniature.

C'è sempre una scrivania vuota in fondo: basta portarci una finestra per usarla.

## I file

L'app **File** unisce Finder e Dolphin: barra del percorso modificabile (**Cmd L**), viste
a icone, elenco, colonne e galleria (**Cmd 1** … **Cmd 4**), schede (**Cmd T**), vista
divisa e terminale integrato (**F4**).

- **Spazio** su un file apre l'*anteprima rapida*; le frecce scorrono gli altri file.
- **Invio** rinomina, **Cmd ⌫** sposta nel Cestino, **Cmd Maiusc ⌫** lo svuota.
- **Cmd Maiusc D / H / O / A** vanno a Scrivania, Inizio, Documenti, Applicazioni.

Le tue cartelle sono in **Inizio**: Documenti, Download, Immagini, Musica, Filmati.

## Le app della suite

| App | Per | Manuale |
|---|---|---|
| Kairos | Album di foto, ricordi e ritocchi veloci | [Kairos](kairos.md) |
| Lumen | Sviluppo fotografico professionale | [Lumen](lumen.md) |
| Musica | Ascoltare brani e guardare filmati | [Musica](musica.md) |
| Diapason | Comporre musica a tracce | [Diapason](diapason.md) |
| Moviola | Montare video | [Moviola](moviola.md) |
| Biblioteca | Leggere libri, PDF e questi manuali | [Biblioteca](biblioteca.md) |

Tutte usano **prisma**, il motore dei formati: PNG, JPEG, WebP, MP3, FLAC, Ogg, MP4, MKV e
altri ancora. Cosa legge e scrive, e il suo comando, sono nel manuale
[Prisma](prisma.md).

## Istantanee

- **Cmd Maiusc 3**: tutto lo schermo.
- **Cmd Maiusc 4**: trascina un riquadro (Spazio per una finestra intera).
- **Cmd Maiusc 5**: la barra Istantanea, anche per **registrare lo schermo**.

L'immagine finisce sulla scrivania, con una miniatura in basso a destra per un attimo.

## Le Impostazioni

Si aprono dal Dock o con Spotlight. Le sezioni più usate:

- **Aspetto**: chiaro, scuro o automatico, colore d'accento, disposizione come macOS,
  GNOME o KDE.
- **Dock**: posizione, dimensione, ingrandimento, nascondi automaticamente.
- **Tastiera e scorciatoie**: l'elenco completo dei tasti.
- **Password e sicurezza**: la password della schermata di blocco (**Ctrl Cmd Q** blocca).

## Se qualcosa si blocca

**Cmd Alt Esc** apre *Forza l'uscita*: scegli l'app e chiudila. I documenti delle app della
suite si salvano a ogni modifica.

## Cosa manca

- Il file system della scrivania vive in memoria: quello che crei non sopravvive al
  riavvio.
- La grafica è disegnata dal processore, senza accelerazione della scheda video.
- È provato in QEMU e sull'host; sull'hardware vero va ancora verificato.
