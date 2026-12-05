# virtio-gpu: primo driver GPU di HaikuOS

> Fase 2 di [graphics-acceleration.md](graphics-acceleration.md). Schermo in 2D, calcolo in 3D virgl, solo QEMU. I numeri sono misurati in QEMU senza KVM (TCG) su una macchina cloud: valgono come confronto, non come valori assoluti. Ciò che non è misurato è segnato **da verificare**.

## 1. Cosa c'è

| Pezzo | Dove | Cosa fa |
|---|---|---|
| Trasporto virtio 1.x | `virtio/src/lib.rs` | Capability PCI (common, notify, isr, device, MSI-X), negoziazione: solo `VERSION_1`. |
| Virtqueue split | `virtio/src/queue.rs` | Coda a dimensione fissa, lista dei liberi tenuta dal driver (un dispositivo che sbaglia non la rompe). |
| Comandi GPU 2D | `virtio/src/gpu.rs` | GET_DISPLAY_INFO, RESOURCE_CREATE_2D, ATTACH_BACKING, SET_SCANOUT, TRANSFER_TO_HOST_2D, RESOURCE_FLUSH, con fence. |
| Comandi 3D virgl | `virtio/src/gpu.rs`, `virtio/src/virgl.rs` | Contesto, buffer 3D, SUBMIT_3D, lettura dall'host; shader di calcolo TGSI, costanti, buffer di shader, lancio. |
| Driver | `x86/kernel/src/vgpu.rs` | Registri, memoria DMA, polling, microkernel `gpu-virtio`, backend fusion. |
| Prova | `x86/scripts/test-virtio-gpu.sh` | Quattro avvii in QEMU (sotto). |

Il crate `virtio/` è puro: `no_std`, niente heap, niente registri. 17 test sull'host con una memoria finta e un dispositivo finto (`cargo test` in `virtio/`).

## 2. Come funziona

- **Schermo senza copie della CPU.** La risorsa 2D dello schermo è appoggiata direttamente sul buffer di lavoro del kernel (`fb::BACK`). Il compositore disegna lì come prima. Un flush manda al dispositivo solo il rettangolo cambiato: TRANSFER_TO_HOST_2D più RESOURCE_FLUSH, due comandi e un solo campanello.
- **Flush asincrono, come il driver Linux.** Il flush mette i comandi in coda, suona il campanello e torna subito. L'attesa della fence avviene solo prima di ridisegnare il buffer di lavoro (`Fb::back_px`), così l'host copia mentre la CPU prepara il fotogramma dopo e non si vedono pixel a metà.
- **Fence su ogni comando.** La risposta deve riportare la stessa fence, altrimenti è un errore.
- **Interrupt: polling con budget.** Il dispositivo offre MSI-X, ma il kernel non ha ancora APIC: il driver aspetta al massimo 200 ms per gruppo di comandi. Niente interrupt nell'anello (`NO_INTERRUPT`).
- **Memoria presa all'avvio.** Coda (4 KB), comandi (4 KB), risorsa di prova (256 KB). Nessuna allocazione nel percorso dei comandi.
- **Ripiego.** Se il dispositivo manca o un comando fallisce, il driver si ferma e il flush torna alla VRAM VBE. Senza VBE (`-vga none`) lo schermo nasce dal driver, alla misura che dichiara il dispositivo.
- **Microkernel.** Manifest `gpu-virtio` (tipo Gpu, dipende da Memory, non obbligatorio), stato pronto/fermo, contatori (accettati, completati, rifiutati). Il monolite non sceglie nulla: vede solo stato e contatori.

## 3. Numeri misurati

QEMU 8.2 TCG (senza KVM), `-m 512M`, scrivania vettoriale (`desk`). "CPU" è il tempo che la CPU passa nel flush; il resto lo fa l'host in parallelo.

**Prova del profilo** (media di 16):

| Schermo | virtio-gpu, a schermo | virtio-gpu, CPU | VBE (copia in VRAM) |
|---|---|---|---|
| 2560×1600 pieno | 1,6 ms | 89 µs | 126 ms |
| 2560×1600, riquadro 64×64 | 59 µs | 16 µs | 199 µs |
| 3840×2160 pieno | 3,4–4,2 ms | 71 µs | 214–256 ms |
| 1280×800 pieno (solo virtio) | 0,56 ms | 138 µs | — |

**Scrivania vettoriale** (sblocco, Applicazioni animate, puntatore in movimento; flush del rettangolo cambiato per fotogramma):

| Avvio | Flush per fotogramma |
|---|---|
| VGA + virtio-gpu, 2560×1600 | 75 µs |
| Solo VGA (VBE), 2560×1600 | 104 ms |
| Solo virtio-gpu, 1280×800 | 81 µs |

Il disegno del fotogramma resta lento in TCG (0,4–3 s: la CPU è emulata). Con virtio il flush non pesa più sul fotogramma. Pochi campioni (il log scrive un fotogramma ogni 30). **Da verificare** con KVM, dove la copia VBE sarà molto più veloce.

Backend fusion (sonda vera con il timer): lancio di un comando 83–248 µs, copia verso l'host 1–2 GB/s; 65 536 unità da 64 byte riempite e copiate in 1,6–6,7 ms, somma corretta.

## 4. Calcolo sulla GPU (3D virgl) e fusion

Con `virtio-gpu-gl-pci` l'host offre la feature `VIRGL`. Il driver crea un contesto 3D, un buffer di shader da 64 KB e uno **shader di calcolo** scritto nella lingua GPU nostra ([gpu-api.md](gpu-api.md), `haiku_gpu::kernels::splitmix_sum`), tradotto in TGSI e compilato dall'host una volta all'avvio. La GPU calcola davvero: ogni filo fa K unità del lavoro di prova di fusion (splitmix64) e scrive una somma parziale. La CPU legge i parziali (TRANSFER_FROM_HOST_3D) e li somma.

TGSI in virgl non ha interi a 64 bit: prodotti e scorrimenti sono fatti a metà da 32 bit. Lo stesso programma, eseguito dall'interprete CPU di `haiku_gpu`, è provato sull'host contro `haiku_fusion::unit_value`.

`vgpu::FusionDev` (la GPU) e `vgpu::CpuDev` (la CPU) implementano `haiku_fusion::Backend`. La sonda misura con il timer: lancio = lavoro di un'unità, costo per unità = lavoro di riferimento.

Misurato in QEMU (TCG; l'host fa girare la GPU con Mesa llvmpipe su 4 core), 4 194 304 unità, tre avvii con il TSC tarato a ~2,1 GHz:

| Chi | Tempo | Unità alla GPU |
|---|---|---|
| Solo GPU | 3,3–3,6 ms | 100% |
| Solo CPU | 5,1–5,5 ms | 0% |
| GPU + CPU (fusion) | 2,8–3,8 ms | 54–67% |

Somma sempre corretta. Fusion divide in base alle misure e di solito batte entrambi; una volta su tre è stata più lenta della GPU da sola (la sonda ha stimato male). In un avvio il TSC è stato tarato a 8,4 GHz sotto il carico di OpenGL: quei tempi sono scartati. **Da verificare** con una GPU vera: llvmpipe è una GPU emulata sulla CPU dell'host.

Con il 3D la GPU calcola anche lo **sfondo della scrivania** (2560×1600 in 0,10 s invece di 2,2–3,0 s della CPU emulata, pixel uguali): vedi [gpu-api.md](gpu-api.md) §5.

Senza 3D (`virtio-gpu-pci`) la GPU non calcola: fusion le dà solo lavori di riempimento e copia di risorse 2D, la somma la fa la CPU.

## 5. Pari al driver ufficiale?

Per lo stesso dispositivo (virtio-gpu 2D) il confronto giusto è il driver `virtio_gpu` di Linux.

| Cosa | Linux | HaikuOS |
|---|---|---|
| Rettangoli cambiati, senza copia della CPU | sì | sì |
| Flush asincrono con fence | sì | sì |
| Interrupt (MSI-X) | sì | no: polling (manca l'APIC) |
| Più schermi, EDID, cursore hardware | sì | no |
| Calcolo 3D virgl (shader di calcolo) | sì | sì: uno shader, lavoro di prova |
| Disegno 3D virgl, venus, blob resources | sì | no (piano sotto) |

Per il 2D il percorso dei pixel è lo stesso. Il tempo di Linux sulla stessa macchina non è misurato: **da verificare**.

Per le GPU vere (Intel, AMD, NVIDIA) "pari al driver installato" vuol dire 3D, shader, video e gestione dell'energia. È il lavoro più grande del progetto: servono hardware vero per provarlo e, per NVIDIA, firmware firmato. Qui c'è solo QEMU.

## 6. Limiti

- Solo QEMU. virtio-gpu esiste solo nelle macchine virtuali.
- Una coda (controlq), comandi sincroni a gruppi di 4. Nessuna cursorq: il cursore lo disegna il compositore.
- Ordine dei comandi in un gruppo: QEMU li esegue in ordine. Altri host virtio (crosvm, cloud-hypervisor) **da verificare**.
- Il dispositivo deve stare nella mappa identità del kernel (0–1 GB, 3–4 GB). In QEMU la BAR è sotto i 4 GB; con molta RAM potrebbe salire sopra (**da verificare**).
- Niente MSI-X finché il kernel non ha APIC. Il polling consuma CPU solo se si ridisegna prima che l'host abbia finito.
- Niente EDID, niente ridimensionamento a caldo, un solo schermo.

## 7. Prossimi passi (**da verificare**)

- **API nostra** in Rust: la lingua dei programmi c'è ([gpu-api.md](gpu-api.md)); mancano dispositivi, buffer, immagini e code con fence.
- **Compositore sulla GPU:** lo sfondo è fatto; restano vetro smerigliato, ombre, riempimenti, copie e fusioni.
- **venus (Vulkan):** QEMU 8.2 non lo offre; serve un QEMU più recente.
- **APIC e MSI-X:** interrupt al posto del polling (tocca il lavoro SMP).

Per provare il 3D serve OpenGL nell'host: `Xvfb` più Mesa (`apt-get install xvfb libgl1-mesa-dri libegl-mesa0`) e QEMU con `-display gtk,gl=on -device virtio-gpu-gl-pci`. Con `-display sdl,gl=on` QEMU 8.2 si ferma (libepoxy senza contesto). `egl-headless` richiede `/dev/dri`, che qui non c'è.

## 8. Come provarlo

```
cd virtio && cargo test
cd x86 && ./scripts/build.sh && ./scripts/test-virtio-gpu.sh
```

Lo script fa quattro avvii. Tre a 512 MB sulla scrivania vettoriale: VGA più virtio-gpu (driver attivo, misure, fusion, schermata dell'host), solo VGA (ripiego su VBE, fotogrammi per il confronto), solo virtio-gpu (scrivania senza VBE). Il quarto (512 MB) usa il 3D virgl: calcolo sulla GPU, fusion GPU + CPU, sfondo della scrivania calcolato dalla GPU. Dura circa 6 minuti in TCG.

## 9. Resize RGBA8 attraverso virgl

```sh
KERNEL_FEATURES=virgl-resize-test bash x86/scripts/build.sh
bash x86/scripts/test-virgl-resize.sh -smp 4
```

La prova è esplicita, non parte nell'avvio normale. Crea due buffer di staging
DMA posseduti dal driver, carica la sorgente una sola volta con
`TRANSFER_TO_HOST_3D`, lancia lo shader TGSI per due fasce e recupera i risultati
con `TRANSFER_FROM_HOST_3D`. Confronta tutti i 5.063 pixel con il riferimento
CPU e stampa i tempi, comprese le copie ma non l'inizializzazione delle
risorse. Le fasce sono limitate ai buffer di prova da 64 KiB, non una
promessa di resize 4K nel driver. I buffer non vengono riusati dopo errori di
trasferimento. Non è ancora un servizio offerto alle applicazioni.

Il runner usa `virtio-vga-gl` come schermo primario; senza sessione grafica
prova SDL offscreen, altrimenti GTK. `VIRGL_DISPLAY` permette di scegliere
un'altra configurazione GL compatibile. QEMU con Mesa llvmpipe verifica il
protocollo virtuale e la correttezza, non le prestazioni di una scheda fisica.
Vedi la [matrice e i criteri di prova](hardware-validation.md).
