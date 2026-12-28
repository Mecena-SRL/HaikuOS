# Macchina virtuale

Avviare un altro sistema intero dentro HaikuOS, sullo stesso processore (per processori diversi: `docs/traduttori.md`).
Perché una VM e quando invece il layer leggero: `docs/process-cushion.md`.

## Com'è fatta

| Pezzo | Dove | Cosa fa |
|---|---|---|
| Entrare e uscire | `x86/kernel/src/hv.rs`, `hv/svm.rs`, `hv/vmx.rs` (nel kernel) | AMD-V o VT-x, tabelle annidate o EPT, memoria dell'ospite. Niente politica |
| Gestore | `apps/vm` (ring 3, processo isolato) | il giro: fa girare l'ospite, serve le uscite |
| Hardware finto | `vm/` (senza `unsafe`, prove con `cargo test`) | lettura dell'ISO, caricamento di Linux, CPUID, MSR, 8259, 8254, seriale 16550, CMOS, disco virtio |
| Patto | `vm/src/abi.rs` | `Stato` del processore virtuale, uguale per AMD-V e VT-x |

Sicurezza: il gestore non vede VMCB, VMCS né le tabelle annidate, scrive solo registri dell'ospite; un gestore bucato
resta un programma in ring 3. L'ospite vede solo le sue pagine; porte e MSR escono tutti, tranne quelli che la CPU
cambia da sé all'ingresso (`vmload`). La memoria viene dalla riserva dei programmi Linux e dalla memoria unificata,
e torna allo spegnimento. Un giro dura circa 10 ms, sul core 0.

Tutto l'hardware finto è a porte: nessuna istruzione da decodificare. Il disco è l'immagine ISO stessa, in sola
lettura, su virtio-blk PCI «legacy»; kernel, initrd e riga di comando si prendono dal suo `grub.cfg` o
`isolinux.cfg`, senza BIOS. La rete sarà virtio anche lei, lo schermo un framebuffer lineare nella memoria
dell'ospite.

## Stato (28/12/2026)

- Da un'immagine ISO un Linux di Ubuntu (6.8) arriva alla shell di BusyBox, legge il disco virtuale, riceve
  comandi dalla seriale e si riavvia.
  Prova: `x86/scripts/test-vm.sh [vmlinuz] [busybox]`: AMD-V in QEMU che lo finge, VT-x in Bochs (`BOCHS=...`).
  **Mai provato su un processore vero.**
- Il motore sta solo nel kernel di prova (`vm-prova`): manca l'app.
- Da fare, in ordine: app con finestra (scelta dell'ISO, schermo, tastiera e mouse); rete; disco scrivibile;
  altri sistemi (serve un firmware, BIOS o UEFI).
- Per ora l'ISO sta tutta in memoria: per quelle grandi serve leggerla a pezzi dal disco.
- In coda, a bassa priorità: FreeBSD e Solaris/illumos come ospiti (tradurne le chiamate non conviene).
- Limiti: un processore virtuale, niente AVX nell'ospite, niente ACPI né APIC.
