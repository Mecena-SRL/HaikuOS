# Servizio dei file

Un solo servizio per tutti (scrivania, app isolate, Archivi, programmi di altri sistemi), sopra Kintsugi e sopra i volumi esterni (`fs/vol`, `fatfs/`). **Nessun file intero in memoria**: si legge e si scrive a pezzi, le dimensioni sono `u64`.

Stato: contratto. Oggi la scrivania tiene i file interi in memoria.

## Operazioni

| Operazione | Che cosa fa |
|---|---|
| `open(percorso, modo) -> h` | modo: `leggi`, `nuovo` (fallisce se c'è), `sostituisci`, `modifica` (sul posto) |
| `size(h) -> byte` | |
| `read(h, da, buf) -> n` | meno di `buf` solo a fine file |
| `write(h, da, dati) -> n` | sempre in coda (`da` = byte già scritti); altrove solo in `modifica`, dove il volume lo sa fare |
| `truncate(h, byte)` | solo in `modifica` |
| `close(h, tieni)` | con `nuovo` e `sostituisci` il file compare, tutto insieme, solo con `tieni`; senza, non resta niente e il vecchio è intatto |
| `list(cartella, da_voce, buf)` | a pagine: nome, cartella?, dimensione |
| `stat`, `mkdir`, `rename`, `remove` | `rename` solo dentro lo stesso volume |
| `space(volume) -> (liberi, totali)` | per dire prima se ci sta |

- **Percorsi:** `casa:/Documenti/a.txt` per Kintsugi, `<volume>:/…` per un disco esterno. Il servizio decide quali volumi e cartelle vede chi chiama: il percorso non dà diritti.
- **Pezzi:** al massimo 1 MB per chiamata. Nessuna chiamata dura più di un pezzo.
- **Avanzamento e annullamento:** non servono chiamate apposta. Chi copia fa il giro a pezzi, mostra `scritti / size` e per annullare chiude senza `tieni`. Chi muore con un file aperto vale come annullato.
- **Errori:** quelli di `fs_vol::Error`. Un formato che non regge la misura (FAT32 oltre 4 GB) o la scrittura sul posto risponde `Unsupported`, prima di cominciare quando la misura è nota.

## Che cosa serve sotto

- **Kintsugi:** ha già `read`/`write` a intervalli, `truncate`, `readdir`, `rename`, `space`. Per `nuovo`/`sostituisci`: file provvisorio e `rename` alla chiusura.
- **Volumi esterni:** a `fs_vol::Fs` mancano la scrittura a pezzi in coda (`create`, `append`, `finish`/abbandona) e la lettura delle cartelle a pagine. `write` (file intero) resta per i file piccoli.

## Chiamate

Alla scrivania fuori dal kernel e alle app arrivano come chiamate di sistema; per la scrivania i numeri 0x120-0x12F.
