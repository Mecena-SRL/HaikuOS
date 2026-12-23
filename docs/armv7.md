# ARMv7 a 32 bit (Nexus 7 2013, Android vecchi)

Cartella `armv7/`, target `armv7a-none-eabihf`. Prova: `armv7/scripts/test-qemu.sh` (QEMU virt, Cortex-A15 e Cortex-A7).

## Fatto (passo 1)
- Avvio in modo Supervisor: solo il core 0, VFP/NEON acceso, vettori (VBAR), `.bss` a zero.
- Vettori: un accesso sbagliato si dice, con l'indirizzo, e ferma tutto; uno di prima, arrivato in ritardo, si dice e basta.
- MMU a descrittori corti: sezioni da 1 MB. In cache sta solo la RAM del kernel; schermo e RAM della GPU ne restano fuori; il resto è un dispositivo.
- Orologio in microsecondi (`board::now_us`): timer generico in QEMU, contatore di Qualcomm sul Nexus 7.
- Heap da 1 MB (`haiku_memcore`, come ARM64). Monolite, canale mk e sandbox comuni (`mk/`): stesse prove di x86-64 e ARM64.
- Kernel di circa 90 KB.

## Passo 2: Nexus 7
- Feature `flo`: link a 0x80208000, seriale UART-DM (0x16640000), schermo lasciato dal bootloader (MDP4 DMA_P). Prova: [nexus7.md](nexus7.md).
- Ciò che il kernel dice va anche sullo schermo (`text.rs`), coi caratteri del kernel x86.
- **GPU Adreno 320** (`gpu.rs`): qui solo registri, RAM e microcodici; il driver è quello comune ([gpu-adreno.md](gpu-adreno.md)). All'avvio si accende, passa la prova uguale per ogni scheda e disegna metà schermo. I microcodici li dà la stessa sandbox del kernel x86 (`fwbox.rs`).
- Kernel di circa 190 KB, immagine 250 KB. Provata intera solo su un banco nostro, mai sul tablet.

## Prossimi passi
1. RAM dal device tree (`r2` all'avvio), tick con interrupt (GIC), app in modo User.
2. La scrivania comune (`desk/`) sullo schermo, con la GPU che la compone.
3. Nexus 7: ciò che dirà la prima foto, poi tocco, memoria interna (eMMC) e gli altri tre core.
