# Microcodice della CPU

> Stato: fatto nel kernel x86-64. Scelta provata sull'host coi file veri, percorso intero in QEMU.
> Che una CPU vera accetti l'aggiornamento è **da verificare**: QEMU non cambia mai revisione.

Il microcodice è il programma interno della CPU. Quello messo dal BIOS è spesso vecchio di anni; gli aggiornamenti
correggono difetti e aggiungono le istruzioni che servono alle difese da MDS e Spectre
([memory-security.md](memory-security.md) §10 e §11). Si perde a ogni spegnimento: si ricarica a ogni avvio e a
ogni risveglio.

## Come funziona

1. `x86/scripts/mkiso.sh` mette `firmware/microcode/` in `boot/ucode.tar`, firmato come il resto. Finisce nella ISO e nel disco installato.
2. GRUB lo carica come modulo `ucod`; `x86/boot/loader.asm` lo copia a 96 MB, sul buffer video che ancora non serve (sulla chiavetta live il kernel lo sposta poi dietro l'heap grande, a 320 MB, per l'installer): al massimo 8 MB, li controlla `mkiso.sh` e il loader lo annota a 0x6A0.
3. `cpu/src/ucode.rs` cerca l'aggiornamento giusto: firma e piattaforma per Intel, tabella delle equivalenze per AMD, somma di controllo, revisione più nuova. Nessun accesso all'hardware: si prova sull'host.
4. `x86/kernel/src/microcode.rs` ne tiene una copia e la dà al core di avvio **prima** di scegliere le difese, poi a ogni altro core, uno alla volta, e di nuovo dopo la sospensione. Il resto dell'archivio torna libero; sulla chiavetta live si sposta dietro l'archivio d'installazione (`mem.rs`, `settle_ucode`), perché l'installer lo scrive sul disco.
5. La CPU verifica da sé la firma del produttore. Se rifiuta, anche con un errore di protezione, si va avanti con quello di prima.

All'avvio una riga dice com'è andata: `[ok] microcodice: da … a …`, `niente di più nuovo`, oppure un avviso.

## AMD: revisione minima

Dopo il bollettino AMD-SB-7033 certi aggiornamenti funzionano solo se il BIOS ha già una revisione minima. La
tabella `AMD_BASE` viene dal `README` di linux-firmware: chi ha il BIOS vecchio riceve l'ultimo firmato come prima.

## Limiti

- Sotto un ipervisore non si carica nulla: tocca alla macchina vera.
- L'immagine disco BIOS di sviluppo (`haikuos.img`) non passa da GRUB e non ha microcodice.
- Un disco installato prima di questa versione ha il vecchio `grub.cfg` nella partizione EFI, che gli aggiornamenti non toccano: niente microcodice finché non si reinstalla.
- Gli aggiornamenti non portano microcodice nuovo: sono 7 MB in più a ogni scaricamento, che al massimo può essere di 64. Lo slot nuovo riceve quello dello slot avviato.
- Mancano cinque famiglie di Intel da server (`firmware/microcode/SOURCE.md`).
- Il kernel i686 e ARM64 non c'entrano.

## Aggiornare i file

`python3 -I tools/microcode.py <intel-ucode> <amd-ucode> firmware/microcode`, poi `SOURCE.md`, `AMD_BASE` e
`cargo test --test ucode` in `cpu/`.

## Prove

- `cpu/tests/ucode.rs`: scelta sui file veri, confronto col catalogo, revisioni minime AMD, file rovinati.
- `x86/scripts/test-microcodice.sh`: kernel `prova-microcodice` in QEMU da BIOS e UEFI. Intel che rifiuta, AMD che accetta (per finta), CPU già aggiornata.
