# Avvio, live USB, installazione e multi-boot

> Stato: piano + primi file. **Nessuna prova di avvio è stata eseguita** (nel container non ci sono QEMU, GRUB né xorriso). Tutto ciò che non è letto o provato è **da verificare**.

## 1. Cosa chiede Ivan

1. **Live da USB:** provare HaikuOS da chiavetta senza installarlo, come le distro Linux.
2. **Installer su disco:** installare HaikuOS su hard disk.
3. **Multi-boot:** un bootloader installato che permetta più sistemi operativi.
4. **Menu di avvio grafico.**

## 2. Decisioni (mie, per semplicità)

| Tema | Scelta | Perché |
|---|---|---|
| Firmware | UEFI prima, BIOS dopo | Indicato in `docs/architecture.md`; i PC moderni sono UEFI. |
| Bootloader di partenza | **GRUB** (già usato nella ISO) | Gestisce UEFI+BIOS, menu grafico, chainload di altri OS. Scriverne uno in Rust ora sarebbe mesi di lavoro. |
| Bootloader finale | Loader Rust `no_std` (UEFI) | Direzione di `architecture.md`. Si sostituisce GRUB quando il loader è provato. Non prima. |
| Live | Il kernel gira in RAM (GRUB carica tutto in memoria) | Già così nella ISO. Persistenza: fase successiva. |
| Installer | Script da Linux (`x86/scripts/install-disk.sh`) | Installer dentro l'OS richiede prima un FS scrivibile (vedi `docs/filesystem-roadmap.md`). |

## 3. Cosa c'è già nel repo

- `x86/scripts/mkiso.sh`: ISO ibrida con GRUB (BIOS+UEFI). Si scrive su USB con `x86/scripts/install-usb.sh` (`dd`). **Quindi il live USB esiste già** (da verificare su hardware).
- `x86/scripts/grub.cfg`: menu con una sola voce.
- `sim/src/install.rs`: simulazione host dell'installazione atomica (verifica, poi attivazione, rollback). Non tocca il disco.

## 4. Passi

| # | Passo | Stato |
|---|---|---|
| 1 | Menu grafico con più voci in `grub.cfg` | fatto (da verificare) |
| 2 | Voce "avvia altro sistema" (chainload) per multi-boot | fatto (da verificare) |
| 3 | Installer da Linux: GPT + partizione EFI + GRUB, con anteprima e conferma | fatto (da verificare) |
| 4 | Tema grafico GRUB (sfondo, logo) | da fare |
| 5 | Persistenza live (partizione dati su chiavetta) | da fare |
| 6 | Installer dentro HaikuOS (menu "Installa") | da fare, dopo FS scrivibile |
| 7 | Loader UEFI in Rust `no_std` (sostituisce GRUB) | da fare |

## 5. Rischi

- **Installer = cancellazione di dati.** Serve un nome di dispositivo esplicito, conferma digitata, rifiuto di dischi montati o del disco di avvio.
- **Multi-boot Windows:** richiede che Windows sia installato in UEFI con ESP separata. Non testato.
- **Secure Boot:** va disattivato (come già scritto per Mac in `docs/hardware-compatibility.md`).

## 6. Come provare (quando QEMU è disponibile)

```sh
./x86/scripts/mkiso.sh                 # ISO con menu nuovo
qemu-system-x86_64 -cdrom x86/build/haikuos.iso -m 512M -vga std            # BIOS
./x86/scripts/install-disk.sh /dev/null # anteprima, non scrive nulla
```
