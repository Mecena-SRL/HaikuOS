# Grafo del progetto (Graphify)

Mappa viva di moduli e dipendenze. Va aggiornata ad ogni PR.

## Moduli

| Modulo | Tipo | Dipende da | Ruolo |
|---|---|---|---|
| `x86/kernel32/` | OS, x86 32 bit (i686) | font di `x86/kernel` | kernel i686 `no_std`, passo 1: avviato dal loader sulle CPU senza long mode ma con PAE+NX+SSE2; paging PAE con W^X e pagina 0 assente, seriale, scritta sul framebuffer; prova `x86/scripts/test-i686.sh`. Sostituisce `kernel/` (rimosso in #532) |
| `caps/` | host, no_std | - | promesse per processo a bit, solo restringibili (kernel-study riga 15), test inline |
| `sched/` | host, no_std | - | quote fisse per CPU, round robin, interi (kernel-study riga 16), test inline |
| `setup/` | OS, `no_std` | - | logica primo avvio |
| `sysapps/` | OS, `no_std` | - | browser ed editor di script |
| `sim/` | host | - | simulatore monolite, agente, filtro messaggi |
| `ps2/` | `no_std` lib, test host | - | decoder PS/2 puro, `ByteSource` + `pump`, replay host |
| `trace/` | `no_std` lib | - | buffer circolare fisso per tracce |
| `discovery/` | `no_std` lib | - | FDT compatible e RSDP ACPI, senza I/O |
| `gba/` | OS, Game Boy Advance | gui | ROM GBA: intestazione valida per la console vera, stack in EWRAM, WAITCNT 0x4317 |
| `x86/` | OS, x86-64 | mk, sched, caps | ISO con GRUB firmato (Secure Boot + GPG, `docs/secure-boot.md`), loader Multiboot2 (CPUID, framebuffer 15/16/24/32 bit), kernel `no_std` (W^X, SMEP/SMAP/UMIP, 0..4 GB in identità, `blkdev::reach` per le BAR), test QEMU |
| `arm64/uefi/` | OS, ARM64 UEFI | - | app UEFI (`BOOTAA64.EFI`), GOP, stampa su ConOut, test QEMU_EFI + ramfb |
| `arm64/` | OS, ARM64 | mk, sched, caps | kernel `no_std` su QEMU virt: da EL2 o EL1, seriale PL011, timer virtuale (PPI 27), MMU identità con W^X, PSCI `hvc`/`smc` |
| `gui/` | host | - | desktop e window manager |
| `memcore/` | host, no_std | - | buddy su bitmap, pool a slot fissi, W^X (kernel-study righe 12-14), test inline |
| `office/src/ods.rs` | host, no_std | formats | ODS in sola lettura, test inline |
| `sim/` (formati) | - | - | rimossi: duplicavano `office/` |
| `office/src/snappy.rs` | host, no_std | - | Snappy a blocchi, test inline |
| `office/src/pages.rs` | host, no_std | snappy, zip | testo Pages da IWA, **da verificare** |
| `devtools/` | host, std | - | manifest, ordine di build, build runner, package manager, nucleo IDE, progetto, SHA-256, CLI `hdev` |
| `tools/recompiler/` | host, std | serde_json | ricompilatore C -> Rust via LLM, verifica con `cargo test`; vedi `docs/recompiler.md` |
| `kintsugi/` | host + kernel, `no_std` + alloc | - | file system CoW con Merkle, RAID, tiering, cifratura per volume e cassaforti per cartelle e file (`docs/kintsugi.md`) |
| `cushion/` | OS, `no_std` | mk | cuscinetto del processo: syscall Linux x86-64/AArch64 → azioni HaikuOS, rifiuto di base; usato dalla trappola #UD di `x86/` per i processi Linux (`docs/process-cushion.md`) |
| `games/gwent/` | `no_std` core + host std | gui | Gwent a console: regole, mazzi, IA, render 1920×1080 e 800×480, test inline |

## Stato

- `x86/`: CPU (long mode o PAE+NX, SSE2) e framebuffer generico (#204 unita). 16 bit non verificato in QEMU.
- `arm64/`: avvio EL1, seriale PL011 (#205 unita). Timer generico (polling), MMU identità (#206 unita). GICv2 e interrupt UART per la tastiera (#207 unita). `arm64/uefi/`: app UEFI verificata in QEMU: questa PR. Timer con interrupt (PPI 30) (#209 unita). GOP (#210 unita). `arm64/uefi/src/gfx.rs`: formato pixel generico (RGB8, BGR8, maschere 16/24/32 bit), desktop con etichette (font da `gba/src/font.rs`, #212 unita). `input.rs`: tastiera UEFI, launcher (#213 unita). `calc.rs`: calcolatrice (#214 unita). `term.rs`: terminale a riga (#215 unita). `rtc.rs`: orologio PL031 (#216 unita). Temi e app SET (#217 unita). `docs.rs` e `editor.rs`: testi incorporati, editor; FILE, READ, DOC, EDIT, WEB: questa PR. `fs.rs`: file system UEFI (FAT sulla ESP), FILE/READ/EDIT con salvataggio: questa PR. `net.rs`: scheda di rete SNP del firmware (MAC, collegamento), WEB mostra lo stato: questa PR. `tcp.rs`: stack minimo ARP, IPv4, TCP client, HTTP/1.0 GET; WEB con `G`: questa PR. Non ancora: DNS, HTTPS, hardware reale.
- `devtools/`: manifest, ordine di build, verifica SHA-256 (#158 unita).
- Build runner: `build.rs` + `hdev` (#162 unita).
- Package manager: `pm.rs` (indice, risoluzione, installazione atomica; questa PR).
- IDE: nucleo `ide.rs` (buffer con annulla) e `project.rs` (file e load/save; questa PR). GUI da fare: la finestra la fornisce il desktop.

## Suite office (`office/`, `no_std`, solo `core`)

| Modulo | Dipende da | Ruolo |
|---|---|---|
| `text.rs` | - | testo a dimensione fissa, formato `.txt` |
| `inflate.rs` | - | DEFLATE senza allocazioni |
| `zip.rs` | `inflate` | ZIP in lettura (stored, DEFLATE) e scrittura (stored) |
| `formats.rs` | `zip` | testo di docx e odt, scrittura docx e odt |
| `pdf.rs` | `inflate` | PDF in sola lettura (font semplici e Identity-H) |
| `sheet.rs` | `zip`, `formats` | fogli: CSV, xlsx, formule |
| `slides.rs` | `zip`, `formats` | presentazioni: formato nativo, lettura e scrittura pptx |

Stato: tappe 1-3 unite (#121, #171, #174). Scrittura pptx minima verificata con LibreOffice. Rinviato: `.pages`.

Verifica hardware del microkernel (9/12/2026): `docs/kernel-audit.md` §8, mappa dei driver in `docs/hardware-compatibility.md` §9.
- `desk/src/fs.rs`: albero di sistema come macOS (`KNOWN`: nome tecnico inglese, nome visibile tradotto, simbolo sulla cartella), vedi `docs/system-tree.md`.
- `setup/src/password.rs`: hash Argon2id (da `kintsugi::argon2`), PBKDF2 solo in lettura e rifatto al login (`server/src/users.rs`, `desk/src/lock.rs`); piano multi utente in `docs/users.md`.
- `accounts/`: utenti, gruppi e permessi di sistema (`users.rs`, `acl.rs`, da `server/`), salvati in `/Library/Accounts` dal kernel (`x86/kernel/src/desk.rs`); `server` li riesporta; la scrivania tiene la sessione (`Desk::acc`, `Desk::uid`). Prova: `x86/scripts/test-accounts.sh` con `qemu-ui.py`.
- Casa cifrata per utente: `kintsugi` (cassaforti a più posti: `rekey_vault`, `vault_slots`) ← `x86/kernel/src/kfs.rs::home` ← `Desk::home` (`HomeFn`, `HomeOp`, `Home` in `desk/src/app.rs`); chiave di recupero `accounts/src/recovery.rs`; documenti di Carta in `/Users/<nome>/Documents`.
- Conferma dell'amministratore: `accounts::Accounts::confirm_admin` (`CONFIRM_MS`) ← `Desk::open` per Server e Dischi (`Overlay::Admin`, `admin_ok`); F7 del kernel passa da `Desk::open`.
- `desk/`: identità Carta e luce (`docs/carta-e-luce.md`): `theme.rs` `Luce` (fase 1, #654); app per app come KDE e GNOME, prima File (#655, poi come Dolphin): menu nella finestra (☰), barra alta del sistema, `App::claims` (Ctrl e tasti F all'app, Super al sistema), `Fs::sorted_ex` per i file nascosti; File con pannelli Luoghi/Cartelle/Informazioni, schede e vista divisa a due percorsi, annulla e ripeti (`Op`), menu al rilascio; `Desk::tick` ridisegna solo la finestra che cambia. Concetti della scrivania (14/12/2026, §4): frecce + Conferma + Indietro ovunque, elenco dei verbi (fase 2: `desk/src/verbs.rs` ← `MenuItem::new`, usato da Cerca in `Desk::search_commands`) prima di Indice e Orizzonte a linguette (fase 3); Super al sistema, Ctrl e tasti F alle app, `Key::Print` = Cattura. Orizzonte (fase 3): `DockPos::Horizon` predefinito, `Desk::horizon_layout` → `DockItem::Sheet` (linguetta = finestra del tavolo) → `paint_horizon`, `dock_click`/`right_click` → `window_menu` con `menu_owner`. Indice: `Desk::indice_items` (categorie `INDICE`, `NEW_SHEETS`) → `search_results` quando si scrive → `hit_open` (anche per Cerca; `SearchHit::Place`/`Pane` → `settings::pane_names`). Tavoli: `space_names`/`space_name`/`rename_space`, `tables_text` ↔ `load_tables`/`take_tables_change` ↔ kernel `kfs::tables_read`/`tables_write` (`~/Library/Tables`). Finestra (fase 4): `ButtonStyle::Seal` → `Desk::seal`/`head_h`/`top_h` → `paint_window` (linguetta) + `paint_seal` (sigillo, ☰, `Painter::fold` con i pixel salvati da `grab`); `press` → `Drag::Seal` → `tick` (menu del foglio a 0,4 s) o `release` (chiude) → `closed` → `closed_rect`/`paint_closed`/`reopen_closed`; `theme.rs` `Luce::Sera`, `Theme::seal`, `Theme::head_h`. Menu del tasto destro (fase 5): `verbs::dir` → `MenuItem::dir` (posto fisso: 0 «Apri» in grassetto, 1-6 fila di segni, 7-8 in fondo); `event` (tasto destro giù) → `right_click` (`menu_row`) → `context_at` → `open_context` → `show_list` (dentro lo schermo); `menu_layout` (fila di segni `ROW` come Windows 11 + lista di parole, righe strette se basso) → `paint_menu`/`paper` (nome e tasto del segno al passaggio); `key_context` ← tasto Menu (`Key::Menu`, E0 5D), Maiusc+F10, Alt+Spazio, `App::anchor` (File); `terminate` (Termina), `system_screen` (Ctrl+Alt+Canc, `menu_veil`); File «Invia a…» (`Act::Send`). Aiuto (fase 5, `desk/src/desk/aiuto.rs`): `press`/`menu_key`/`hit_open` → `Desk::run` (eco, conti `used`) → `menu_action`; `tables_text`/`load_tables` ↔ `used_text`/`load_used` (righe `usato`) → `frequent` → `hamburger_items` (Frequenti, «Cerca un comando…» = Indice Comandi); `App::status` (File, Testo) → `foot_h` (contenuto più basso) → `paint_foot` (tasti `legend`, eco, stato); Maiusc+F1 → `ask` → `ask_press` → `explain` (`menu_rows`, `part_at`/`PARTS`, `context_at`) → `paint_help`. Fogli (fase 6, `desk/src/desk/fogli.rs`): `key`/`press`/`menu_action` → `touched` → `tick` → `save_due` → `autosave` ← `App::autosave` (Testo `Editor::save` con `office_store` per i `.txt` di Documenti, Documenti `Documents::save`) → `Win::doc`/`Win::file` (tavoli); `close` → `seal_on_close`, Ctrl+S → `seal_win` → `Fs::seal` (`Fs::seals`, 8 per file); glifo (`glyph_rect`) o «Informazioni» → `sheet_card` → `unseal_win` → `Fs::unseal` + `make_app`; `lock` e Spegni/Riavvia → `save_all`; kernel: `kfs::carta_name` accetta `.txt`, `load_docs` (Testo, esempio sostituito), cambio di persona toglie gli id da `Fs::len` all'avvio in su e rimette gli esempi. Intestazione: `paint_window` → `paint_head` (linguette da `members`, zona libera ← `App::head`, `Win::head` = `Head` Glyph/Tab/More/Verb) → `paint_tip`; `press` → `head_at` → `head_click` (`sheet_card`, `focus_id` → `to_front` → `take_place`, `stack_items`, `run`); `drag_to` → `join_target` (`Fogli::join`, `paint_join`) → `release` → `stack_join`; `close`/`terminate` → `unstack`, voce 29 → `separate`, voce 31 → `under` → `stack_join`, voci 53-68 → `focus_id`; `tables_text`/`load_tables`: fascicolo nel numero di «posato» (`min | stack << 1`); `explain`/`part_at` (PARTS «Fascicolo»). Forme (`docs/forme.md`): `config::Forma::scegli` ← `Desk::set_inputs` (`config::Ingressi`) / `Config::forma` (Impostazioni › Schermo e testo, voci 130-134) → `Desk::restyle` (`Theme::tocco`) → `fit_forma` (fogli a `work()`, cornice libera in `saved`) ← `open`, `zoom`, `toggle_full`; `press` (niente `Drag::Move`/`Resize` nelle forme fisse), `tile` (scrivania e tablet), `tables_text`/`load_tables` (cornice libera); tocco: `menu_layout` (righe 44), `horizon_h` (48), `horizon_layout` (telefono: solo fogli), `legend` (niente tasti), `draw_pointer` (niente freccia senza puntatore); `Ctx::forma` alle app. Pollice e pad: `pollice` (telefono a tocco) → `paint_head` (verbi in fondo) + `foot_h` = `status_h` + `thumb_h` → `press` (`head_at` in fondo); `event` (`lone`: Super da solo → `indice`, Alt da solo → `hamburger` ← anche il clic sul ☰); `legend` (tasti del pad con `Ingressi::pad`). Terminale: `Ingressi::celle` → `Forma::Terminale` + `Theme::celle` → `Desk::set_inputs` crea `Fonts::celle` (`celle::Celle`) → `draw_scene_in` (`Celle::clear`, `Painter::text_ex`/`Painter::cell` ← `draw_sym` con `GLIFI` → `Celle::text`, `Celle::settle`) → `Desk::celle` → `Celle::ansi`; `celle::tasti` → `Desk::event` (Ctrl+Spazio → `indice`, F10 → `hamburger`); `menu_layout` (righe di una cella, `menu_top` che scorre ← `menu_key`), `indice_rows` (due celle), `show_list` (senza puntatore la prima voce); `Desk::measure` ← `bar_hit`/`open_bar_menu`/`menu_rect`/`menu_rows`/`menu_hit`, dentro il disegno `bar_items`/`gbar`/`status_rects`/`menu_layout` col pittore.
