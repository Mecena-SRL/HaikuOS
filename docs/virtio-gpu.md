# virtio-gpu: primo driver GPU di HaikuOS

> Fase 2 di [graphics-acceleration.md](graphics-acceleration.md). Schermo in 2D, calcolo in 3D virgl, solo QEMU. I numeri sono misurati in QEMU senza KVM (TCG) su una macchina cloud: valgono come confronto, non come valori assoluti. Ciò che non è misurato è segnato **da verificare**.

## 1. Cosa c'è

| Pezzo | Dove | Cosa fa |
|---|---|---|
| Trasporto virtio 1.x | `virtio/src/lib.rs` | Capability PCI (common, notify, isr, device, MSI-X), negoziazione: solo `VERSION_1`. |
| Virtqueue split | `virtio/src/queue.rs` | Coda a dimensione fissa, lista dei liberi tenuta dal driver (un dispositivo che sbaglia non la rompe). |
| Comandi GPU 2D | `virtio/src/gpu.rs` | GET_DISPLAY_INFO, RESOURCE_CREATE_2D, ATTACH e DETACH_BACKING, SET_SCANOUT, TRANSFER_TO_HOST_2D, RESOURCE_FLUSH, con fence. |
| Comandi 3D virgl | `virtio/src/gpu.rs`, `virtio/src/virgl.rs` | Contesto, buffer 3D, SUBMIT_3D, andata e ritorno dall'host; shader di calcolo TGSI, costanti, buffer di shader, copie, lancio. |
| Driver | `gpudrv/src/virtio.rs` | Il contratto comune `hal::Gpu` ([gpu-driver.md](gpu-driver.md)) sopra la coda. Puro: memoria, orologio e campanello li dà il kernel. |
| Trasporto PCI | `x86/kernel/src/vgpu.rs` | Registri, negoziazione, microkernel `gpu-virtio`. |
| Uso nel kernel | `x86/kernel/src/gpus.rs` | Uguale per ogni marca, insieme alle altre schede e al processore ([fusion-gpu.md](fusion-gpu.md)): schermo dietro il canale mk, sfondo della scrivania. |
| Prova | `x86/scripts/test-virtio-gpu.sh` | Quattro avvii in QEMU (sotto). |

I crate `virtio/` e `gpudrv/` sono puri: `no_std`, niente registri. `gpudrv/tests/virtio.rs` fa girare il driver contro un host finto che esegue davvero l'anello: prova di conformità, solo i dati necessari in viaggio, schermo, coda piena, errori e host muto.

## 2. Come funziona

- **Schermo senza copie della CPU.** Il buffer di lavoro del kernel (`fb::BACK`) è mostrato alla scheda (`import`) e il compositore disegna lì come prima. Un flush è un `Present`: manda al dispositivo solo il rettangolo cambiato, due comandi e un solo campanello.
- **Flush asincrono.** `submit` mette in coda e torna subito. L'attesa avviene solo prima di ridisegnare il buffer di lavoro (`Fb::back_px`), così l'host copia mentre la CPU prepara il fotogramma dopo e non si vedono pixel a metà.
- **Otto invii in volo.** Ogni invio ha il suo posto (comandi, risposte, flusso virgl). Solo l'ultimo comando porta la fence: torna a lavoro finito e segnala il punto della linea del tempo.
- **Due copie, solo ciò che serve.** La memoria della scheda sta sull'host. Quella vista anche dalla CPU ha un doppio in RAM: prima di un lancio parte ciò che la CPU può aver cambiato, dopo torna ciò che la scheda ha scritto, e per i programmi in cui ogni filo scrive il suo pezzo (`Uso::Suo`) solo quel tratto. Ciò che il programma riscrive per intero (`shape::fills`) non parte.
- **Polling.** Il kernel non usa ancora MSI-X. Mentre si aspetta un lavoro 3D si risuona il campanello ogni 100 µs: a ogni squillo QEMU guarda le fence, da solo lo fa ogni 10 ms.
- **Host fermo.** Se un invio resta fermo 10 secondi, o un comando fallisce, il driver spegne il dispositivo e dice `Lost`: il lavoro passa alle altre schede e lo schermo, se era suo, torna alla VRAM VBE. Senza VBE (`-vga none`) lo schermo nasce dal driver, alla misura che dichiara il dispositivo.
- **Microkernel.** Manifest `gpu-virtio` (tipo Gpu, dipende da Memory, non obbligatorio): 260 KB presi all'avvio.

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

## 4. Calcolo sulla GPU (3D virgl)

Con `virtio-gpu-gl-pci` l'host offre la feature `VIRGL`. Il driver traduce in TGSI ogni programma della lingua GPU nostra ([gpu-api.md](gpu-api.md)) e l'host lo compila per la sua GPU. All'avvio il kernel ripete sulla scheda la prova di conformità, la stessa di tutti i driver: copie, righe, calcolo contro l'interprete, attese, errori, memoria nuova a zero. Se fallisce, la scheda resta solo per lo schermo.

Misurato in QEMU (TCG; l'host fa girare la GPU con Mesa llvmpipe su 4 core), TSC a circa 2,2 GHz:

| Cosa | Prima | Col contratto |
|---|---|---|
| Prova di conformità | — | 14 ms (53 ms senza risuonare il campanello) |
| Flush 2560×1600 pieno | 9,5 ms | 7–9 ms |
| Flush di un riquadro 64×64 | 1,6 ms | 1,0–1,2 ms |
| Sfondo 2560×1600 (CPU emulata: 1,4 s) | 0,10 s | 0,06 s |

Lo sfondo della scrivania calcolato dalla GPU è identico, pixel per pixel, a quello della CPU: [gpu-api.md](gpu-api.md) §6. **Da verificare** con una GPU vera: llvmpipe è una GPU emulata sulla CPU dell'host.

Senza 3D (`virtio-gpu-pci`) la scheda non calcola: mostra solo immagini.

## 5. Pari al driver ufficiale?

Per lo stesso dispositivo (virtio-gpu 2D) il confronto giusto è il driver `virtio_gpu` di Linux.

| Cosa | Linux | HaikuOS |
|---|---|---|
| Rettangoli cambiati, senza copia della CPU | sì | sì |
| Flush asincrono con fence | sì | sì |
| Interrupt (MSI-X) | sì | no: polling (manca l'APIC) |
| Più schermi | sì | due: la scrivania sul primo, sul secondo ciò che un'app mostra agli altri (`gpus::show_other`) |
| EDID, cursore hardware | sì | no |
| Calcolo 3D virgl (shader di calcolo) | sì | sì: ogni programma della nostra lingua |
| Disegno 3D virgl, venus, blob resources | sì | no (piano sotto) |

Per il 2D il percorso dei pixel è lo stesso. Il tempo di Linux sulla stessa macchina non è misurato: **da verificare**.

Per le GPU vere (Intel, AMD, NVIDIA) "pari al driver installato" vuol dire 3D, shader, video e gestione dell'energia. È il lavoro più grande del progetto: servono hardware vero per provarlo e, per NVIDIA, firmware firmato. Qui c'è solo QEMU.

## 6. Limiti

- Solo QEMU. virtio-gpu esiste solo nelle macchine virtuali.
- Una coda (controlq). Nessuna cursorq: il cursore lo disegna il compositore.
- Ordine dei comandi: QEMU li esegue in ordine. Altri host virtio (crosvm, cloud-hypervisor) **da verificare**.
- `Present` legge solo memoria vista anche dalla CPU (`Heap::Shared` o importata). Niente orologio della scheda (`Timestamp`).
- Niente MSI-X finché il kernel non ha APIC. Il polling consuma CPU solo se si ridisegna prima che l'host abbia finito.
- Dopo la sospensione la scheda non riparte: spenta, lascia lo schermo alla parte VGA (`virtio-vga`), e il 3D si ferma fino al riavvio. Senza parte VGA la macchina non si sospende.
- Niente EDID, niente ridimensionamento a caldo. Il secondo schermo si vede solo se c'è all'avvio: una seconda scheda (`-device virtio-gpu-pci` due volte; in UTM un secondo schermo) o la seconda uscita già accesa. Provato in QEMU con due schede, 1280×800 e 1920×1080: diapositiva, nero e ritorno a riposo.

## 7. Prossimi passi (**da verificare**)

- **Compositore sulla GPU:** lo sfondo è fatto; restano vetro smerigliato, ombre, riempimenti, copie e fusioni.
- **venus (Vulkan):** QEMU 8.2 non lo offre; serve un QEMU più recente.
- **APIC e MSI-X:** interrupt al posto del polling (tocca il lavoro SMP).

Per provare il 3D serve OpenGL nell'host: `Xvfb` più Mesa (`apt-get install xvfb libgl1-mesa-dri libegl-mesa0`) e QEMU con `-display gtk,gl=on -device virtio-gpu-gl-pci`. Con `-display sdl,gl=on` QEMU 8.2 si ferma (libepoxy senza contesto). `egl-headless` richiede `/dev/dri`, che qui non c'è.

## 8. Come provarlo

```
cd virtio && cargo test && cd ../gpudrv && cargo test && cd ..
cd x86 && ./scripts/build.sh && ./scripts/test-virtio-gpu.sh
```

Lo script fa quattro avvii a 512 MB sulla scrivania vettoriale: VGA più virtio-gpu (driver attivo, misure, schermata dell'host), solo VGA (ripiego su VBE, fotogrammi per il confronto), solo virtio-gpu (scrivania senza VBE), virtio-gpu col 3D virgl, una seconda scheda e 4 core (prova di conformità, sfondo della scrivania calcolato dalla GPU, e metà a testa con il processore). Dura circa 4 minuti in TCG.
