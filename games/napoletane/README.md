# Asso piglia tutto (v0)

Gioco di carte napoletane, 2-4 giocatori (1 umano + IA, o sole IA per la simulazione).

- Mazzo da 40 carte. Con 3 giocatori una carta resta fuori.
- A ogni giro ogni giocatore cala una carta. Un asso prende tutte le carte sul tavolo.
- Alla fine le carte rimaste sul tavolo vanno all'ultimo che ha giocato.
- Vince chi ha più carte prese.
- IA: asso se il tavolo non è vuoto, altrimenti la carta di grado più basso.

Codice: `src/lib.rs` (logica, `no_std`, senza allocazione). `src/main.rs` (host): `cargo run -- <n> <seme>` simula una partita.
Test: `cargo test`.

Non ancora fatto: vista grafica con le carte di `cards-screens/` e integrazione nel framebuffer HaikuOS, input umano.
