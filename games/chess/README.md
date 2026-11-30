# Scacchi

App di scacchi di HaikuOS: regole complete, motore a livelli, SAN/PGN/FEN, orologio,
interfaccia e pezzi vettoriali. Libreria `no_std` senza allocazione.

Documentazione: [docs/chess.md](../../docs/chess.md). Screenshot: `screens/`.

```sh
cargo test --release
cargo run --release                 # partita da terminale
cargo run --release -- shot out.ppm 1280 800 start
```
