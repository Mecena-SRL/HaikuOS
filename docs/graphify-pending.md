# Da aggiornare in Graphify

Graphify non è disponibile nell'ambiente di lavoro: questo file raccoglie ciò che va riportato quando è accessibile.

- PR #222: `docs/hardware-compatibility.md` (piano per classe hardware).
- PR #223: `x86/kernel/src/pci.rs` (enumerazione PCI bus 0).
- Ramo corrente: `x86/kernel/src/ahci.rs` (rilevamento porte AHCI, solo lettura registri), `scripts/test-qemu.sh` (disco SATA di prova in QEMU).
- Ramo corrente: `x86/kernel/src/fb.rs` (limite 4K, riempimento a span), `x86/scripts/grub.cfg` (ordine modi 4K, 1080p).
- Ramo corrente: `gui/src/genicon.rs` (icone generative, cartella L0-L2, cache), `docs/vector-generative.md`, `gui/examples/gen_icon.rs`, `design/screens/gen_folder_*.png`.
- Ramo corrente: `games/gwent/` (nuovo crate, regole Gwent, render, host).
- Ramo claude/project-thread-ajuclw: `x86/scripts/mkiso.sh` (controllo grub-efi e avvio UEFI nella ISO), `docs/iso.md` (UTM).
- Ramo claude/project-thread-g7g68b: `debpkg/` (lettore .deb ar+tar), `docs/compat-layer.md`.
- Ramo claude/project-thread-fgqko7: `kintsugi/src/fs.rs` (cassaforti: `seal`, `unlock`, `lock`, chiave `K_VAULT`), `kintsugi/tests/vault.rs`, `docs/kintsugi.md` §10.
- Ramo claude/project-thread-5a9c7t: `desk/src/fs.rs` (`KNOWN`, `known`, `label`, `glyph`, `hidden`), `desk/src/apps/files.rs` (nomi tradotti, simboli), `docs/system-tree.md`.
- Ramo claude/project-thread-9eixqx: `setup/src/password.rs` (Argon2id, `Alg`, `outdated`), `setup` → `kintsugi`, `docs/users.md`.
- Ramo claude/project-thread-9eixqx (passo 2 utenti): `accounts/` (nuovo crate, `users.rs`, `acl.rs`), `desk/src/lock.rs` tolto, `desk/src/desk.rs` (`acc`, `uid`, `split_users`), `x86/kernel/src/desk.rs` (`/Library/Accounts`), `x86/scripts/qemu-ui.py`, `x86/scripts/test-accounts.sh`.
- Casa cifrata (passo 3 utenti): `accounts/src/recovery.rs`, `kintsugi/src/fs.rs` (`vroot`, `vault_slots`, `rekey_vault`), `desk/src/app.rs` (`HomeFn`), `desk/src/desk.rs` (`home`, `reset_pw`, `recovery`, `enter`), `x86/kernel/src/kfs.rs` (`home`, `home_create`, `recovery`, `carta_dir`), `x86/kernel/src/desk.rs` (`load_docs`).
- Conferma amministratore (passo 4 utenti): `accounts/src/users.rs` (`confirm_admin`, `CONFIRM_MS`), `desk/src/desk.rs` (`Overlay::Admin`, `admin_ok`, `admin_key`, `paint_admin`), `x86/kernel/src/desk.rs` (F7).
- Avvio verificato: `x86/scripts/mkiso.sh` (firma GPG, `grub-mkrescue -k`, moduli nel nucleo), `x86/scripts/grub.cfg` (seriale), `x86/scripts/test-verified-boot.sh`, `docs/iso.md`.
- Spegnimento ACPI: `x86/kernel/src/acpi.rs` (`table`, `poweroff`, `reboot`; `iommu.rs` usa `acpi::table`), `desk/src/desk.rs` (`power`, voci 4/5 del menu), feature `prova-spegni`, `x86/scripts/test-poweroff.sh`.
- RSDP da UEFI: `x86/boot/loader.asm` (tag Multiboot2 14/15 → 0x640 'RSDP', copia a 0x648), `x86/kernel/src/acpi.rs` (`table`).
- Lingue: `desk/src/lang.rs` (`Lang`, `set`, `get`, `tr`, tabella `EN`), `tr` in `MenuItem::new`, `AppKind::name`, `app_menus`, `settings.rs` (riga Lingua, id 94/95), `HAIKU_LANG=en` in `desk/examples/preview.rs`.
- Tasti alle app isolate: `mk/src/sandbox.rs` (`Call::Input`, `Reply::Key`, trait `Keys`, `input_with`), `mk/src/userland.rs` (`KeyQueue`, `Monolith::keys`), `mk/tests/app_input.rs`.
- App isolata nella scrivania: `apps/punto/` (ELF in `apps/bin/punto-*.elf`), `desk/src/apps/iso.rs` (`Iso`, `Hooks`, `set_hooks`), `AppKind::Isolata`, `x86/kernel/src/user.rs` (`iso_frame`, `iso_key`, slot 3), `x86/kernel/src/desk.rs` (ganci), `mk/src/sandbox.rs` (`KEY_UP..KEY_RIGHT`).
- Chiusura e Idle delle app isolate: `desk/src/apps/iso.rs` (`Hooks::close`, `Drop`), `x86/kernel/src/user.rs` (`iso_close`, `Idle` → `SLICE_LEFT = 1` in `user_call`), `apps/punto` (chiama `Idle`).
- App in background: `caps/src/lib.rs` (`Caps::BACKGROUND`), `mk/src/sandbox.rs` (`Slot::bg`, `set_background`, `may_run`), `mk/tests/app_background.rs`, `docs/app-sandbox.md` §5b.
- App più grandi: `mk/src/userland.rs` (`CODE_PAGES`, `DATA_PAGES`, `zone`, `Space::bytes` su più pagine, `load_elf`), `x86/kernel/src/paging.rs` e `arm64/src/mmu.rs` (`app_space` con più pagine di codice), indirizzi dati 0x...4000 in `x86/kernel/src/user.rs` e `arm64/src/user.rs`, `apps/*/app.ld`.
- Finestre isolate 160x240 e più programmi: `mk/src/userland.rs` (`WIN_W`/`WIN_H`, `CIAO_W`/`CIAO_H`), `desk/src/apps/iso.rs` (`PROGS`, `Prog`, `Iso::new(prog)`), `x86/kernel/src/user.rs` (`ISO_PROGS`, ganci con `prog`).
- Calcolatrice isolata: `apps/calc/` (ELF `apps/bin/calc-*.elf`, `app.ld` con PHDRS), `desk/src/apps/iso.rs` (`Prog::kind`, clic `KEY_CLICK`, `ready()`), `desk/src/desk.rs` (`make_app`: Calcolatrice isolata), `desk/src/input.rs` (tastierino numerico), `mk/src/sandbox.rs` (`KEY_CLICK`), `x86/kernel/src/user.rs` (`ISO_PROGS` slot 2).
- Permessi per app: `elfload` (`caps_note`, `NOTE_CAPS`), `apps/*/app.ld` (`.note.haiku`, PT_NOTE), `caps` (`FREE`, `from_bits`), `desk/src/perms.rs` (`check`, `set`, `/Library/Permissions`), `desk/src/apps/iso.rs` (richiesta Consenti/Non consentire, `Hooks::wants`), `x86/kernel/src/user.rs` (`iso_wants`, revoca in `iso_frame`), `x86/kernel/src/desk.rs` (carica/salva `PERMS`).
- Background e Privacy: `desk/src/app.rs` (`App::background`), `desk/src/desk.rs` (ridotta = background), `desk/src/apps/iso.rs` (`wants`, `bg`), `desk/src/apps/settings.rs` (`Pane::Privacy`, id 200+), `x86/kernel/src/user.rs` (`iso_frame` con `set_background`).
- Lingue: `desk/src/paint.rs` (`text_ex`/`text_w_ex`/`text_fit` traducono con `lang::tr` il testo `Face::Ui`), `desk/src/lang.rs` (~440 voci EN, `load`, `take_change`), `x86/kernel/src/desk.rs` (`/Library/Language`).
- ASLR e CFI: `apps/app.ld` + `apps/build.rs` (comuni, PIE), `apps/build.sh` (flag CFI), `elfload` (`Image::pie`, `relocs`), `mk/src/userland.rs` (`load_elf` con rilocazioni), `x86/kernel/src/paging.rs` (`aslr_base`, `app_space` con base), `x86/kernel/src/user.rs` (`BASES`, `load_at`), `arm64/src/mmu.rs` (`aslr_base`, `cfi_init`, bit GP), `arm64/src/user.rs` (`cfi_selftest`, `app_pac`, `app_bti`).
- Wi-Fi comune: `wifi/src/mac.rs` (`parse_bss`, `Scan`, `probe_request`, `auth`, `assoc_request`, `deauth`, `Link` aperta/WPA2/WPA3 sopra `wpa::Supplicant` e `sae::Sae`), `wifi/tests/mac.rs` (AP simulato).
- Wi-Fi AR9271: `wifi/src/htc.rs` (`USB_IDS`, `firmware_steps`, `Htc` avvio servizi, `Wmi` letture/scritture registri, flussi USB TX/RX), `wifi/tests/htc.rs` (firmware simulato).
- Driver AR9271: `x86/kernel/src/ar9271.rs` (`init` da `drivers.rs` prima della rete USB, `attach`, `endpoints`, `start` firmware+HTC, `fw_version` WMI), `x86/kernel/src/xhci.rs` (`wait` pubblico, `ctrl_buf_mut`, interrupt OUT), `x86/kernel/src/fwbox.rs` (sempre compilato, cartella per driver: `nvidia/`, `ath9k_htc/`).
- Bluetooth: `bt/src/lib.rs` (`command`, `event`, `le_reports`, `name`, `inquiry`, `le_scan_*`, `Init`), `bt/tests/hci.rs` (controller simulato), `x86/kernel/src/btusb.rs` (`event_pipe`, `start`, `init` da `drivers.rs`), `x86/kernel/src/xhci.rs` (`Hc::find`, usato anche da `ar9271.rs` e `usbnet.rs`).
- Firmware AR9271: `firmware/ath9k_htc/` (htc_9271-1.4.0.fw dal pacchetto Debian firmware-ath9k-htc, SOURCE.md, licenza), `x86/kernel/src/fwbox.rs` (voce in elenco, licenza per cartella), `x86/scripts/mkiso.sh` (modulo nvfw sempre con ath9k_htc).
- GPU NVIDIA GR: `x86/kernel/src/nvgpu/gr.rs` (`av`, `aiv`, `methods`, `load`, `summary`; solo nv-ce), `nvgpu/acr.rs` (`get` visibile al modulo).
- Radio AR9271 (1): `wifi/src/ar9271.rs` (`Regs`, `revision`, `power_on`, `eeprom`, `init` → `Info` MAC/dominio; da Linux ath9k ISC), `wifi/tests/ar9271.rs` (chip simulato), `x86/kernel/src/ar9271.rs` (`Regs` via WMI, `call`).
