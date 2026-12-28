# Avvio di HaikuOS su x86-64 (QEMU)

Stato: schermo 1280x800 verificato in QEMU (screenshot `x86/build/screen.png`, non versionato); hardware reale: da verificare. Primo passo verificato in QEMU 8.2 (headless, seriale e VGA). Hardware reale e UEFI: **da verificare**.

## Cosa parte (verificato)

| Fase | Cosa fa | Verifica |
|---|---|---|
| MBR (`x86/boot/stage1.asm`) | Carica lo stage 2 da LBA 1 a 0x7E00 con BIOS int 13h | ok |
| Stage 2 (`x86/boot/stage2.asm`) | Imposta 1280x800x32 via porte VGA Bochs/QEMU (fallback VBE 640x480); attiva A20, legge il kernel a 0x10000, in modo protetto lo copia a 0x100000, attiva paging (identità 1 GB, pagine da 2 MB) e long mode, salta al kernel | ok |
| Kernel (`x86/kernel/`, Rust `no_std`) | Stack, azzeramento BSS, seriale COM1, VGA testo 80x25 | ok |
| Disco ATA | Legge il settore 0 (PIO, LBA28, canale primario master) e verifica la firma 0x55AA | ok |
| File system di prova `HAIKUFS1` | Legge il superblocco a LBA 221184, elenca i file, stampa `LEGGIMI.TXT` | ok |

Esito atteso sul seriale (usato dal test):

```
HaikuOS 0.1 - kernel x86-64 avviato in long mode
[ok] seriale COM1 e VGA attivi
[ok] disco ATA: settore 0 letto, firma 0x55AA presente
...
Benvenuto in HaikuOS. Questo file e' stato letto dal disco ATA.
[ok] file system HAIKUFS1 letto
Sistema fermo.
```

## Cosa NON c'è ancora

- **Utente amministratore, password, prima configurazione:** da fare. Serve prima un driver tastiera (PS/2) e uno storage per l'hash della password.
- **Interfaccia grafica:** da fare. Serve un framebuffer (VBE/GOP) invece del testo VGA.
- **File system vero:** `HAIKUFS1` è un formato di prova a tabella fissa. Un FS reale (es. FAT) viene dopo.
- **Memoria:** non c'è ancora la mappa di memoria BIOS (E820) né un allocatore. **Da verificare.**
- **UEFI e hardware reale:** non provati. **Da verificare.**
- **Interrupt e tastiera:** IDT ed eccezioni (`idt.rs`), APIC (`apic.rs`), tastiera e mouse PS/2 in polling (`input.rs`).

## Come si usa

Requisiti (Debian/Ubuntu):

```sh
apt-get install -y qemu-system-x86 nasm binutils python3
```

Comandi:

```sh
./x86/scripts/build.sh        # compila stage1, stage2, kernel e crea build/haikuos.img
./x86/scripts/test-qemu.sh    # avvio headless: controlla il seriale e salva build/screen.ppm
./x86/scripts/run-qemu.sh     # avvio con finestra e seriale nel terminale
```

## Layout del disco (`x86/scripts/mkimage.py`)

| LBA | Contenuto |
|---|---|
| 0 | stage 1 (firma 0x55AA) |
| 1-32 | stage 2 (16 KB) |
| 33 | dimensione del kernel (u32) |
| 34.. | kernel, binario piatto caricato a 0x100000 |
| 221184 | superblocco `HAIKUFS1` (fino a 108 MB per kernel e pacco dei file; immagine da 110 MB) |
| 221185.. | dati dei file |
| 222512.. | salvataggi (`x86/kernel/src/storage.rs`, 64 settori), poi il profilo a 222576; il kernel li scrive solo se trova `HAIKUFS1` |

## Note tecniche

- Il kernel è un binario piatto: nessun rilocamento, `relocation-model=static`, `panic=abort`, con SSE2 (bersaglio `x86_64-haikuos.json`, vedi [build-kernel.md](build-kernel.md)).
- Il kernel non usa `core::fmt` nel percorso di avvio: stampa con `puts` e `put_dec`. Così il codice di avvio resta piccolo e prevedibile.
- Lo stage 2 legge il kernel a blocchi da 32 KB in 0x10000 e copia ogni blocco sopra 1 MB con INT 15h/87h: il kernel (con il font TTF) supera 1 MB e non entra sotto 0xA0000.
