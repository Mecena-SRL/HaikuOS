# Utsushi (映) — montaggio video

## Nella scrivania
Si apre con un file `.utsushi` (esempio: `Filmati/Vacanze.utsushi`).
- Anteprima 16:9 del fotogramma sotto la testina; tempo corrente e durata totale.
- Linea temporale: una clip per blocco, larga quanto la sua durata.
- **Clic** sulla linea: sposta la testina e seleziona la clip.
- **Cmd+← / Cmd+→**: sposta la clip selezionata. **Canc**: la toglie.
- Ogni modifica riscrive il file `.utsushi`.

## Per gli agenti (MCP)
| Strumento | Cosa fa |
|---|---|
| `utsushi_add {path, from?, to?}` | clip in fondo; senza `to` usa la durata letta da nagare |
| `utsushi_trim {index, from?, to?}` | cambia inizio e fine (ms) |
| `utsushi_move {index, to}` | cambia posizione |
| `utsushi_remove {index}` | toglie la clip |
| `utsushi_show` | sequenza e durata totale |

Formato `.utsushi`: una riga per clip, `file⇥inizio_ms⇥fine_ms`.

## Cosa manca
Niente esportazione del filmato, transizioni, titoli, audio, ritaglio con il mouse.
Le clip trovano il file per nome nella cartella Inizio; l'anteprima mostra solo i filmati
di esempio (nagare riconosce i filmati e ne legge la durata, ma contenitori e codec video
non ci sono ancora).
