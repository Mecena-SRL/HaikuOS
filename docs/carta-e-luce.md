# Carta e luce: identità e concetti della scrivania

> Regole vincolanti per `desk/` (x86, ARM64, telefono), decise con Ivan il 12/12/2026.
> Ricerca, alternative scartate e bozze: Doc «HaikuOS: aspetto grafico e personalizzazione»
> (<https://claude.ai/artifact/BcmRSoC3eFbFNqhHbvCqgq>). Il GBA resta su [graphic-bible.md](graphic-bible.md).
> Il 14/12/2026 Ivan ha approvato le otto scelte sui concetti della scrivania (comandi, tasto destro,
> Orizzonte, tavoli, sera, assistente, tasti nei giochi, comodità), già scritte in §2-§5. Ricerca su
> 60 anni di interfacce: Doc «HaikuOS: concetti della scrivania» (<https://claude.ai/artifact/FqQsymXFnvhnBoMhdrP1cu>).

## 1. Regole

1. **Non una copia di macOS.** Niente pallini rosso-giallo-verde, dock che si ingrandisce, vetro, nomi Apple (Spotlight, Launchpad, Mission Control).
2. **Familiare, ma un livello sopra.** Il gesto resta quello che conosci, cambia quello che succede. Ogni gesto nuovo ha sempre anche quello classico.
3. **Leggero.** Ogni disegno si calcola una volta e si richiama dalla cache ([render-cache.md](render-cache.md)); niente trasparenze continue.

![Carta e luce alle quattro ore](../design/screens/identity/carta-e-luce.png)

## 2. Aspetto

Fogli di carta su un tavolo: carta, inchiostro e sigillo sono fissi; la luce cambia con l'ora.

| Elemento | Regola |
|---|---|
| Luce | 4 tavolozze (sotto); dissolvenza di qualche minuto tra due ore. La sera la carta si attenua e si scalda; il tema scuro (tavolozza Notte) è una scelta o un'opzione di accessibilità. Si può fissare una luce |
| Colore forte | Uno solo: il sigillo. I colori pieni delle app solo per icone e giochi |
| Angoli | 6 px; il sigillo è tondo |
| Ombre | Nessuna: alone morbido del colore dell'ora, calcolato una volta |
| Caratteri | Titoli Source Serif 4, testo Atkinson Hyperlegible, codice JetBrains Mono (tutti in `fonts/`) |
| Densità | Ariosa; compatta sotto 400 px di altezza |
| Movimento | Quasi fermo: la finestra si posa come un foglio (0,12 s), nessun rimbalzo |
| Suoni | Pochi e discreti (carta, legno), disattivabili |
| Icone | Tratto d'inchiostro a due tinte su carta; giochi a colori pieni |

| Ora | Cielo (alto → basso) | Carta | Inchiostro | Sigillo |
|---|---|---|---|---|
| Alba 6-9 | `#B8A1D9` → `#F6C7A8` | `#FFF8F4` | `#1E2547` | `#DE7B63` |
| Giorno 9-16 | `#BFDDEE` → `#EEF2EA` | `#FFFDF8` | `#102139` | `#DE7B63` |
| Tramonto 16-19 | `#6B4E8C` → `#F29E6B` | `#FFF6EC` | `#102139` | `#D9654A` |
| Notte (tema scuro, a scelta) | `#0B1426` → `#1B2A4A` | `#1A2D4F` | `#F7EFE7` | `#E88A6F` |

Dalle 19 alle 6, senza tema scuro, resta la carta del tramonto attenuata e più calda.

## 3. Personalizzazione

- **Libero:** luce automatica o fissa, accento (6-8 colori provati per contrasto, o preso dallo sfondo), sfondo, testo 100-200%, densità, carattere dei documenti, movimento e suoni, accessibilità, **Atmosfere** (pacchetti di sfondo, accento, titoli e suoni, scambiabili come file).
- **Comodità:** lato della barra di sistema sui grandi schermi, mano destra o sinistra, profilo dei tasti («PC classico», «HaikuOS», «console»).
- **Fisso:** forma di finestre e pulsanti, posizione dei comandi, logo, sigillo, nomi, griglia, contrasto minimo del testo (il sistema rifiuta combinazioni illeggibili).
- Il configuratore passa da 104 voci a circa 10 scelte più «Avanzate». Tolte le varianti «come macOS, GNOME, KDE».

## 4. Concetti

**Cardine: un solo elenco di verbi.** Ogni app dichiara una volta cosa sa fare (estende `Menu`/`MenuItem` di `desk/src/app.rs` con una riga di spiegazione, sinonimi e il permesso). Da lì nascono menu dell'app, ventaglio, Cerca, riga dei tasti, scorciatoie, aiuto «Che cos'è?», script e assistente (solo con permesso), lettore di schermo, voce.

**Grammatica unica, dal GBA al PC:** frecce, **Conferma** e **Indietro**. Tenere Conferma apre il ventaglio, tenere Indietro apre l'Indice. Sul PC sono Invio, Esc, clic destro e Super; su GBA e PSP in basso c'è sempre la **riga dei tasti**.

![Intestazione e ventaglio](../design/screens/identity/intestazione-ventaglio.png)

| Gesto classico | Cosa succede |
|---|---|
| Menu dell'app | Nella finestra: barra dei menu per le app complesse, ☰ per le semplici |
| Tasto destro | Sul PC l'elenco classico con in cima la **bussola** dei 4 verbi fissi (su Apri, destra Invia, giù Togli, sinistra Info); tenendo premuto e trascinando si apre il **ventaglio**. Su GBA, PSP e tocco il ventaglio |
| Ctrl+S | Il lavoro è già salvato da solo; Ctrl+S **sigilla** una versione (istantanea Kintsugi) |
| Ctrl+Z | Nell'app come sempre; sulla scrivania annulla dal **diario** anche file, installazioni, impostazioni, permessi |
| × in alto a destra | È il sigillo: × al passaggio; tenuto premuto offre riduci, affianca, schermo intero. L'angolo piegato riduce |
| Doppio clic sul titolo | Ingrandisce |
| Tasto Super | **Indice**: app, fogli recenti, comandi, impostazioni, con ricerca. «Nuovo foglio» parte dal documento. Super+Tab mostra i Tavoli, Super+Ctrl+←/→ cambia tavolo |
| Ricerca | **Cerca** trova app, file e comandi, anche per sinonimi; per un comando mostra il tasto e dove sta nel menu, per un file dove si trova |
| Barra delle app | **Orizzonte**: una linguetta di carta per ogni foglio aperto nel tavolo, con nome e piccola icona dell'app; a sinistra i pochi preferiti fissati. Niente ingrandimento, rimbalzi o pallini; uno per schermo. Le app si aprono dall'Indice |
| Stamp | Verbo **Cattura**: schermo, finestra o zona |
| Finestra trascinata | Al bordo affianca; su un'altra finestra crea un fascicolo a schede |
| Copia e incolla | Il **vassoio** mostra le ultime cose copiate; un'app lo legge solo con permesso |
| Scrivanie virtuali | **Tavoli** con nome, ritrovati dopo lo spegnimento. Un tavolo copre tutti gli schermi e uno schermo si può fissare; tavoli per schermo tra le Avanzate |
| File sulla scrivania | Ammessi; la scrivania è il tavolo dei lavori in corso. Dopo 7 giorni **propone** di archiviare: si conferma e si può annullare |
| Notifiche | Tre livelli: allarmi e persone subito, il resto nelle pause (cambio di tavolo, foglio chiuso). Limite per app, raffiche raggruppate, tutto ritrovabile nel diario |
| Assistente | Un solo ingresso, in Cerca, spento all'inizio. Usa solo i verbi dichiarati, chiede il permesso verbo per verbo, mostra il comando prima di eseguirlo e scrive tutto nel diario |

Inoltre:
- **Intestazione del foglio:** titolo e sigillo; i segni di microfono, fotocamera, rete o cuscinetto (Linux, Windows) compaiono solo quando c'è qualcosa di insolito.
- **Barra in alto del sistema:** le app non ci disegnano; password e permessi si chiedono solo lì.
- **Frecce e due tasti:** ogni schermata si usa con frecce, Conferma e Indietro (GBA, PSP, telefono, telecomando).
- **Giochi sul GBA:** fuori dai giochi Start è del sistema e Select dei verbi; dentro un gioco ogni tasto è del gioco e il sistema si apre con L+R+Start.
- **Tasti tolti perché del Mac:** Ctrl+←/→ e Ctrl+1…9 per le scrivanie (ora Super+Ctrl+←/→), F3 panoramica (ora Super+Tab), F4 Applicazioni (ora Indice), Cmd+Maiusc+3/4/5 (ora Stamp). Ctrl e i tasti F tornano alle app.
- **Accessibilità:** ogni elemento disegnato ha nome e verbo dall'elenco.
- **Nomi:** Spotlight → Cerca, Launchpad → Indice, dock → Orizzonte, Mission Control → Tavoli, Centro di controllo → Pannello rapido, Cmd → tasto Super.

## 5. Piano

Una PR per fase, con schermate a 480×272 e 1920×1080 e tempi a freddo e a caldo sul profilo PSP.

1. Colori e caratteri: `theme.rs` con le 4 luci e il sigillo; via i colori Apple da `config.rs`. **Fatta:** luce `Luce` (alba 6-9, giorno 9-16, tramonto 16-19, notte 19-6), alone al posto dell'ombra nera, niente vetro, cielo nuovo, cartelle color sabbia, Atkinson come font di sistema (anche in `haiku-gui`, via Inter: kernel 552 KB più leggero), Source Serif 4 per i titoli (`Face::Title`). PR #654.
2. Elenco dei verbi (prima dell'Indice, che ne ha bisogno): spiegazione e sinonimi per ogni comando, Cerca trova i comandi dell'app attiva; via i tasti del Mac. **Fatta:** `desk/src/verbs.rs` (tabella unica per etichetta o prima parola, `MenuItem::hint`/`also`), Cerca con i comandi dell'app e del sistema (tasto · menu, spiegazione nell'anteprima), Super al sistema e Ctrl/F alle app, Stamp = Cattura (anche da PS/2 e USB). Schermate `design/screens/identity/cerca-*.png`.
3. Orizzonte a linguette, Indice, Tavoli, Cerca al posto di dock, Launchpad, Mission Control, Spotlight. **Orizzonte fatto:** `DockPos::Horizon` (predefinito), una linguetta per foglio aperto del tavolo (`DockItem::Sheet`), Indice e preferiti a sinistra, Cestino a destra; clic = porta davanti o posa, clic destro = menu della finestra; nessun ingrandimento. Ridisegno completo con un'app aperta sulla PSP simulata: 707 ms per 9 app (prima 853). Schermate `design/screens/identity/orizzonte*.png`. **Indice e Tavoli fatti:** l'Indice (`Overlay::Launcher`, predefinito) ha le categorie in fila come l'XMB e le voci in colonna, frecce + Invio + Esc, e scrivendo usa `search_results` di Cerca (una porta sola, anche per i pannelli delle Impostazioni); i Tavoli hanno un nome (barra alta, F2 o doppio clic nella panoramica), non sono più dinamici di base e tornano dopo lo spegnimento con i fogli aperti (`Desk::tables_text`/`load_tables`, `~/Library/Tables` nella casa cifrata dell'utente). Prova nel kernel: `x86/scripts/test-tavoli.sh` (rinomina, foglio aperto, riavvio, tutto torna). Schermate `design/screens/identity/indice*.png`, `tavoli*.png`. PSP simulata: ridisegno 714 ms per 9 app, come con l'Orizzonte.
4. Finestra: intestazione, sigillo, angolo piegato, angoli 6 px, alone; sera attenuata e calda.
5. Ventaglio e bussola, «Che cos'è?», riga dei tasti.
6. Salvataggio continuo, sigilli, «Nuovo foglio».
7. Diario annullabile, vassoio, notifiche a tre livelli, scrivania come tavolo, assistente.
8. Barra di sistema protetta, frecce ovunque, lettore di schermo; Impostazioni: circa 10 scelte, comodità, Avanzate, Atmosfere.

## 6. App per app

Ivan (12/12/2026): «è ancora molto macOS». Si rivede un programma alla volta guardando KDE e GNOME: funzionamento, funzioni, aspetto, personalizzazione. Regole valide per tutte le app:

- **Menu nella finestra (☰)**, non in cima allo schermo. La barra in alto è del sistema: Tavoli a sinistra, ora al centro, stato a destra.
- **Pulsanti della finestra a destra**, simbolici, senza semaforo (fino alla fase 4).
- **Tasti:** Super è del sistema; Ctrl e i tasti F sono dell'app attiva, che li chiede con `App::claims` prima delle scorciatoie del sistema.
- **Invio apre, F2 rinomina, Canc cestina, Ctrl+Z annulla**, con avviso «Annulla» per 8 s.

### File come Dolphin (KDE), PR #655 e #657

Ivan: «il file manager di KDE è eccezionale». Funzioni e disposizione di Dolphin 26, con i colori di Carta e luce.

| | Prima (Finder) | Ora (Dolphin) |
|---|---|---|
| Barra | Titolo e strumenti sopra la barra laterale | Da bordo a bordo: indietro, avanti, viste, Dividi, percorso, Cerca, ☰; i pannelli sotto |
| Luoghi | Preferiti, Posizioni, 7 etichette fisse | Luoghi, Recenti (file e posizioni), Cerca (documenti, immagini, audio, video), Dispositivi con spazio usato, Etichette in uso; aggiungi e togli; F9 |
| Pannelli | Nessuno | Cartelle ad albero (F7), Informazioni (F11) con etichette, valutazione a stelle e commento, Terminale (F4) |
| Viste | Icone, Elenco, Colonne, Galleria | Icone, Compatta, Dettagli ad albero (Ctrl+1…3), Colonne (Ctrl+4); ricordate per cartella; gruppi per nome, tipo, data, dimensione |
| Schede e vista divisa | Schede semplici | Schede con chiusura, Ctrl+Maiusc+T riapre; F3 divide con un percorso per riquadro; Maiusc+F5/F6 copia o sposta nell'altra vista |
| Percorso | Briciole | Briciole con freccia che apre le sottocartelle; F6 o Ctrl+L per scrivere |
| Trascinare | Sposta sempre | Menu al rilascio: Sposta qui, Copia qui, Annulla |
| Annulla | Un passo | Annulla e Ripeti a più livelli (Ctrl+Z, Ctrl+Maiusc+Z) per cestino, copie, spostamenti, nomi |
| Rinomina | Un file | F2 su più file: «#» diventa 1, 2, 3 |
| Ricerca | Solo nome | Barra con Nome o Contenuto, Da qui o Ovunque, tipo di file |
| Selezione | Pillola blu | Velo e filo del sigillo; passaggio del mouse con «+» per aggiungere |
| File nascosti | Mai | Ctrl+H o Alt+., come in KDE e GNOME |

Schermate: `design/screens/identity/file-*.png` (`file-dolphin*.png` per Dolphin). Il passaggio del mouse ridisegna solo la finestra (`Desk::tick`). Restano anche i tasti del Finder (Ctrl+Maiusc+D/H/O/A/G). Prossime app: Terminale, Testo, Foto, Musica; Impostazioni con la fase 8.
