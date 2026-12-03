# Server MCP della suite

`suite-mcp` parla MCP (JSON-RPC 2.0, un messaggio per riga) su stdin/stdout. I percorsi
sono file veri dell'host.

```sh
cd suite && cargo build --release --features host
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' | target/release/suite-mcp
```

Metodi: `initialize` (protocolli 2025-06-18, 2025-03-26, 2024-11-05), `ping`,
`tools/list`, `tools/call`. 19 strumenti: 5 di Kairos, 5 di Diapason, 5 di Moviola, 4 di
Biblioteca (vedi i manuali). Un documento aperto per app, in memoria per la durata del processo.
Gli errori degli strumenti tornano come `isError: true` con il messaggio in italiano e inglese.
