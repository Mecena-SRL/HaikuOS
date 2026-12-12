# Carta e luce: identità e concetti della scrivania

> Regole vincolanti per `desk/` (x86, ARM64, telefono), decise con Ivan il 12/12/2026.
> Ricerca, alternative scartate e bozze: Doc «HaikuOS: aspetto grafico e personalizzazione»
> (<https://claude.ai/artifact/BcmRSoC3eFbFNqhHbvCqgq>). Il GBA resta su [graphic-bible.md](graphic-bible.md).

## 1. Regole

1. **Non una copia di macOS.** Niente pallini rosso-giallo-verde, dock che si ingrandisce, vetro, nomi Apple (Spotlight, Launchpad, Mission Control).
2. **Familiare, ma un livello sopra.** Il gesto resta quello che conosci, cambia quello che succede. Ogni gesto nuovo ha sempre anche quello classico.
3. **Leggero.** Ogni disegno si calcola una volta e si richiama dalla cache ([render-cache.md](render-cache.md)); niente trasparenze continue.

![Carta e luce alle quattro ore](../design/screens/identity/carta-e-luce.png)

## 2. Aspetto

Fogli di carta su un tavolo: carta, inchiostro e sigillo sono fissi; la luce cambia con l'ora.

| Elemento | Regola |
|---|---|
| Luce | 4 tavolozze (sotto); dissolvenza di qualche minuto tra due ore; la notte è il tema scuro. Si può fissare una luce |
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
| Notte 19-6 | `#0B1426` → `#1B2A4A` | `#1A2D4F` | `#F7EFE7` | `#E88A6F` |

## 3. Personalizzazione

- **Libero:** luce automatica o fissa, accento (6-8 colori provati per contrasto, o preso dallo sfondo), sfondo, testo 100-200%, densità, carattere dei documenti, movimento e suoni, accessibilità, **Atmosfere** (pacchetti di sfondo, accento, titoli e suoni, scambiabili come file).
- **Fisso:** forma di finestre e pulsanti, posizione dei comandi, logo, sigillo, nomi, griglia, contrasto minimo del testo (il sistema rifiuta combinazioni illeggibili).
- Il configuratore passa da 104 voci a circa 10 scelte più «Avanzate». Tolte le varianti «come macOS, GNOME, KDE».

## 4. Concetti

**Cardine: un solo elenco di verbi.** Ogni app dichiara una volta cosa sa fare (estende `Menu`/`MenuItem` di `desk/src/app.rs` con una riga di spiegazione e il permesso). Da lì nascono menu dell'app, ventaglio, ricerca dei comandi, scorciatoie, aiuto «Che cos'è?», script e assistenti (solo con permesso), lettore di schermo, voce.

![Intestazione e ventaglio](../design/screens/identity/intestazione-ventaglio.png)

| Gesto classico | Cosa succede |
|---|---|
| Tasto destro | Ventaglio: su Apri, destra Invia, giù Togli, sinistra Info; diagonali dell'app; «Altro…» a elenco |
| Ctrl+S | Il lavoro è già salvato da solo; Ctrl+S **sigilla** una versione (istantanea Kintsugi) |
| Ctrl+Z | Nell'app come sempre; sulla scrivania annulla dal **diario** anche file, installazioni, impostazioni, permessi |
| × in alto a destra | È il sigillo: × al passaggio; tenuto premuto offre riduci, affianca, schermo intero. L'angolo piegato riduce |
| Doppio clic sul titolo | Ingrandisce |
| Tasto Super | **Indice**: app, fogli recenti, comandi, impostazioni, con ricerca. «Nuovo foglio» parte dal documento |
| Barra delle app | **Orizzonte**: le app aperte come sigilli in basso |
| Finestra trascinata | Al bordo affianca; su un'altra finestra crea un fascicolo a schede |
| Copia e incolla | Il **vassoio** mostra le ultime cose copiate; un'app lo legge solo con permesso |
| Scrivanie virtuali | **Tavoli** con nome, ritrovati dopo lo spegnimento |
| File sulla scrivania | Ammessi; la scrivania è il tavolo dei lavori in corso e archivia dopo 7 giorni |
| Notifiche | Persone e sveglie subito; il resto agli orari scelti |

Inoltre:
- **Intestazione del foglio:** titolo e sigillo; i segni di microfono, fotocamera, rete o cuscinetto (Linux, Windows) compaiono solo quando c'è qualcosa di insolito.
- **Barra in alto del sistema:** le app non ci disegnano; password e permessi si chiedono solo lì.
- **Frecce e due tasti:** ogni schermata si usa con frecce, conferma e indietro (GBA, PSP, telefono, telecomando).
- **Accessibilità:** ogni elemento disegnato ha nome e verbo dall'elenco.
- **Nomi:** Spotlight → Cerca, Launchpad → Indice, dock → Orizzonte, Mission Control → Tavoli, Centro di controllo → Pannello rapido, Cmd → tasto Super.

## 5. Piano

Una PR per fase, con schermate a 480×272 e 1920×1080 e tempi a freddo e a caldo sul profilo PSP.

1. Colori e caratteri: `theme.rs` con le 4 luci e il sigillo; via i colori Apple da `config.rs`. **Fatta:** luce `Luce` (alba 6-9, giorno 9-16, tramonto 16-19, notte 19-6), alone al posto dell'ombra nera, niente vetro, cielo nuovo, cartelle color sabbia, Atkinson come font di sistema (anche in `haiku-gui`, via Inter: kernel 552 KB più leggero), Source Serif 4 per i titoli (`Face::Title`). PR #654.
2. Finestra: intestazione, sigillo, angolo piegato, angoli 6 px, alone.
3. Indice, Orizzonte, Tavoli, Cerca al posto di Launchpad, dock, Mission Control, Spotlight.
4. Elenco dei verbi, ventaglio, ricerca dei comandi, «Che cos'è?».
5. Salvataggio continuo, sigilli, «Nuovo foglio».
6. Diario annullabile, vassoio, notifiche a orari, scrivania come tavolo.
7. Barra di sistema protetta, frecce ovunque, lettore di schermo.
8. Impostazioni: circa 10 scelte, Avanzate, Atmosfere.
