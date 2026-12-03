# Server MCP della suite

`suite-mcp` parla MCP (JSON-RPC 2.0, un messaggio per riga) su stdin/stdout. I percorsi
sono file veri dell'host.

```sh
cd suite && cargo build --release --features host
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' | target/release/suite-mcp
```

Metodi: `initialize` (protocolli 2025-06-18, 2025-03-26, 2024-11-05), `ping`,
`tools/list`, `tools/call`. 109 strumenti, con il prefisso dell'app; l'elenco completo è nel
manuale di ciascuna.

| App | Strumenti | Manuale |
|---|---|---|
| Kairos | 17 `kairos_*` | [kairos.md](kairos.md) |
| Lumen | 16 `lumen_*` | [lumen.md](lumen.md) |
| Diapason | 23 `diapason_*` | [diapason.md](diapason.md) |
| Moviola | 23 `moviola_*` | [moviola.md](moviola.md) |
| Biblioteca | 12 `biblioteca_*` | [biblioteca.md](biblioteca.md) |
| Musica | 18 `musica_*` | [musica.md](musica.md) |

Un documento aperto per app, in memoria per la durata del processo.
Gli errori degli strumenti tornano come `isError: true` con il messaggio in italiano e inglese.
