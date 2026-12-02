# virtio-gpu: primo driver GPU di HaikuOS

> Fase 2 di [graphics-acceleration.md](graphics-acceleration.md). Solo 2D, solo QEMU. I numeri sono misurati in QEMU senza KVM (TCG) su una macchina cloud: valgono come confronto, non come valori assoluti. Ciò che non è misurato è segnato **da verificare**.

## 1. Cosa c'è

| Pezzo | Dove | Cosa fa |
|---|---|---|
| Trasporto virtio 1.x | `virtio/src/lib.rs` | Capability PCI (common, notify, isr, device, MSI-X), negoziazione: solo `VERSION_1`. |
| Virtqueue split | `virtio/src/queue.rs` | Coda a dimensione fissa, lista dei liberi tenuta dal driver (un dispositivo che sbaglia non la rompe). |
| Comandi GPU 2D | `virtio/src/gpu.rs` | GET_DISPLAY_INFO, RESOURCE_CREATE_2D, ATTACH_BACKING, SET_SCANOUT, TRANSFER_TO_HOST_2D, RESOURCE_FLUSH, con fence. |
| Driver | `x86/kernel/src/vgpu.rs` | Registri, memoria DMA, polling, microkernel `gpu-virtio`, backend fusion. |
| Prova | `x86/scripts/test-virtio-gpu.sh` | Tre avvii in QEMU (sotto). |

Il crate `virtio/` è puro: `no_std`, niente heap, niente registri. 13 test sull'host con una memoria finta e un dispositivo finto (`cargo test` in `virtio/`).

## 2. Come funziona

- **Schermo senza copie della CPU.** La risorsa 2D dello schermo è appoggiata direttamente sul buffer di lavoro del kernel (`fb::BACK`). Il compositore disegna lì come prima. Un flush manda al dispositivo solo il rettangolo cambiato: TRANSFER_TO_HOST_2D più RESOURCE_FLUSH, due comandi e un solo campanello.
- **Fence su ogni comando.** La risposta deve riportare la stessa fence, altrimenti è un errore.
- **Interrupt: polling con budget.** Il dispositivo offre MSI-X, ma il kernel non ha ancora APIC: il driver aspetta al massimo 200 ms per gruppo di comandi. Niente interrupt nell'anello (`NO_INTERRUPT`).
- **Memoria presa all'avvio.** Coda (4 KB), comandi (4 KB), risorsa di prova (256 KB). Nessuna allocazione nel percorso dei comandi.
- **Ripiego.** Se il dispositivo manca o un comando fallisce, il driver si ferma e il flush torna alla VRAM VBE. Senza VBE (`-vga none`) lo schermo nasce dal driver, alla misura che dichiara il dispositivo.
- **Microkernel.** Manifest `gpu-virtio` (tipo Gpu, dipende da Memory, non obbligatorio), stato pronto/fermo, contatori (accettati, completati, rifiutati). Il monolite non sceglie nulla: vede solo stato e contatori.

## 3. Numeri misurati

QEMU 8.2 TCG, `-m 128M`, media di 16 flush. Lo schermo VBE scelto dal caricatore è 3840×2160.

| Prova | virtio-gpu | VBE (copia in VRAM) |
|---|---|---|
| Schermo pieno 3840×2160 | 3,4–4,2 ms | 214–256 ms |
| Rettangolo 64×64 | 66–91 µs | 130–231 µs |
| Schermo pieno 1280×800 (solo virtio) | 0,48–0,55 ms | — |

Intervalli da tre o quattro avvii. Il vantaggio grande a schermo pieno viene dall'host: in TCG la copia della CPU nella VRAM emulata è lenta, mentre virtio fa copiare l'host. **Da verificare** con KVM, dove la copia VBE sarà molto più veloce.

Backend fusion (sonda vera con il timer): lancio di un comando 83–248 µs, copia verso l'host 1–2 GB/s; 65 536 unità da 64 byte riempite e copiate in 3,9–6,7 ms, somma corretta.

## 4. Fusion: cosa si può dividere

`vgpu::FusionDev` implementa `haiku_fusion::Backend`.

- **Probe:** misura vera. Lancio = un comando minimo con fence. Banda = trasferimento della risorsa di prova intera. Costo per unità = il lavoro vero (riempi e copia) con 8 byte per unità.
- **Run:** la CPU riempie la memoria di appoggio con i valori delle unità, il dispositivo la copia sull'host con TRANSFER_TO_HOST_2D e fence. La somma di controllo la calcola la CPU sui valori che manda.

Limite onesto: **senza 3D virtio-gpu non calcola.** Sa solo spostare e mostrare pixel. Con il 2D si possono dividere solo lavori di **copia e riempimento** di risorse 2D (composizione di superfici, upload di immagini). Il calcolo resta alla CPU. La potenza è 0: in una VM non si misura (**da verificare** su hardware vero).

## 5. Limiti

- Solo QEMU. virtio-gpu esiste solo nelle macchine virtuali.
- Una coda (controlq), comandi sincroni a gruppi di 4. Nessuna cursorq: il cursore lo disegna il compositore.
- Ordine dei comandi in un gruppo: QEMU li esegue in ordine. Altri host virtio (crosvm, cloud-hypervisor) **da verificare**.
- Il dispositivo deve stare nella mappa identità del kernel (0–1 GB, 3–4 GB). In QEMU la BAR è sotto i 4 GB; con molta RAM potrebbe salire sopra (**da verificare**).
- Niente MSI-X finché il kernel non ha APIC. Il polling consuma CPU solo durante un flush.
- Niente EDID, niente ridimensionamento a caldo, un solo schermo.

## 6. 3D: solo piano (**da verificare**)

Nessun codice. Due strade:

| Strada | Cosa serve | Pro | Contro |
|---|---|---|---|
| virgl | Feature `VIRGL`, contesti 3D, comandi Gallium serializzati | Supportato da QEMU da anni | Serve un compilatore di shader TGSI lato guest: molto codice |
| venus (Vulkan) | Feature `CONTEXT_INIT`, blob resources, protocollo Venus | API moderna, compute vero | Richiede host recente con virglrenderer e Vulkan; protocollo grande |

Ordine proposto: prima APIC e MSI-X, poi blob resources (memoria condivisa), poi venus solo per compute, così fusion avrebbe un dispositivo che calcola davvero. Tutto **da verificare**: stato di venus in QEMU, dimensione del codice, licenze dei pezzi riusabili di Mesa.

## 7. Come provarlo

```
cd virtio && cargo test
cd x86 && ./scripts/build.sh && ./scripts/test-virtio-gpu.sh
```

Lo script fa tre avvii: VGA più virtio-gpu (driver attivo, misure, fusion, schermata dell'host non vuota), solo VGA (ripiego su VBE), solo virtio-gpu (schermo senza VBE).
