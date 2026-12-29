# Il processo isolato per i driver

Un driver (nostro o chiuso) gira in ring 3, in uno spazio suo. Vede **solo** la sua scheda: registri, memoria DMA, configurazione PCI. È la base per portare fuori dal kernel rete, dischi e gli altri driver. Il patto sta in `drv/abi.rs`, il kernel in `x86/kernel/src/{processo,driver}.rs`, l'esempio in `apps/driver-prova/`.

## Come si usa

1. Il driver è un programma PIE come `apps/driver-prova` (stesso `.json` e `.ld` della scrivania). `_start(c: &Concessione)`.
2. Il kernel: `driver::avvia(&elf, scheda_pci)`, poi `driver::chiama(op, arg)` quando gli serve qualcosa.
3. Il driver fa il lavoro e torna con `RITORNA(esito)`. Le variabili statiche restano fino alla chiamata dopo; lo stack riparte.

| Nella concessione | |
|---|---|
| `bar[n]` | le BAR di memoria, senza cache; fino a 8 MB in tutto, da 4 KB in su |
| `dma` | 4 MB contigui: indirizzo per il programma (`va`) e per la scheda (`pa`) |
| `dati`, `alto` | per un driver chiuso: il suo file in sola lettura, e 16 MB negli ultimi 2 GB dove caricarlo; `SIGILLA` li rende codice e costanti |
| `confinato` | vero se l'IOMMU chiude la scheda dentro `dma` |
| chiamate | `CFG_LEGGI`, `CFG_SCRIVI` (non le BAR, la ROM, MSI e MSI-X), `ORA_US`, `SCRIVI` |

## Limiti della prima versione

- **DMA:** con Intel VT-d o AMD-Vi la scheda vede solo `dma` (`confinato` vero), anche se è interna; l'unità si accende alla prima richiesta. Senza (PC che non ce l'ha, o il firmware non la dichiara) il driver **non parte**, salvo `rischio` accettato dalla persona. Le interruzioni finte della scheda sono scartate, se l'unità Intel sa rimapparle (su AMD sempre). Il MacBook Pro 13" 2013 ha un processore con VT-d; che il firmware di Apple la dichiari è **da verificare** sul Mac.
- Un driver alla volta, sul core 0, senza interruzioni: si interroga la scheda.
- Ogni `chiama` deve tornare entro 1 secondo, se no il driver è fermato e la scheda perde il DMA. Intanto la scrivania aspetta: i lavori lunghi vanno a pezzi.
- Non si riavvia da solo.

Prova: `x86/scripts/test-driver.sh` (dispositivo `edu` di QEMU: registri, PCI, DMA avanti e indietro, e un accesso fuori posto che lo ferma).
