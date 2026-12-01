# Carte napoletane (`games/napoletane`)

> Stato: logica, IA, gioco a turni, rete e interfaccia vettoriale fatti e testati sull'host (`cargo test`: 42 test).
> **Provato in QEMU** nel kernel x86 (F5 apre il gioco a schermo intero, §7). Non provato su hardware reale.
> Nasce da "Asso piglia tutto" (PR #345, `games/asso-piglia-tutto`), che qui diventa una variante della Scopa.

## 1. Giochi e regole

Mazzo napoletano da 40 carte: denari, coppe, spade, bastoni; asso, 2..7, fante (8), cavallo (9), re (10).
Le regole sono quelle più diffuse; dove esistono varianti locali la scelta è scritta qui e nei test.

| Gioco | Giocatori | Distribuzione | Obiettivo |
|---|---|---|---|
| Scopa | 2, 3, 4 (in 4: coppie 1-3 contro 2-4) | 3 a testa, 4 in tavola, poi 3 a testa finché c'è mazzo | 11 punti |
| Scopone scientifico | 4, coppie | 10 a testa, tavola vuota | 21 punti |
| Asso piglia tutto | 2, 3, 4 | come la Scopa | 11 punti |
| Briscola | 2, 4 (coppie) | 3 a testa, briscola scoperta in fondo al mazzo | 2 mani vinte |

**Prese (Scopa, Scopone, Asso piglia tutto)** — `src/presa.rs`
- Si cala una carta. Se in tavola c'è una carta dello stesso valore si deve prendere quella (una sola, a scelta).
  Solo se non c'è, si prende una combinazione di due o più carte che somma al valore (a scelta fra quelle possibili).
  Prendere è obbligatorio; senza prese la carta resta in tavola.
- Svuotare il tavolo è una **scopa** (un punto), tranne con l'ultima carta dell'ultima mano.
- A fine smazzata le carte rimaste vanno a chi ha preso per ultimo.
- Punti: carte (maggioranza), denari (maggioranza), settebello, primiera, scope. Pari = nessun punto.
  Con 3 giocatori il punto va solo a chi è primo da solo.
- **Primiera**: miglior carta per seme, 7=21, 6=18, A=16, 5=15, 4=14, 3=13, 2=12, figure=10. Chi non ha tutti e quattro i semi non la può vincere.
- Scopa: con tre o quattro re nella tavola iniziale si rimescola.
- Scopone: **napola** (asso, 2 e 3 di denari = 3 punti, più uno per ogni denaro consecutivo).
- **Asso piglia tutto**: l'asso calato prende tutto il tavolo e non vale scopa; su tavolo vuoto resta giù.
  Gli assi in tavola non entrano nelle somme: si prendono solo con un asso. Un asso nella tavola iniziale fa rimescolare.
  Correzione rispetto a #345: lì ogni carta restava in tavola e solo l'asso prendeva; vinceva chi aveva più carte.

**Briscola** — `src/briscola.rs`
- Dopo la distribuzione si scopre una carta: il suo seme è la briscola; la carta va in fondo al mazzo e si pesca per ultima.
- Nessun obbligo di rispondere al seme. Vince la briscola più alta, altrimenti la più alta del seme di uscita.
  Ordine: A, 3, R, C, F, 7, 6, 5, 4, 2. Punti: A 11, 3 10, R 4, C 3, F 2 (120 in tutto).
- Chi prende pesca per primo ed esce. La mano la vince chi supera 60; 60 pari non dà punti.

## 2. Motore regole comune

Ogni gioco è "cala una carta e, se previsto, scegli la presa": una sola `Move { card, take }` (`src/rules.rs`)
serve a tutti; in Briscola `take` è vuoto. Il trait `Rules` (mosse legali, `play`, turno, mani, tavolo,
carte pubbliche, contatore delle distribuzioni) è implementato da `Presa`, `Briscola` e dall'enum `Game`.
`Match` (`src/game.rs`) somma le mani fino all'obiettivo, ruota il mazziere e calcola un'impronta FNV dello stato.

Tutto `no_std`, senza allocazione: un insieme di carte è una maschera a 40 bit (`CardSet`), le mosse stanno in
una `MoveList` a capacità fissa. Verificato compilando per `thumbv7em-none-eabihf` (logica e vista).

## 3. IA (`src/ai.rs`)

Vede solo la propria mano, il tavolo, le carte uscite (`Rules::public`) e quante carte hanno gli altri.

| Livello | Prese | Briscola |
|---|---|---|
| Facile | mossa legale a caso | a caso |
| Medio | presa più ricca subito; senza prese scarta la carta meno preziosa | prende se conviene con la carta che costa meno, altrimenti liscio |
| Difficile | valore della presa (settebello, sette e sei per la primiera, denari, scopa) meno il rischio: con le carte non ancora viste calcola la probabilità che l'avversario successivo faccia scopa o prenda carte di valore; nel finale a 2, a mazzo finito, ricerca esatta | valore atteso della presa con le carte non viste (probabilità che chi segue la superi), costo di spendere briscole e carichi; nel finale a 2 ricerca esatta |

Torneo con seme fisso (`cargo run --release --example torneo 300`: 300 mani ×2 scambiando i posti, mani vinte):

| Gioco | Difficile–Facile | Medio–Facile | Difficile–Medio |
|---|---|---|---|
| Scopa a 2 | 457–100 | 420–128 | 317–208 |
| Scopa a 3 | 397–139 | 394–142 | 274–245 |
| Scopa a 4 | 438–96 | 447–101 | 283–259 |
| Scopone | 586–2 | 584–9 | 440–118 |
| Asso piglia tutto a 2 | 437–112 | 417–137 | 293–233 |
| Briscola a 2 | 534–60 | 524–65 | 316–271 |
| Briscola a 4 | 467–128 | 438–151 | 422–173 |

I test `ai::tests::higher_level_wins_more` e `hard_beats_medium` fissano questi rapporti (con margine).
In Scopa a 3 e a 4 il Difficile batte il Medio di poco: il rischio considera solo l'avversario successivo.

## 4. Gioco locale a turni (`src/session.rs`)

`Session` assegna i posti (`Human`, `Ai(livello)`, `Remote`) e dice cosa serve (`Need`). Con due o più umani
sullo stesso dispositivo, prima di ogni turno umano le carte sono **coperte** (`Need::Cover`) finché il nuovo
giocatore non conferma; `visible_hand(p)` restituisce solo la mano di chi ha il dispositivo. Il tavolo ruota:
in basso c'è sempre chi gioca. A 4 giocatori il secondo umano siede di fronte (compagno).

## 5. Rete (`src/net.rs`)

Nessun server esterno: un dispositivo fa da **host**, gli altri sono **client**.

- **Stato condiviso**: tutti tengono una copia completa della `Match`, creata dallo stesso `Config` (seme incluso)
  ricevuto nel `Welcome`. L'host decide l'ordine delle mosse, le valida e le rimanda a tutti numerate (`ply`)
  con l'impronta dello stato dopo la mossa: ogni client verifica di essere allineato (`Got::Desync` altrimenti).
- **Messaggi a dimensione fissa**: 20 byte, `[0xC4, tipo, 16 byte di carico, CRC-16]`.

| Tipo | Verso | Carico |
|---|---|---|
| `Hello` | client → host | versione |
| `Welcome` | host → client | posto, gioco, giocatori, obiettivo, seme, tipo di ogni posto |
| `Propose` | client → host | ply atteso, carta, presa (maschera 40 bit) |
| `Applied` | host → tutti | ply, carta, presa, giocatore, impronta |
| `Reject` | host → client | ply, motivo (turno, mossa illegale, ply vecchio) |
| `Resend` | client → host | primo ply mancante |
| `NextHand` | host → tutti | ply, numero della mano |
| `Full` | host → client | partita piena o versione diversa |

- Duplicati scartati, buchi colmati con `Resend` (l'host tiene le ultime 64 voci). Le IA girano sull'host.
- Test sull'host (`net::tests`): host più due client simulati con code in memoria, partite intere di Scopa a 3,
  Briscola a 4 e Scopone, anche con messaggi duplicati o persi; rifiuto di mosse fuori turno, illegali o vecchie;
  ogni byte alterato fa scartare il messaggio.
- **Limite**: le copie contengono tutte le mani, quindi un client modificato potrebbe barare. Va bene fra amici;
  per avversari non fidati servirebbe uno stato nascosto per client. Manca ancora il trasporto reale (UDP/TCP
  sopra lo stack di rete di HaikuOS): il protocollo è pronto per essere messo su qualunque canale a datagrammi.

## 6. Interfaccia (`src/app.rs`, `src/layout.rs`, `src/art.rs`, `src/view.rs`)

- `App`: menu principale (riprendi, nuova partita, gioco, giocatori, umani a turni, livello IA, regole, punteggi),
  partita, riepilogo di fine mano, fine partita. Input a tasti logici (`Key`) e a tocco/clic (`App::click`).
  Il tempo arriva da fuori (`tick(now_ms)`): l'IA gioca solo a animazioni finite, dopo 420 ms.
- `layout`: geometria in pixel dalla dimensione dello schermo, usata sia per disegnare sia per il tocco.
- `art`: carte disegnate a vettori sul `Canvas` di `haiku-gui` (poligoni, dischi, rettangoli arrotondati, `vtext`):
  denari (moneta con rosetta), coppe (calice), spade (lama con elsa), bastoni (bastone nodoso con foglie),
  figure (fante con berretto, cavallo con cavaliere, re con corona), dorso. Colori solo da token.
- Animazioni: distribuzione (le carte volano dal mazzo una alla volta, 70 ms di sfasamento), carta calata,
  presa (la carta va sopra la presa, poi tutto vola al mucchio di chi prende), presa di Briscola, messaggi
  ("Scopa!", "Asso piglia tutto"). Easing da `haiku_gui::anim`.
- Palette: due accenti nuovi in `gui/src/palette.rs`, A(12) panno e A(13) legno (bibbia grafica §3.1).

Risoluzione di riferimento: **minimo 480×272** (prima PSP), poi scala verso l'alto (1280×800, 1920×1080).
Sotto 800 px di larghezza i pannelli si allargano e il testo minore non scende sotto 9 px; le regole vanno a capo.
Il layout è testato a 480×272, 800×480, 1280×800 e 1920×1080 (`layout::tests`).

Anteprime in `games/napoletane/screens/480x272/` e `screens/1920x1080/` (generate con
`cargo run --release --example schermate -- <cartella> W H`): menu, regole, punteggi, distribuzione,
scelta della presa, presa in volo, riepilogo, Briscola a 4, Scopone coperto (gioco a turni) e scoperto.
`screens/mazzo.png`: le 40 carte e il dorso (`examples/mazzo.rs`).

## 7. Comandi

```sh
cd games/napoletane
cargo test                                   # 42 test: regole, IA, sessione, rete, app, vista
cargo run --release -- scopa 2 difficile     # partita da terminale contro l'IA
cargo run --release -- sim briscola 4        # sole IA
cargo run --release --example torneo 300     # livelli di IA a confronto
cargo run --release --example schermate -- <cartella> 1920 1080
```

### Nel desktop x86

Il kernel (`x86/kernel`) include il crate. **F5** apre e chiude le carte a schermo intero, come F3 per Wilkanoid;
la partita resta in memoria fra un'apertura e l'altra. Tasti: frecce, Invio/Spazio = OK, Backspace = indietro,
Esc = menu del gioco; il clic del mouse sceglie carte e voci. Il disegno usa `Fb::canvas_px` (canvas a pixel
fisici, scala 1) e ridisegna solo quando cambia qualcosa (input, animazione, mossa, messaggio).

```sh
cd x86 && sh scripts/build.sh && bash scripts/test-qemu.sh   # avvio: tutte le righe attese OK
python3 scripts/shots-carte.py <cartella>                    # F5, nuova partita, tre giocate, Esc, F5
```

`shots-carte.py` controlla che lo schermo cambi aprendo il gioco e iniziando la partita e che la seriale non
segnali eccezioni (esito: OK). Schermate QEMU in `games/napoletane/screens/qemu/`. In QEMU i colori T0..T3
seguono il tema del desktop (tema 0 del kernel), quindi differiscono dalle anteprime dell'host.
Il ridisegno completo in QEMU senza accelerazione è lento (il desktop stesso misura circa 200 ms a frame):
le animazioni scattano, **da verificare** su hardware.

## 8. Da fare

- Icona nel desktop e voce nel menu applicazioni (oggi solo F5).
- Trasporto di rete reale per `net` e scoperta dell'host sulla rete locale.
- Salvataggio dei punteggi (`Records`) su disco, quando ci sarà il file system.
- IA: rischio sui due avversari in Scopa a 4; ricerca a campionamento (determinizzazione) a metà mano.
- GBA: la vista usa `vtext` e i poligoni; sul GBA andrebbe una versione a carte piccole col font 3×5. **Da verificare**.
