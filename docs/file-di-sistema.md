# File di sistema fuori dal kernel

App, caratteri e voce non stanno più nell'immagine del kernel: stanno in un **pacco** (`sistema/`)
che viaggia in coda a `kernel.bin` e resta in memoria, sola lettura. Il kernel passa da 40 a 24 MB
e non cresce più quando si aggiunge un'app (28/12/2026).

## Aggiungere un file
1. Nel sorgente: `haiku_sistema::grande!("../../apps/bin/x.elf")` (percorso relativo al sorgente).
2. In `sistema/lista.txt`: `apps/bin/x.elf`. Se manca, il kernel non compila.

Nel pacco un file viaggia compresso (LZMA, con `xz`) se così occupa meno di tre quarti: `grande!` lo scioglie
la prima volta che serve e lo tiene in memoria. Chi lo usa non se ne accorge (31/12/2026: da 29 a 18 MB).

Gli altri build (test, programmi a parte, ARM) includono il file come con `include_bytes!`.

## Com'è fatto
- `kernel.bin` = kernel (anche compresso LZ4) + pacco + lunghezza + `PAKT`. Il pacco ha in testa
  `HPAK`, lunghezza e impronta, che il kernel conosce dalla compilazione.
- Il loader scioglie il kernel e ci rimette il pacco in coda; `_start` lo sposta sopra lo stack
  prima di azzerare la BSS. Il disco di prova (`build.sh`) fa la seconda metà.
- Un solo file: firma GRUB, slot A/B, aggiornamenti e ritorno indietro valgono com'erano, anche
  per chi è già installato. L'installer riceve il kernel senza pacco e ricompone il file dalla
  memoria, così `inst.tgz` scende da 22 a 12 MB.
- Pacco mancante o rovinato: messaggio a schermo e fermo; lo slot in prova non viene confermato.

## Limiti
- Pacco: il 31/12/2026 sono 18 MB, con 4,5 di firmware Bluetooth. In memoria sta fra il kernel e il loader (68 MB), e `build.sh` si ferma se non ci sta.
- Tutto in RAM dall'avvio, come prima. I file più grossi (modelli dell'IA) sono qui sotto.

## File grandi, letti solo quando servono
Per i file che non stanno nel pacco: restano sul disco e si leggono a pezzi da 4 MB, ognuno verificato.

- Nel kernel: `grandi::apri("modello.gguf")` → `len()`, `pezzi()`, `leggi(n, &mut buf)`. Solo dal core 0;
  `apri` non legge il file.
- Cerca in `/sistema/grandi/` sul volume di sistema, poi in `/sistema/` sulla chiavetta (ISO9660).
- Aggiungerne uno: `python3 x86/scripts/grandi.py riga FILE` dà la riga per `sistema/grandi.txt`
  (nome, byte, radice SHA-256); il file va in `x86/build/grandi/` (o `HAIKU_GRANDI`) prima di `mkiso.sh`,
  che lo mette nella ISO con `NOME.SHA`. Nome fino a 30 caratteri, parti sotto i 2 GB.
- L'installer li copia sul disco. La lista sta nel kernel, quindi segue lo slot A/B; un file nuovo
  va però con un nome nuovo, perché gli aggiornamenti non scaricano ancora i file grandi.
- Dal CD non si leggono (manca ATAPI): serve la chiavetta. GitHub accetta al massimo 2 GB per file
  di una release, quindi una ISO con tutti i modelli va spezzata.
- Prova: `x86/scripts/test-grandi.sh`.
