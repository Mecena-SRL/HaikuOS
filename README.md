# HaikuOS

Codice del sistema. Documentazione: [docs/architecture.md](docs/architecture.md), stato: [docs/status.md](docs/status.md).

## Struttura

- `x86/`: kernel x86-64 (`x86/kernel`), loader Multiboot2 e script di avvio e prova in QEMU.
- `arm64/`: kernel ARM64 (dal device tree: QEMU virt, Versal), caricatore UEFI (`arm64/avvio`) e avvio UEFI (`arm64/uefi`).
- `armv7/`: kernel ARMv7 a 32 bit (QEMU virt e Nexus 7 2013; obiettivo anche altri Android vecchi), `docs/armv7.md`, `docs/nexus7.md`.
- `gba/`: Game Boy Advance.
- `mk/`: monolite, quote, canale dei microkernel, app isolate. `sched/`: core e domini.
- `desk/`: scrivania (compositore, dock, finestre, app). Vedi [docs/desk.md](docs/desk.md).
- `setup/`: primo avvio (nome host, lingua, utente, hash password), testabile sull'host.

## Comandi

```sh
cargo test                       # logica sull'host
x86/scripts/build.sh             # kernel x86-64 e immagine disco
x86/scripts/test-qemu.sh         # avvio in QEMU con controllo del seriale
x86/scripts/mkiso.sh             # ISO avviabile (BIOS e UEFI): x86/build/haikuos.iso
armv7/scripts/test-qemu.sh       # kernel ARMv7 32 bit in QEMU virt
arm64/scripts/test-qemu.sh       # kernel ARM64 in QEMU virt
sh tools/build-pkgs.sh gba <dir>...   # pacchetti (haiku.toml) con hdev
```

Requisiti: Rust con rustup e il target `aarch64-unknown-none` (per x86 il resto si scarica da sé), `nasm`, `qemu-system-x86`, `qemu-system-arm`, per la ISO `grub-mkrescue` (con `xorriso`, `mtools`, `grub-efi-amd64-bin`).

## Note

- La password non viene mai salvata in chiaro: solo PBKDF2-HMAC-SHA256 (600.000 iterazioni) con sale da RDRAND.
- Tutto ciò che non è provato su hardware vero è **da verificare** (vedi [docs/hardware-compatibility.md](docs/hardware-compatibility.md)).

## Licenza

A scelta tra [MIT](LICENSE-MIT) e [Apache 2.0](LICENSE-APACHE). Firmware di terze parti (es. NVIDIA) restano con la loro licenza, non modificati, con la licenza accanto.
