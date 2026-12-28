# Driver chiusi in gabbia

**Regola (Ivan, 28/12/2026):** ciò che non possiamo riscrivere e non ha un driver aperto si include e si fa
funzionare lo stesso, chiuso, come servizio a parte accanto al microkernel. Vale la [sandbox del
firmware](firmware-sandbox.md), tipo B: ring 3, spazio di indirizzi proprio, solo i registri e le pagine DMA del
suo dispositivo (dominio IOMMU dove c'è), niente file né rete, guasto = stop.

## Pezzo comune

1. **Caricatore** (fatto): `elfload/src/rel.rs` carica un `.o` x86-64, lega i simboli mancanti e separa codice,
   costanti e dati (W^X). Prova: `cargo test -p haiku-elfload` (con `WL_BLOB=…` carica anche il driver vero).
2. **Ospite** (fatto per `wl`): `wlhost/` dà le 85 funzioni, con l'hardware dietro il tratto `Dev`. Col driver
   vero `wlc_attach` parte, legge PCI e chip di una scheda finta e si arrende con un errore. Non ancora un
   programma in ring 3.
3. **Recinto** (fatto in prova): il [processo dei driver](driver-processo.md). `apps/wl` riceve il file dal
   kernel, lo carica negli ultimi 2 GB (il codice vuole indirizzi del nucleo) e lo sigilla (`SIGILLA`). Col driver
   vero `wlc_attach` gira in ring 3 e si arrende perché la scheda è finta (`x86/scripts/test-wl.sh`).

**Il driver chiuso è spento:** sta solo nel kernel di prova (`wl-prova`). Sulle schede interne l'IOMMU non
confina ancora il DMA: finché non lo fa, accenderlo vuol dire fidarsi del driver di Broadcom con tutta la memoria.
Mancano anche: scaricare il file, i pacchetti in memoria DMA, le interruzioni, rete e WPA.

## Primo ospite: Wi-Fi BCM4360 (`wl`, Broadcom 6.30.223.271)

- Chiede **85 funzioni** (`osl_*`: memoria, PCI, registri, pacchetti, DMA; `wl_*`: timer, eventi, ricezione),
  **nessuna di Linux**. Il codice che le collega a Linux è a licenza permissiva (tipo ISC). Il microcodice della
  scheda è già dentro il `.o`.
- **Licenza del `.o`:** si può ridistribuire solo intero e accettando di tenere indenne Broadcom; vietato
  smontarlo. Quindi **non sta nel repo né nell'immagine**: lo scarica il computer dell'utente (archivio Ubuntu,
  `restricted/b/bcmwl/bcmwl_6.30.223.271+bdcom.orig.tar.gz`) e si controlla l'impronta. La prima volta serve
  un altro collegamento.
- Senza Mac vero si prova solo il caricamento: nessun emulatore ha la BCM4360.
