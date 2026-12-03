# Lumen — sviluppo fotografico

## Nella scrivania
Lumen (`apps/lumen.rs`) è lo sviluppo fotografico professionale, alla Aperture/Lightroom.
Ci si arriva da Kairos con «Modifica» (Cmd E): la foto al centro, a destra il pannello
delle regolazioni (esposizione, contrasto, luci, ombre, saturazione, vividezza, temperatura,
tinta). Per ora è una bozza: il pannello mostra la ricetta ma non si muove.

## Documento
La ricetta (`suite::lumen::Recipe`): il file d'origine e le regolazioni in centesimi
(l'esposizione in centesimi di stop, -500..=500). L'originale non si tocca: `develop`
applica la ricetta a una copia (prisma, `image::ops::adjust`).

Formato: prima riga il percorso, poi `chiave valore` per ogni regolazione diversa da zero,
es. `esposizione 100`.

## Per gli agenti (MCP)
Nessuno strumento ancora (`suite::lumen::tools()` è vuoto).

## Cosa manca
- Cursori attivi, istogramma, prima/dopo, salvataggio della ricetta accanto alla foto.
- Ritaglio, curve, maschere, pennelli, preset, esportazione; strumenti MCP.
