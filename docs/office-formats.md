# Formati Office e OpenDocument

> Il codice sta in `office/` (vedi [office-suite.md](office-suite.md)). Questo file è l'indice dei formati.
> Ogni misura non provata è **da verificare**.

| Formato | Lettura | Scrittura | Dove |
|---|---|---|---|
| DOCX | testo | testo minimo | `office/src/formats.rs` |
| ODT | testo | testo minimo | `office/src/formats.rs` |
| ODS | sì | no | `office/src/ods.rs` |
| XLSX | primo foglio, testo | no | `office/src/sheet.rs` |
| PDF | testo di base | no | `office/src/pdf.rs` |
| DOCX / ODT con stili | titoli 1-3, allineamento, grassetto, corsivo (per riga) | sì, stessi stili | `office/src/rich.rs`. ODT: si leggono solo `text:h`, gli stili di Writer (`styles.xml`) sono da fare |
| Pages (`.pages`) | testo | no | `office/src/pages.rs`, `snappy.rs`. Tipo 2001, campo 3: **da verificare** su file Apple |

Verifica: il docx e l'odt scritti da `rich.rs` si aprono in LibreOffice con titoli, allineamento, grassetto e corsivo (controllato con conversione in HTML).

File di prova: `office/tests/fixtures/`. Nessun file creato con Word, LibreOffice o Pages: compatibilità reale **da verificare**.
