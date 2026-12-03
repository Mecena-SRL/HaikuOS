# Kairos — album fotografico

## Nella scrivania
Kairos è l'album fotografico di sistema (`apps/photos.rs`, `AppKind::Photos`, nome nel dock
«Kairos»): libreria, album, ricordi, visore e ritocchi veloci. Lo sviluppo completo è in
[Lumen](lumen.md).
- Libreria per mese, album dalle cartelle, preferiti, video, recenti.
- Griglia con zoom; visore con frecce, cuore, pannello informazioni.
- Rotazione e ritocchi veloci (esposizione, saturazione, calore), presentazione con dissolvenza.
- «Modifica» nella barra (o Cmd E, o Immagine › Modifica in Lumen) apre la foto in Lumen.
- Le immagini vere (`Kind::Blob`, es. `Immagini/Sfumatura.png`) le decodifica prisma:
  miniature e proporzioni sono quelle reali.

## Per gli agenti (MCP)
Documento: la raccolta (`suite::kairos::Library`), modifiche non distruttive salvate a parte.

| Strumento | Cosa fa |
|---|---|
| `kairos_add {path}` | aggiunge un file alla raccolta (ne legge le dimensioni) |
| `kairos_list {stars?, tag?}` | elenca, filtrando per stelle minime o etichetta |
| `kairos_edit {path, stars?, exposure?, rotate?, tag?}` | stelle 0–5, esposizione in centesimi di stop (±300), rotazione a multipli di 90°, etichetta |
| `kairos_export {path, out}` | applica le modifiche e scrive PNG (o JPEG se `out` finisce in `.jpg`) |
| `kairos_remove {path}` | toglie dalla raccolta (il file resta) |

Formato del documento: una riga per foto, `percorso⇥stelle⇥esposizione⇥giri⇥etichette`.

## Cosa manca
- La raccolta MCP e la libreria della finestra sono ancora separate (la finestra non
  legge stelle ed etichette di `Library`).
- I ritocchi veloci della finestra non si salvano nel file.
- Ricordi (selezioni automatiche per data e luogo): non ancora.
