# Hikari (光) — foto

## Nella scrivania
Hikari è l'app Foto (`apps/photos.rs`, nome nel dock «Hikari»).
- Libreria per mese, album dalle cartelle, preferiti, video, recenti.
- Griglia con zoom; visore con frecce, cuore, pannello informazioni.
- Rotazione e regolazioni (esposizione, saturazione, calore), presentazione con dissolvenza.
- Le immagini vere (`Kind::Blob`, es. `Immagini/Sfumatura.png`) le decodifica nagare:
  miniature e proporzioni sono quelle reali.

## Per gli agenti (MCP)
Documento: la raccolta (`suite::hikari::Library`), modifiche non distruttive salvate a parte.

| Strumento | Cosa fa |
|---|---|
| `hikari_add {path}` | aggiunge un file alla raccolta (ne legge le dimensioni) |
| `hikari_list {stars?, tag?}` | elenca, filtrando per stelle minime o etichetta |
| `hikari_edit {path, stars?, exposure?, rotate?, tag?}` | stelle 0–5, esposizione in centesimi di stop (±300), rotazione a multipli di 90°, etichetta |
| `hikari_export {path, out}` | applica le modifiche e scrive PNG (o JPEG se `out` finisce in `.jpg`) |
| `hikari_remove {path}` | toglie dalla raccolta (il file resta) |

Formato del documento: una riga per foto, `percorso⇥stelle⇥esposizione⇥giri⇥etichette`.

## Cosa manca
- La raccolta MCP e la libreria della finestra sono ancora separate (la finestra non
  legge stelle ed etichette di `Library`).
- Le regolazioni della finestra non si salvano nel file; mancano ritaglio, curve e filtri
  nella finestra (nagare li ha: `image::ops`).
