# Suite office di HaikuOS

> Stato: tappa 1 (formato e modulo testo). Ogni ipotesi non misurata è **da verificare**.
> Riferimenti letti: `docs/apps-system.md`, `docs/filesystem-roadmap.md`, `gba/src/fs.rs`, `gba/src/editor.rs`.
> La suite è riscritta da zero. Il repo `artcraft` è letto solo per capire formati e funzioni: nessun codice copiato.

## 1. Obiettivo

Una suite piccola ed efficiente: testo, fogli, presentazioni, PDF in sola lettura.
Prima macchina: GBA (288 KB RAM, file system da 8 KB). Poi ARM64/AMD64 senza cambiare i formati.

## 2. Tappe

1. **Testo** (questa PR): formato, lettura e scrittura di un file di testo, modulo `office/src/text.rs`.
2. Fogli: celle fisse, formule semplici. Formato da decidere dopo la tappa 1.
3. Presentazioni: una diapositiva = una schermata del GBA (240×160).
4. PDF in sola lettura. **Da verificare**: il formato reale va letto dalla specifica ufficiale, non ancora accessibile da questo sandbox.

## 3. Scelta del formato

| Formato | Scelta | Motivo |
|---|---|---|
| `.txt`, byte puri, a capo LF | **Sì, formato nativo v1** | Nessun parser, nessuna dipendenza. Entra in un blocco di file system (`fs::MAX_FILE` = 8 KB). |
| `.docx` (Word) | No, per ora. Solo import in tappa futura | È un archivio ZIP compresso con XML dentro. Serve un inflate e un parser XML: troppo per GBA. **Da verificare** dimensione del codice. |
| `.odt`, `.xlsx`, `.pptx` | No, per ora | Stessa struttura ZIP+XML di `.docx`. |
| Formato proprio binario | No | Non serve: il testo semplice è leggibile anche fuori dall'OS. |

Regole del formato v1:
- Solo byte. Encoding unico: **UTF-8** (senza BOM). `write_docx` e `write_odt` rifiutano testo non UTF-8 o con byte di controllo (ammessi solo TAB e LF; CR incluso) prima di creare lo ZIP, così l'XML resta sempre valido. **Da verificare**: caratteri accentati nel font GBA.
- Fine riga = LF. In lettura CRLF e CR diventano LF. In scrittura si scrive sempre LF.
- Nessuna intestazione, nessun metadato. Un file `.txt` si apre con qualsiasi editor.
- Dimensione massima: 8 KB (un file del file system).

## 3b. Compatibilità con le suite esistenti

Obiettivo di Ivan: leggere e scrivere con Microsoft Office, LibreOffice, OpenDocument, Pages e la suite Apple.

| Formato | Dove | Stato |
|---|---|---|
| `.txt` | GBA e macchine potenti | Nativo, tappa 1 |
| `.docx` (Word) | Macchine potenti | Lettura e scrittura, tappa futura. ZIP + XML (ECMA-376). **Da verificare** |
| `.odt` (OpenDocument, LibreOffice) | Macchine potenti | Lettura e scrittura, tappa futura. ZIP + XML (ODF). **Da verificare** |
| `.pdf` | Macchine potenti | Sola lettura, tappa 4 |
| `.pages` (Apple) | Macchine potenti | Lettura del testo (IWA, Snappy + protobuf), **da verificare** su file reali. Scrittura: no |

Limite: il GBA non ha memoria per ZIP e XML completi. La compatibilità piena parte dalle macchine potenti. Decisione (Ivan, 2026-11-26): compatibilità piena sulle macchine potenti. Il GBA usa solo `.txt`.

## 3c. Stato delle tappe

- `office/src/inflate.rs`: DEFLATE (RFC 1951) senza allocazioni. Test su blocchi fissi, dinamici e stored.
- `office/src/zip.rs`: lettura ZIP (stored e DEFLATE). Scrittura stored con CRC-32. Il CRC non si verifica in lettura (**da verificare**).
- `office/src/formats.rs`: lettura del testo di `.docx` e `.odt`; scrittura di un docx e un odt minimi di solo testo. Paragrafi vuoti (`<w:p/>`, `<text:p/>`) diventano a capo; `<text:s text:c="N"/>` dà N spazi. Test su fixture `blank_lines.*` create da LibreOffice (non da Word).
- Entità XML in lettura (docx, odt, pptx, xlsx, ods): `&amp; &lt; &gt; &quot; &apos;`, `&#NNN;` e `&#xHH;` decodificati in UTF-8. Un `&` senza `;` valido è testo; un'entità sconosciuta si copia com'è.
- Verifica: LibreOffice apre i nostri docx e odt e ne estrae il testo corretto. Il nostro lettore legge docx e odt creati da LibreOffice.
- Da verificare: caratteri accentati (il file di test usa UTF-8 nei byte, non Latin-1; resta da controllare sul font GBA e sulle suite Apple).
- `office/src/pdf.rs`: PDF in sola lettura. Flussi FlateDecode, font semplici (1 byte per codice) e Type0/Identity-H (2 byte), con ToUnicode (bfchar, bfrange). Verificato su un PDF creato da LibreOffice e su uno scritto a mano.
- Limiti del PDF (**da verificare**): niente cifratura, niente oggetti compressi in ObjStm, niente ricerca tramite xref (si scandisce il file), CMap con array `[...]` non supportate.
- `office/src/sheet.rs` (tappa 2): fogli a griglia fissa. Formato nativo CSV (RFC 4180, con virgolette). Lettura e scrittura di xlsx (testo e stringhe condivise). Formule: `+ - * /`, parentesi, `A1`, `SUM(A1:B3)`; errori e cicli danno vuoto. Verificato: LibreOffice legge il nostro xlsx.
- `office/src/slides.rs` (tappa 3): formato nativo a diapositive separate da `---`. Lettura di pptx (testo per diapositiva). Scrittura pptx minima (tema, master, layout, fino a 8 diapositive di testo). Verificata con LibreOffice; PowerPoint **da verificare**.
- `.pages`: lettura del solo testo in `office/src/pages.rs` (IWA: chunk, Snappy, protobuf, tipo 2001 campo 3). Non esiste una specifica pubblica di Apple: il campo è **da verificare** su file Pages reali. Scrittura non prevista: per condividere, salvare come Word.

## 3d. Integrazione nella GBA (solo `.txt`)

- `gba/src/main.rs`: l'editor carica il testo con il lettore `.txt` (CRLF e CR diventano LF). Se il file supera i 128 byte dell'editor, si usa il testo grezzo come prima. ROM compilata con nightly.
- Accenti: decisione di Ivan (lettera base, file intatti). In `gba/src/glyph.rs` il secondo byte UTF-8 di `à è é ì ò ù` (e maiuscole) disegna la lettera base. Il primo byte `C3` resta vuoto. **Test** unitari ok. Lettura a 3x5 pixel: **da verificare** in emulatore.
- Il file system del GBA usa ancora nomi senza estensione (`docs/hello`): non rinominati, per non perdere i dati.
- Test host `gba/host/test_root.rs`: non compila per `haiku_gui` mancante. Già così su main prima di questa modifica.

## 4. Modulo testo (`office/src/text.rs`)

- `Text<N>`: buffer fisso di `N` byte, nessuna allocazione, solo `core`.
- Operazioni: `load`, `bytes`, `insert`, `backspace`, `delete`, `left`, `right`, `up`, `down`, `line_col`, `lines`, `line`.
- Errori tipizzati `text::Error` (usati da `zip`, `formats`, `slides`, `sheet`): `BufferTooSmall`, `Corrupt`, `InvalidChar`, `TooLong`, `OutOfGrid`, `Full`, con messaggio in italiano (`Display`). `read_xlsx` non cambia il foglio su errore. `pdf.rs` e `slides::slide` restano su `Option` (**da fare**). Su errore di `load` e `load_csv` il contenuto precedente resta invariato.
- Il modulo non conosce il file system: legge e scrive solo byte. Chi lo usa passa i byte da `Fs` (`gba/src/fs.rs`).

Test host (8, tutti ok):

```sh
cd office && rustc --edition 2021 --test src/text.rs -o /tmp/office_text_test && /tmp/office_text_test
```

## 5. Differenze rispetto all'editor esistente

`gba/src/editor.rs` gestisce già un testo, ma è legato alla tastiera e alla sua schermata. `office/text.rs` è una base separata e riusabile da più app (editor, note, fogli). Quando la suite sarà pronta, l'editor potrà usare questo modulo. Da decidere con Ivan.

## 6. Da verificare

- Consumo reale di RAM e CPU su ARM7TDMI (costo di `insert` con `copy_within` su 8 KB).
- Caratteri accentati nel font del GBA.
- Specifica di `.docx` e `.pdf` (per le tappe future).
