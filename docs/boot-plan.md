# Avvio, menu grafico, installazione e multi-boot

> Stato al 12/12/2026. Provato in QEMU (BIOS e UEFI OVMF). **Mai provato su PC vero.**

## 1. Cosa chiede Ivan

1. Menu di avvio bello e utile (grafico).
2. Installer grafico stile Ubuntu/Windows.
3. Multi-boot: più sistemi dallo stesso menu.
4. Live da USB (già fatto: ISO ibrida + `x86/scripts/install-usb.sh`).

## 2. Decisioni

| Tema | Scelta | Perché |
|---|---|---|
| Bootloader | **GRUB**, con avvio verificato (firma GPG) e Secure Boot (`docs/secure-boot.md`) | UEFI+BIOS, menu grafico, chainload. Un loader Rust `no_std` lo sostituirà solo quando sarà provato. |
| Tema | `x86/scripts/theme/theme.txt` + immagini da `mkbg.py` + caratteri DejaVu da `grub-mkfont` | Niente binari nel repo: 26 KB generati a ogni `mkiso.sh`. I file del tema sono firmati come il resto. |
| Installazione su disco | GPT + partizione EFI FAT32; GRUB da `grub-mkimage`, file copiati con mtools | Niente `mount` e niente `grub-install`, che dipendono dal sistema ospite. |

## 3. Menu di avvio (`x86/scripts/grub.cfg`)

Sfondo a sfumatura, titolo, voce scelta evidenziata, conto alla rovescia (5 s), aiuto sui tasti.
Voci: **HaikuOS**, **Windows** (chainload `bootmgfw.efi`), **Altro disco (BIOS)**, **Riavvia**, **Spegni**.

![menu](screenshots/boot-menu.png)

Limite: dalla ISO firmata GRUB rifiuta i file senza la firma HaikuOS, quindi Windows e Altro disco funzionano solo dal disco installato (lì la verifica è spenta). Da provare con un Windows vero.

## 4. Installazione su disco (`x86/scripts/install-disk.sh`)

- Senza `--yes` mostra solo l'anteprima. Con `--yes` chiede di digitare il nome del disco.
- Rifiuta il disco di sistema e ciò che non è un disco intero.
- Scrive: GPT, partizione 1 EFI da 256 MiB, `EFI/BOOT/BOOTX64.EFI`, loader, kernel x86-64 e i686, tema, `grub.cfg`.
- Prova: `x86/scripts/test-install-disk.sh` (disco finto, poi avvio UEFI in QEMU fino a `HaikuOS 0.1`).
- Solo UEFI con Secure Boot spento. BIOS su disco: da fare.

## 5. Passi

| # | Passo | Stato |
|---|---|---|
| 1 | Menu grafico con tema e più voci | fatto, provato in QEMU |
| 2 | Installer su disco da Linux | fatto, provato in QEMU |
| 3 | Installer grafico dentro HaikuOS (dalla chiavetta live) | da fare: vedi §6 |
| 4 | Persistenza live (partizione dati su chiavetta) | da fare |
| 5 | Installazione su disco in BIOS e con Secure Boot | da fare |
| 6 | Loader UEFI in Rust `no_std` al posto di GRUB | da fare |

## 6. Installer grafico (prossimo)

App «Installa HaikuOS» nella scrivania della chiavetta live, come Ubuntu: lingua, disco (riusa `apps/disks/`), utente, riepilogo, barra di avanzamento.
I file da scrivere (GRUB EFI, loader, kernel, tema) arrivano come modulo GRUB in più, così il kernel non deve leggere la chiavetta.
