# ARMv7 a 32 bit (Nexus 7 2013, Android vecchi)

Cartella `armv7/`, target `armv7a-none-eabihf`. Prova: `armv7/scripts/test-qemu.sh` (QEMU virt, Cortex-A15 e Cortex-A7).

## Fatto (passo 1)
- Avvio in modo Supervisor: solo il core 0, VFP/NEON acceso, vettori (VBAR), `.bss` a zero.
- MMU a descrittori corti: sezioni da 1 MB, RAM in cache write-back, dispositivi non eseguibili.
- Heap da 1 MB (`haiku_memcore`, come ARM64). Monolite, canale mk e sandbox comuni (`mk/`): stesse prove di x86-64 e ARM64.
- Kernel di circa 90 KB.

## Passo 2: Nexus 7
- Feature `flo`: link a 0x80208000, seriale UART-DM (0x16640000), schermo lasciato dal bootloader (MDP4 DMA_P), barre di prova. Prova: [nexus7.md](nexus7.md).

## Prossimi passi
1. RAM dal device tree (`r2` all'avvio), tick con interrupt (GIC), app in modo User.
2. Schermo: framebuffer lasciato dal bootloader, poi la scrivania comune (`desk/`).
3. Nexus 7 (APQ8064, Krait): seriale MSM, timer Qualcomm (niente timer generico), RAM da 0x80000000,
   `boot.img` per `fastboot boot` (bootloader sbloccato). **da verificare** su hardware.
