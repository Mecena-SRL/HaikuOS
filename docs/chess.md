# Scacchi (`games/chess`)

> Stato: regole, motore, notazioni, interfaccia e disegno completi e testati sull'host.
> Collegato alla scrivania x86 e provato in QEMU (`x86/scripts/shots-chess.py`, vedi §8).
> Screenshot: `games/chess/screens/`.

## 1. Obiettivo

Un'app di scacchi nativa, all'altezza dell'app Scacchi del Mac: regole complete, motore a livelli,
grafica vettoriale coerente con la bibbia grafica, cronologia in SAN, PGN e FEN, orologio,
suggerimento, due giocatori o contro il computer.

## 2. Struttura

Un solo crate, `games/chess`, con workspace proprio come gli altri giochi. La libreria è `no_std` e
**senza allocazione**; l'unica dipendenza è `haiku-gui` (per il font vettoriale di sistema).

| Modulo | Fa |
|---|---|
| `bitboard` | tabelle d'attacco calcolate a tempo di compilazione (`const fn`), raggi per i pezzi lunghi |
| `position` | posizione a bitboard + caselle, FEN, `make`/`unmake` incrementali, mosse legali, perft |
| `zobrist` | chiavi a 64 bit generate a tempo di compilazione (splitmix64, seme fisso) |
| `san` | SAN in scrittura (disambiguazione, `+`/`#`) e lettura tollerante (`0-0`, `e8Q`, `exd6e.p.`) |
| `game` | partita: storia, annulla/ripeti, fine partita (matto, stallo, ripetizione, 50 mosse, materiale, abbandono, tempo) |
| `pgn` | esportazione (righe ≤ 80, tag `FEN`/`SetUp`) e lettura (commenti, varianti, NAG, numeri) |
| `eval` | valutazione a tabelle pezzo-casa a due fasi, coppia d'alfieri, torri su colonne aperte, pedoni passati e doppiati, "mop-up" nei finali |
| `search` | motore: PVS con approfondimento iterativo, finestre di aspirazione, quiescenza, TT, mossa nulla, LMR, killer, storia |
| `clock` | orologio con incremento (Fischer) |
| `app` | stato dell'interfaccia, layout, input (clic e tastiera), comandi |
| `raster` | rasterizzatore vettoriale con antialiasing (area esatta per riga), contorni |
| `pieces` | pezzi disegnati a tracciati (forme originali) |
| `theme` | colori, tutti miscele dei quattro token T0..T3 |
| `draw` | disegno di schermo, scacchiera, pannello, finestre di scelta |

Binario host (`src/main.rs`, feature `host`): partita da terminale, `perft`, `search`, `bench`,
`selfplay`, `shot` (screenshot PPM).

## 3. Regole

Tutte: arrocco (con case attraversate non attaccate), en passant (anche il caso del pedone
inchiodato sulla traversa), promozione **a scelta** (donna, torre, alfiere, cavallo), scacco matto,
stallo, **triplice ripetizione** (stessa posizione, tratto, arrocchi e presa en passant possibile),
**regola delle 50 mosse**, **materiale insufficiente** (K-K, K+minore-K, alfieri tutti dello stesso
colore), abbandono, tempo scaduto (patta se l'avversario non ha materiale per vincere).

Scelte: ripetizione e 50 mosse chiudono la partita da sole (come nelle app, senza richiesta). La
casa en passant compare in FEN e nella chiave solo se un pedone può davvero prendere.

### Verifica perft (`tests/perft.rs`)

| Posizione | Profondità | Nodi |
|---|---|---|
| Iniziale | 1–5 | 20 … 4 865 609 |
| Kiwipete | 1–4 | 48 … 4 085 603 |
| Posizione 3 (finale) | 1–5 | 14 … 674 624 |
| Posizione 4 e speculare | 1–4 | 6 … 422 333 |
| Posizione 5 | 1–4 | 44 … 2 103 487 |
| Posizione 6 | 1–4 | 46 … 3 894 594 |
| 14 casi limite (suite di M. Sedlak) | 4–7 | en passant illegali, arrocchi che danno scacco, promozioni, scacchi doppi, stallo |

Inoltre: chiave Zobrist incrementale = ricalcolata su tutto l'albero di Kiwipete a profondità 3,
`make`/`unmake` simmetrici, FEN andata e ritorno. Velocità (host, release): perft 5 della posizione
iniziale in 0,14 s.

## 4. Motore

- Ricerca negamax con finestra principale (PVS), approfondimento iterativo, finestre di
  aspirazione da ±40 cp, estensione di scacco, distanza dal matto.
- Quiescenza su prese e promozioni (con potatura delta); sotto scacco tutte le risposte.
- Tabella di trasposizione con chiave Zobrist, fornita dal chiamante (`&mut [TtEntry]`, 16 byte
  per voce): nessuna allocazione nel motore.
- Ordinamento: mossa della TT, MVV-LVA, due killer per livello, storia.
- Potature: mossa nulla (R = 2 + prof/4), futility inversa, riduzione delle mosse tardive.
- Pareggi nella ricerca: ripetizione (anche con la storia della partita), 50 mosse, materiale.
- Uso a passi: `Search::step` esegue una profondità; l'interfaccia può ridisegnare fra un passo e
  l'altro. Il tempo arriva da un `TimeSource` (sull'host `Instant`, nel kernel il timer).

Livelli (`search::level_limits`):

| Livello | Nome | Profondità max | Tempo max | Rumore |
|---|---|---|---|---|
| 1 | Principiante | 1 | 0,1 s | ±200 cp |
| 2 | Facile | 2 | 0,2 s | ±125 cp |
| 3 | Dilettante | 3 | 0,3 s | ±75 cp |
| 4 | Medio | 4 | 0,5 s | ±40 cp |
| 5 | Circolo | 6 | 0,8 s | ±15 cp |
| 6 | Esperto | 8 | 1,5 s | 0 |
| 7 | Maestro | 12 | 3 s | 0 |
| 8 | Massimo | 64 | 6 s | 0 |

Il rumore è deterministico per posizione (seme diverso a ogni partita): i livelli bassi sbagliano
in modo coerente, non a caso a ogni nodo. Con l'orologio il motore usa al più 1/30 del tempo rimasto
più metà incremento.

Misure (host x86-64, release): circa 3 milioni di nodi/s (`chess bench`); WAC 001 (`Qg6`) risolto
in 20 ms; in `selfplay` il livello 6 batte il 2 per 4-0 e il 3 batte l'1 per 4-0. La forza in Elo
**non è misurata**.

## 5. Interfaccia

- **Scacchiera** con cornice, coordinate dentro le case, **girabile** (pulsante "Gira", tasto F;
  giocando col nero si gira da sola).
- **Evidenze**: ultima mossa, pezzo selezionato, mosse legali (punto per le case vuote, anello per
  le prese), **alone sul re sotto scacco**, cursore da tastiera.
- **Animazione** delle mosse (260 ms, uscita cubica), anche della torre nell'arrocco; il pezzo preso
  svanisce. Il motore aspetta la fine dell'animazione prima di rispondere.
- **Promozione a scelta**: quattro pezzi sulla colonna della promozione, la scacchiera si scurisce.
- **Pannello**: titolo e modo, schede dei due giocatori (re come avatar, pezzi presi, vantaggio di
  materiale, orologio; il bordo d'accento indica chi muove), **mosse in SAN** su due colonne con
  l'ultima evidenziata, riga di stato, pulsanti.
- **Fine partita**: riquadro al centro della scacchiera con motivo e risultato.
- **Pulsanti**: Nuova, Annulla, Ripeti, Gira, Consiglio, Abbandona, Modo, Livello −/+, Orologio,
  Salva, Carica. Contro il motore "Annulla" torna all'ultima mossa del giocatore.
- **Modi**: tu col bianco o col nero contro HaikuOS, due giocatori locali, HaikuOS contro sé stesso.
- **Orologio**: senza, 1+1, 3+2, 5+3, 10+5, 30+0; parte alla prima mossa del bianco; sotto i 10 s
  mostra i decimi e diventa d'accento.
- **Suggerimento**: freccia sulla scacchiera e testo con SAN e valutazione (o "matto in N").
- **Tastiera**: frecce + Invio per muovere, Esc annulla la selezione; N, U/Z, R/Y, F, H, M, −, +, C,
  S, L/O per i comandi.
- **Layout** orizzontale e verticale, progettato dalla risoluzione minima 480×272 (prima PSP, modo compatto: titolo su una riga, schede e pulsanti più bassi) fino a 3840×2160. Anteprime: `screens/*-480x272.png` e alta risoluzione.

Salvataggio e caricamento: il gioco non fa I/O. `App::press` restituisce `Action::Save`/`Load`;
la piattaforma scrive `App::write_pgn` su file o passa il testo letto ad `App::load`, che riconosce
da sé PGN o FEN. Il binario host lo fa con `salva FILE` / `carica FILE`.

## 6. Grafica

Coerente con la bibbia (§3, §13): solo miscele dei quattro token (`theme.rs`), angoli smussati,
niente gradienti né ombre; testo con il font vettoriale di sistema (`vfont`, Inter) e i token T0–T3.
Case chiare = T1+T3, case scure = T3+T2; pezzi bianchi T1 con contorno T0, pezzi neri T0 con
dettagli chiari. I pezzi sono forme originali "piene e grosse" come le icone del sistema.

Il rasterizzatore (`raster.rs`) calcola l'area esatta coperta in ogni pixel: sottotracciati con lo
stesso verso si uniscono, verso opposto fa un buco; i contorni sono lati spessi con giunzioni
smussate. Tempo di disegno dell'intero schermo (host, release, non ottimizzato): circa 4 ms a
480×272, 12–17 ms a 1280×800, 20 ms a 1920×1080: dentro i 60 Hz solo a 1280×800. Da ottimizzare ridisegnando solo le
case cambiate (oggi si ridisegna tutto).

Il backend deve fornire `Surface` (larghezza, altezza, `blend` di un colore con opacità): lo stesso
contratto del `Canvas::blend` a 32 bit di `haiku-gui`.

## 7. Comandi

```sh
cd games/chess
cargo test --release                       # 60 test: perft, regole, SAN, PGN, motore, interfaccia, disegno
cargo run --release                        # partita da terminale contro il livello 5
cargo run --release -- perft "FEN" 5       # perft con divide
cargo run --release -- search "FEN" 3000   # analisi per 3 s
cargo run --release -- selfplay 2 6 4      # 4 partite fra livello 2 e 6, in PGN
cargo run --release -- shot out.ppm 1280 800 start   # scene: start select check mate promo hint anim draw clock pieces
```

## 8. Limiti e prossimi passi

- **Scrivania x86**: l'icona SCACCHI apre il gioco a schermo intero (`x86/kernel/src/chessmode.rs`),
  F4 lo chiude. Mouse e tastiera, motore con il timer di sistema, tabella di trasposizione da 256 KB
  nell'heap. "Salva" scrive il PGN sulla seriale; "Carica" non è ancora possibile (manca il file
  system utente). Provato in QEMU: `x86/scripts/shots-chess.py` apre SCACCHI, gioca 1. e4 da
  tastiera, il motore risponde e il consiglio mostra la freccia (`screens/scacchi-qemu-1920x1080.png`).
- **Lento in QEMU**: a 3840×2160 un fotogramma costa circa 0,3 s (emulazione senza accelerazione e
  virgola mobile software del target `x86_64-unknown-none`). Su hardware reale **da verificare**.
- Il prototipo `gba/src/chess.rs` resta in `gui` (vecchia finestra SCACCHI e GBA); `sim/src/chess.rs`
  resta il prototipo del simulatore.
- Il motore pensa in modo sincrono (fino al limite del livello): l'interfaccia è ferma in quel
  tempo. `Search::step` permette di spezzare la ricerca per profondità.
- Nessuna libreria d'aperture né tablebase; forza in Elo non misurata.
- Disegno da ottimizzare per 4K a 60 Hz (§6).
- Risoluzione minima 480×272: il formato GBA (240×160) non è più un riferimento per le schermate.
