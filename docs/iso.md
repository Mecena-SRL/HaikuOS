# ISO avviabile di HaikuOS (x86-64, VM)

Stato: avvio verificato in QEMU 8.2 con BIOS e con firmware UEFI (OVMF), seriale e screenshot del desktop 1280x800. VirtualBox, UTM, VMware e hardware reale: **da verificare**.

## Cosa contiene

- Loader Multiboot2 (`x86/boot/loader.asm`): carica il kernel, prepara il framebuffer e il long mode.
- Kernel x86-64 (`x86/kernel`, `no_std`) con il desktop (`gui/`).
- App pronte al primo avvio, senza installazione: FILE, TERM (terminale), CALC (calcolatrice), WEB (browser), EDIT (editor), SET (impostazioni), ORA (orologio), READ (lettore), IDE.
- Suite documenti: DOCUMENTI (DOC), sola lettura. Con ←/→ scegli tra quattro documenti inclusi (`office/tests/fixtures/`): `sample.docx`, `sample.pdf` (testo), `sample.pptx` (diapositive separate da `---`), `sample.xlsx` (come CSV). Scorrimento con ↑/↓.
- Giochi: SCACCHI (gioco a due, cursore con le frecce, Invio per muovere). Regole da `gba/src/chess.rs`: niente arrocco né en passant, promozione automatica a donna.
- Non incluso: modifica dei documenti, scrittura nei formati office, apertura di file scelti dall'utente (nella ISO non c'è un disco).
- Kernel: circa 24 MB (28/12/2026), compresso nella ISO (`lz4 -l`), più 17 di pacco dei file in coda (`docs/file-di-sistema.md`). Il loader (a 68 MB) lo scioglie a 1 MB. In memoria il limite è 68 MB; il disco di prova (`build.sh`) tiene kernel e pacco fino a 108 MB (`mkimage.py`, `FS_LBA`).

## Come si crea

Requisiti (Debian/Ubuntu):

```sh
sudo apt-get install -y qemu-system-x86 nasm binutils grub-pc-bin grub-efi-amd64-bin grub-common xorriso mtools ovmf
```

Comando (da `x86/`):

```sh
./scripts/mkiso.sh        # produce build/haikuos.iso
```

## Come si avvia

- **QEMU (BIOS):** `qemu-system-x86_64 -cdrom build/haikuos.iso -m 256M -vga std`
- **QEMU (UEFI):** `qemu-system-x86_64 -machine q35 -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=OVARS.fd -cdrom build/haikuos.iso -m 512M -vga std` (`OVARS.fd` è una copia di `OVMF_VARS_4M.fd`)
- **VirtualBox:** nuova VM, tipo "Other / Unknown (64-bit)", 512 MB RAM, grafica VBoxVGA o VMSVGA, collega `haikuos.iso` come CD e avvia.
- **Controllo automatico:** `./scripts/test-iso.sh` (QEMU headless, seriale in `build/iso_serial.log`, screenshot in `build/iso_screen.ppm`).
- **UEFI + virtio-gpu (QEMU):** `bash scripts/test-iso-virtio.sh` controlla la scrivania e il driver GPU dal seriale. Usa OVMF e una copia temporanea delle variabili del firmware. Se OVMF è in un'altra posizione, indica `OVMF_CODE` e `OVMF_VARS` della stessa versione.
- **Profilo 3D opzionale:** `VIRGL=1 bash scripts/test-iso-virtio.sh` richiede QEMU con GTK/OpenGL e virgl; in assenza di una sessione grafica usa Xvfb (oltre ai driver Mesa). Il profilo QEMU non sostituisce una prova nell'app UTM.

## Note

- Nella ISO non c'è un disco ATA con il file system di prova `HAIKUFS1`: sul seriale compaiono due righe `[errore]`. Il desktop non le usa.
- `grub.cfg` chiede il modo grafico 1280x800x32. Se la VM non lo supporta, il loader non trova il framebuffer e il desktop non parte.

## UTM (Mac), UEFI

- Il fix: senza `grub-efi-amd64-bin` la ISO era solo BIOS e UEFI non la trovava. Ora `mkiso.sh` si ferma se manca e verifica l'avvio UEFI nella ISO.
- Verificato in QEMU con OVMF (q35, 512 MB, virtio-gpu): desktop vettoriale 1920x1080 con `gpu-virtio` pronto. UTM: da verificare.
- Impostazioni UTM: Architettura x86_64, Macchina q35, UEFI Boot attivo, CPU Default, RAM 2048 MB, Display Virtio-GPU (desktop vettoriale, driver `gpu-virtio`; se non parte, ripiega su VGA con il desktop vecchio), Drive: CD/DVD con `haikuos.iso` come primo (avvio da CD), nessun disco. La BAR della GPU può stare sopra 512 GB: la mappa del kernel ha due blocchi da 512 GB (`paging.rs`).
- Installer su disco: non c'è. `setup/` (haiku-setup) è solo la libreria della password, non è collegata al primo avvio.

## VirtualBox

`x86/scripts/vbox-create.sh` crea la VM "HaikuOS" (BIOS, 512 MB, VGA 1280x800) con `build/haikuos.iso` nel lettore DVD. Poi: `VBoxManage startvm HaikuOS`.

Stato: la VM viene creata e registrata (verificato). L'avvio non è verificato: nell'ambiente di sviluppo VirtualBox è installato ma senza modulo kernel (`vboxdrv`) e senza KVM, quindi non può far partire VM.

## File dell'utente (disco di prova)

FILE mostra i file del disco HAIKUFS1 (`x86/disk/`): ogni file della cartella entra nel disco, dopo `LEGGIMI.TXT`. Massimo 15 file, nomi fino a 15 caratteri, testo fino a 8 KB in totale.

Per aggiungere file: copiali in `x86/disk/`, poi `./x86/scripts/build.sh` e avvia `build/haikuos.img` (disco master IDE). La ISO non ha disco: mostra i file incorporati.

## Avvio UEFI e framebuffer

- La ISO è ibrida: GRUB EFI (`/EFI/BOOT/BOOTX64.EFI`) e GRUB BIOS. Richiede `grub-efi-amd64-bin` oltre a `grub-pc-bin`.
- Il loader non chiede una risoluzione: GRUB imposta 1280x800x32 (`grub.cfg`) e passa il framebuffer nei tag Multiboot2. Il loader mappa la memoria 0..4 GB, così il framebuffer funziona anche a indirizzi come 0x80000000.
- Limite: un framebuffer sopra 4 GB non è ancora mappato. Se manca il framebuffer, il kernel scrive sul seriale e si ferma.
- Al boot il messaggio "HaikuOS: avvio in corso..." compare solo per un attimo, poi il desktop.

## Prova di avvio su main (sessione del 28 nov)

- Build: `x86/scripts/mkiso.sh` compila senza errori (Rust, grub-mkrescue, xorriso). ISO prodotta in `x86/build/haikuos.iso` (non in git).
- QEMU BIOS, `-vga std`, 256 MB: GRUB ha scelto **800x600x24**, non 1280x800. Il desktop parte (`framebuffer VBE con desktop`). Screenshot: `design/screens/x86-boot-desktop-800x600.png`, log seriale: `design/screens/x86-boot-serial.log`.
- Senza disco collegato il kernel usa i dati incorporati (ATA settore 0 non letto).
- **Non verificato:** 1920x1080 e 3840x2160. Con `gfxmode` a 1920x1080 e 3840x2160 (ISO di test, non committata) GRUB resta a 800x600. Il desktop non cambia risoluzione: la richiesta da GRUB non arriva. Da indagare: VBE in QEMU con 64 MB di VRAM, e perché la prova precedente diceva 1280x800.
- **Non provato:** app nuove (Monitor, Registri, Dischi, ecc.) e UEFI in questa sessione: gli screenshot mostrano solo il desktop.

## Avvio verificato

GRUB porta nel suo nucleo la chiave pubblica (`grub-mkrescue -k`) e controlla la firma di ogni file che legge: `grub.cfg`, loader, kernel, moduli. Moduli e font stanno solo nel nucleo, quindi dal disco non si carica nulla senza firma. Un kernel alterato si ferma con `error: bad signature`.

- Chiave vera: `GNUPGHOME=... HAIKU_BOOT_KEY=<id> bash scripts/mkiso.sh`. Senza, `mkiso.sh` crea una chiave di prova in `build/gnupg`.
- Prova: `bash scripts/test-verified-boot.sh` (BIOS, UEFI, kernel alterato rifiutato).
- Secure Boot: GRUB stesso è firmato con la chiave del progetto, vedi [secure-boot.md](secure-boot.md). Prova: `bash scripts/test-secure-boot.sh`.
- Manca: il disco BIOS (`build.sh`) non ha controllo.
