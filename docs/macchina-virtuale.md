# Macchina virtuale

Avviare un altro sistema intero dentro HaikuOS, sullo stesso processore (per processori diversi: `docs/traduttori.md`).
Perché una VM e quando invece il layer leggero: `docs/process-cushion.md`.

## Com'è fatta

| Pezzo | Dove | Cosa fa |
|---|---|---|
| Entrare e uscire | `x86/kernel/src/hv.rs`, `hv/svm.rs`, `hv/vmx.rs` (nel kernel) | AMD-V o VT-x, tabelle annidate o EPT, memoria dell'ospite. Niente politica |
| Gestore | `apps/vm` (ring 3, processo isolato) | il giro: fa girare l'ospite, serve le uscite |
| Hardware finto | `vm/` (senza `unsafe`, prove con `cargo test`) | lettura dell'ISO, caricamento di Linux, CPUID, MSR, 8259, 8254, seriale 16550, CMOS, tastiera e mouse PS/2 (i8042), disco e rete virtio, router finto (`rete.rs`) |
| Finestra | `desk/src/apps/macchina.rs` | mostra lo schermo dell'ospite e gli passa i tasti; al kernel chiede quattro cose (`Ganci`) |
| Patto | `vm/src/abi.rs` | `Stato` del processore virtuale, uguale per AMD-V e VT-x |

Sicurezza: il gestore non vede VMCB, VMCS né le tabelle annidate, scrive solo registri dell'ospite; un gestore bucato
resta un programma in ring 3. L'ospite vede solo le sue pagine; porte e MSR escono tutti, tranne quelli che la CPU
cambia da sé all'ingresso (`vmload`). La memoria viene dalla riserva dei programmi Linux e dalla memoria unificata,
e torna allo spegnimento. Un giro dura circa 10 ms, sul core 0.

Tutto l'hardware finto è a porte: nessuna istruzione da decodificare. Il disco è l'immagine ISO stessa, in sola
lettura, su virtio-blk PCI «legacy»; kernel, initrd e riga di comando si prendono dal suo `grub.cfg` o
`isolinux.cfg`, senza BIOS. Lo schermo è un framebuffer 1024×768 in cima alla memoria dell'ospite (fuori dalla
mappa e820, detto a Linux in `screen_info`); la scrivania lo copia a ogni giro. I tasti arrivano dalla finestra
come codici di un insieme 1 americano; il mouse è un PS/2 relativo, quindi il puntatore dell'ospite può scostarsi da
quello della scrivania (un puntatore assoluto, virtio-input, verrà se serve). 

## Rete

La scheda è virtio-net. Dall'altra parte non c'è la rete vera ma un router finto dentro il gestore (`vm/src/rete.rs`,
10.0.3.2, sopra smoltcp): dà l'indirizzo col DHCP (10.0.3.15), risponde alle domande DNS e chiude lì ogni connessione
TCP, che il kernel riapre coi permessi di rete di «Macchina virtuale» (gli stessi socket dei programmi Linux).
Nessun pacchetto dell'ospite arriva sulla rete. Niente UDP oltre a DHCP e DNS, niente ping verso fuori, niente
connessioni in entrata; 16 connessioni insieme.

## Stato (29/12/2026)

- Da un'immagine ISO un Linux di Ubuntu (6.8) arriva alla shell di BusyBox, legge il disco virtuale, riceve
  comandi dalla seriale e si riavvia.
  Prova: `x86/scripts/test-vm.sh [vmlinuz] [busybox]`: AMD-V in QEMU che lo finge, VT-x in Bochs (`BOCHS=...`).
  **Mai provato su un processore vero.**
- App «Macchina virtuale»: si apre aprendo un file `.iso`. Prova: `FINESTRA=1 x86/scripts/test-vm.sh ...`
  (screenshot in `x86/build/vm-finestra.png`).
- Rete TCP verso fuori: l'ospite scarica una pagina dal banco di prova (`FINESTRA=1`).
- Da fare, in ordine: disco scrivibile; altri sistemi (serve un firmware, BIOS o UEFI).
- Per ora l'ISO sta tutta in memoria: per quelle grandi serve leggerla a pezzi dal disco.
- In coda, a bassa priorità: FreeBSD e Solaris/illumos come ospiti (tradurne le chiamate non conviene).
- Limiti: un processore virtuale, niente AVX nell'ospite, niente ACPI né APIC.
