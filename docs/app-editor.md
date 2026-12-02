# Editor di app semplificate (v0)

> Stato: primo nucleo giocabile. Ricerca fatta dalla conoscenza generale dei prodotti, non da fonti aggiornate: i dettagli sono **da verificare**.

## 1. Ricerca rapida

| Prodotto | Idea da prendere | Cosa non prendere |
|---|---|---|
| Airtable | Base → tabelle con campi tipizzati → viste (griglia, scheda) | Dipendenza dal cloud |
| Notion | Database con proprietà; una pagina è un dato | Testo libero come modello principale |
| Retool | Interfaccia a componenti trascinabili collegata ai dati | Complessità di query e connettori |
| Glide | Dai dati nasce la schermata da sola | Modello troppo legato al foglio di calcolo |
| App Maker | Modello dati + form generati, regole semplici | Ambiente chiuso |

Sintesi: **Airtable per i dati, Glide per le schermate automatiche, Retool per il trascinamento.**

## 2. Architettura

Crate `appeditor/` (`haiku-appeditor`), `no_std` + `alloc` come il resto del progetto.

- `model`: App → tabelle (campi `text|number|bool|date`, righe) → viste (`grid|form`). Operazioni di drag and drop: `move_field` (colonne), `move_view` (barra laterale).
- `fmt`: formato testo `.happ`, una voce per riga, modificabile a mano. Le righe passano sempre da `add_row`, quindi i tipi sono controllati anche in lettura.
- `nl`: da testo a app con regole fisse (`tabella: campi; ...` o `tabella con campi`). Parole chiave `crm`, `magazzino`, `rubrica` creano un modello con dati d'esempio.
- `main.rs`: CLI host per provare tutto da terminale.

Riusi previsti (non ancora fatti):
- **Grafica:** `haiku-gui` (disegno e layout) e il design system, per la vista trascinabile.
- **MCP:** il server di `studio/src/mcp.rs`, per far usare l'app editor agli agenti Haiku.
- **Linguaggio naturale avanzato:** un agente Haiku che traduce la frase in operazioni sul modello. Il parser a regole resta come fallback, veloce e prevedibile.

## 3. Uso

```
cargo run -p haiku-appeditor -- new crm "crea un CRM"
cargo run -p haiku-appeditor -- show crm.happ
cargo run -p haiku-appeditor -- add crm.happ clienti "Anna|anna@x.it|333|Gamma"
cargo run -p haiku-appeditor -- move-field crm.happ clienti 1 3
cargo run -p haiku-appeditor -- move-view crm.happ 2 1
```

Test: `cargo test -p haiku-appeditor`.

## 4. Prossimi passi

1. Vista grafica con `haiku-gui`: griglia, scheda, trascinamento delle colonne e delle viste.
2. Agente Haiku come parser del linguaggio naturale, con output validato dal modello.
3. Server MCP per l'app editor.
4. Relazioni tra tabelle (campo tipo `link`).
