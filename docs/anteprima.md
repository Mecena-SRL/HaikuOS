# Anteprima

Visualizza immagini, PDF e documenti. Riferimenti: Okular (KDE) e Anteprima del Mac.

## Motore PDF (`apps/pdfcore`)

Nostro, `no_std`, pensato per girare nell'app isolata: il PDF è un dato non fidato.

- **Legge**: tabella rotta o assente (scorre il file), flussi di oggetti, aggiornamenti in coda; password RC4, AES-128, AES-256.
- **Filtri**: Flate, LZW, ASCII85, ASCIIHex, RunLength, CCITT (scansioni), JPEG.
- **Caratteri**: TrueType, CFF, Type1, Type3, CID; quelli non inclusi con Liberation.
- **Disegno**: tracciati, tratteggi, ritagli, trasparenze e fusioni, maschere morbide, gruppi, motivi, sfumature, immagini.
- **Sopra la pagina**: moduli e note (il loro aspetto), evidenziature; sommario, collegamenti, lettere con la posizione.

Non legge: immagini JBIG2 e JPEG 2000 (riquadro grigio), sfumature a maglie (tinta piatta), caratteri cinesi e giapponesi non inclusi nel file.

Confronto: `cargo run --release --example render -- file.pdf cartella 72` contro `pdftoppm -r 72`.
Il 28/12/2026 pagine di reportlab, Chromium, LibreOffice, pdfLaTeX, Ghostscript e scansioni a 1 bit sono risultate praticamente identiche.

Robustezza: `PDF_DIR=cartella GIRI=60000 cargo test --release --test robusto`.
