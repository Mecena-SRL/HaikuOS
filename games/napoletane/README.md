# Carte napoletane

Scopa (2-4), Scopone scientifico, Briscola (2 e 4) e Asso piglia tutto col mazzo napoletano da 40 carte.
Motore regole comune, IA a tre livelli, gioco locale a turni, rete host/client a messaggi fissi,
interfaccia vettoriale con animazioni. Logica `no_std`, senza allocazione.

Documentazione completa: [docs/napoletane.md](../../docs/napoletane.md).

| File | Contenuto |
|---|---|
| `src/card.rs` | carta, insieme a 40 bit, mazzo, generatore |
| `src/rules.rs` | `Move`, `Rules`, eventi: interfaccia comune |
| `src/presa.rs` | Scopa, Scopone, Asso piglia tutto, punteggio |
| `src/briscola.rs` | Briscola a 2 e 4 |
| `src/game.rs` | gioco scelto, partita a più mani |
| `src/ai.rs` | IA Facile, Medio, Difficile; torneo |
| `src/session.rs` | posti, turni, carte coperte (passa il dispositivo) |
| `src/net.rs` | host e client, messaggi da 20 byte |
| `src/app.rs`, `src/layout.rs` | menu, schermate, input, geometria |
| `src/art.rs`, `src/view.rs` | disegno su `haiku-gui::Canvas` (feature `view`) |

```sh
cargo test
cargo run --release -- scopa 2 difficile
```

Non provato in QEMU: il gioco non è ancora nel lanciatore del desktop.
