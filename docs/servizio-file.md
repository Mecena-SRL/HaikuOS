# Servizio dei file

Un solo servizio per tutti (scrivania, app isolate, Archivi, programmi di altri sistemi), sopra Kintsugi e sopra i volumi esterni (`fs/vol`, `fatfs/`). **Nessun file intero in memoria**: si legge e si scrive a pezzi, le dimensioni sono `u64`.

Stato: **collegabile nell'avvio normale** per la casa (`casa:/…`). Dalla scrivania è `Fs::servizio` (`desk/src/servizio.rs`); il cuore è `kintsugi/src/service.rs`; la scrivania fuori dal kernel usa le chiamate 0x120 `open`, 0x121 `read`, 0x122 `write`, 0x123 `close`, 0x124 `size`. Le chiavette ci sono (`<volume>:/…`, `x86/kernel/src/usbvol.rs`, maniglie nel bit 62): `leggi`, `nuovo`, `sostituisci`, `space`, `mkdir`, `rename`, `remove` (con il contenuto) ed espulsione; si scrive su FAT32, exFAT, NTFS, ext e HFS+ sani, una scrittura alla volta, in cartelle che esistono già. Mancano: `list`, `set_time`, `free_name`, per la casa `mkdir` e `rename`, e le app isolate. La scrivania tiene ancora i file interi in memoria.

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
| `set_time(percorso, data)` | data di modifica di file o cartella (chi estrae la conserva) |
| `free_name(cartella, nome) -> nome` | il primo nome libero |
| `space(volume) -> (liberi, totali)` | per dire prima se ci sta |

- **Percorsi:** `casa:/Documents/a.txt` per Kintsugi, `<volume>:/…` per un disco esterno. Il servizio decide quali volumi e cartelle vede chi chiama: il percorso non dà diritti.
- **App isolate:** non conoscono percorsi. Al posto del percorso danno la maniglia di un file avuto dall'utente: `open`, `mkdir` e `list` lavorano **accanto** a quel file (se il volume si legge soltanto, in Download) o sotto la cartella data; `list` scende nell'albero.
- **Pezzi:** al massimo 1 MB per chiamata. Nessuna chiamata dura più di un pezzo.
- **Avanzamento e annullamento:** non servono chiamate apposta. Chi copia fa il giro a pezzi, mostra `scritti / size` e per annullare chiude senza `tieni`. Chi muore con un file aperto vale come annullato.
- **Errori:** quelli di `fs_vol::Error`. Un formato che non regge la misura (FAT32 oltre 4 GB) o la scrittura sul posto risponde `Unsupported`, prima di cominciare quando la misura è nota.

## Che cosa serve sotto

- **Kintsugi:** ha già `read`/`write` a intervalli, `truncate`, `readdir`, `rename`, `space`. Per `nuovo`/`sostituisci`: file provvisorio e `rename` alla chiusura.
- **Volumi esterni:** il thread Dischi aggiunge a `fs_vol::Fs` `create`, `append`, `close(tieni)` e `list_page`; un solo scrittore per volume (il secondo riceve `Busy`); `modifica` sui volumi esterni è `Unsupported`. `write` (file intero) resta per i file piccoli.

## Chiamate

Alla scrivania fuori dal kernel e alle app arrivano come chiamate di sistema; per la scrivania i numeri 0x120-0x12F.
