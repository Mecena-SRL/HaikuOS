# File di sistema fuori dal kernel

App, caratteri e voce non stanno più nell'immagine del kernel: stanno in un **pacco** (`sistema/`)
che viaggia in coda a `kernel.bin` e resta in memoria, sola lettura. Il kernel passa da 40 a 24 MB
e non cresce più quando si aggiunge un'app (28/12/2026).

## Aggiungere un file
1. Nel sorgente: `haiku_sistema::grande!("../../apps/bin/x.elf")` (percorso relativo al sorgente).
2. In `sistema/lista.txt`: `apps/bin/x.elf`. Se manca, il kernel non compila.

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
- Pacco fino a 34 MB (oggi 17): in memoria sta fra il kernel e il loader (76 MB).
- Tutto in RAM dall'avvio, come prima. **Non è il posto per i modelli dell'IA**: serve un file a
  parte letto a richiesta (ISO e disco, verificato, legato allo slot), ancora da fare.
