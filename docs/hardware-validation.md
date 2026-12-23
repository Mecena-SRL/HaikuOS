# CPU e GPU: criteri di compatibilità e prestazioni

Il codice del sistema rimane in Rust. Il protocollo applicativo è comune; lo
stack non presume che GPU diverse abbiano lo stesso formato di comandi, che
la VRAM si sommi automaticamente, o che più schede diano sempre meno latenza.

## Scala delle prove

- **Compila:** il target accetta il codice. Non prova l'avvio.
- **Avvio virtuale:** boot, output seriale e controlli funzionali della VM.
- **Backend virtuale:** valori o pixel confrontati con un riferimento, con
  upload, fence e readback reali nel protocollo virtuale.
- **Hardware:** identificatore preciso di GPU, firmware, bus e modello della
  macchina; avvio, stabilità e risultati riproducibili sul dispositivo.
  Compute, rendering 3D, presentazione e media sono quattro capacità
  distinte. Una non implica le altre.
- **Ottimizzato:** rispetto al percorso più veloce già verificato per quel
  lavoro, il backend migliora latenza o throughput senza peggiorare oltre
  l'obiettivo dichiarato per interfaccia e audio. Misurare p50/p95/p99 e
  includere coda, copie e attese; indicare risoluzione, alimentazione,
  driver/firmware, temperatura, lavoro e carico concorrente.

| Piattaforma | Evidenza HaikuOS per questa passata | Passo ancora richiesto |
|---|---|---|
| x86-64, QEMU q35 | Boot, virtio e prova compute virgl dichiarate per questa immagine di test, con Mesa software sull'host | Ripetere con backend accelerato su host fisico; draw con texture e profondità, presentazione |
| ARM64, QEMU virt | Script di boot e prova ELF nativa in EL0 | GPU nativa e compatibilità del SoC non provate |
| ARMv7, QEMU virt | Boot di prova Cortex-A15 e Cortex-A7 | Board reale, loader applicativo e GPU della board |
| Intel / AMD x86-64 | Percorso x86-64 comune, qui verificato solo in VM | Scegliere modello e PCI ID; driver e test per lo specifico controller grafico (Intel o AMD) |
| NVIDIA Pascal (GT 1030, GTX 1050-1080 Ti) | Driver nativo per calcolo e copia sullo schermo, coi firmware nella ISO; provato solo su una scheda finta | Collaudo sulla scheda; nessun 3D nativo dichiarato |
| Apple Silicon M2 | Target ISA ARM64 generico, non un port Apple | Avvio, GPU e gestione energetica specifici della piattaforma; UTM è un test separato |
| Apple Silicon M4 | Target ISA ARM64 generico, non un port Apple | Verifica separata da M2 di SoC, GPU e firmware; UTM è un test separato |
| Qualcomm ARM64 / Adreno | Nessun boot nativo di una board specifica verificato qui | Scegliere modello e generazione; separare avvio e driver GPU |
| Altri ARM / Mali | Nessuna deduzione dal fatto che la CPU sia ARM | Driver per la GPU e validazione della singola board |

Riferimenti di piattaforma, non backend già integrati:
[ANV Intel](https://docs.mesa3d.org/drivers/anv.html),
[RADV AMD](https://docs.mesa3d.org/drivers/radv.html),
[NVK NVIDIA](https://docs.mesa3d.org/drivers/nvk.html),
[Asahi M2](https://asahilinux.org/docs/platform/feature-support/m2/),
[Asahi M4](https://asahilinux.org/docs/platform/feature-support/m4/),
[Freedreno/Turnip per Adreno](https://docs.mesa3d.org/drivers/freedreno.html),
[Panfrost/PanVK per Mali](https://docs.mesa3d.org/drivers/panfrost.html).

## Prova multi-GPU prima di dichiarare prestazioni

1. Ripetere lo stesso risultato su ogni dispositivo singolarmente. Elencare
   solo le funzioni che il dispositivo ha convalidato.
2. Misurare almeno CPU, singola GPU più veloce, CPU+GPU, due GPU concorrenti,
   separando dati residenti da trasferimenti. Usare buffer diretti solo
   quando il backend ne ha verificato la condivisione; altrimenti passare
   dalla RAM con costo dichiarato.
3. Provare una situazione interattiva oltre all'export offline: playback
   mentre si elabora altro materiale. Registrare frame persi e latenza delle
   code; il piano deve poter scegliere una sola GPU o la CPU.
4. Registrare perdita del dispositivo, timeout e risultato incompleto senza
   riutilizzare buffer ancora raggiungibili dal dispositivo. Il riferimento
   CPU deve restare disponibile anche quando l'accelerazione non lo è.

Questi gradini non sono una promessa di supporto universale. Il traduttore
di ISA ospite e il rendering applicativo 3D accelerato rimangono lavori
distinti dal compute virtuale.
