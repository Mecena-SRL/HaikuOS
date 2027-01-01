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
Voci: **HaikuOS**, **HaikuOS (grafica di base)** (niente driver delle schede vere, solo lo schermo acceso dal firmware: per quando una scheda dà problemi), **Windows** (chainload `bootmgfw.efi`), **Altro disco (BIOS)**, **Riavvia**, **Spegni**.

![menu](screenshots/boot-menu.png)

Limite: dalla ISO firmata GRUB rifiuta i file senza la firma HaikuOS, quindi Windows e Altro disco funzionano solo dal disco installato (lì la verifica è spenta). Da provare con un Windows vero.

## 4. Installazione su disco (`x86/scripts/install-disk.sh`)

- Senza `--yes` mostra solo l'anteprima. Con `--yes` chiede di digitare il nome del disco.
- Rifiuta il disco di sistema e ciò che non è un disco intero.
- Scrive: GPT, partizione 1 EFI da 256 MiB, `EFI/BOOT/BOOTX64.EFI`, loader, kernel x86-64 e i686, tema, `grub.cfg`.
- Prova: `x86/scripts/test-install-disk.sh` (disco finto, poi avvio UEFI in QEMU fino a `HaikuOS 0.1`).
- UEFI; BIOS: vedi §6 (installer grafico).

## 5. Passi

| # | Passo | Stato |
|---|---|---|
| 1 | Menu grafico con tema e più voci | fatto, provato in QEMU |
| 2 | Installer su disco da Linux | fatto, provato in QEMU |
| 3 | Installer grafico dentro HaikuOS (dalla chiavetta live) | fatto, provato in QEMU: vedi §6 |
| 4 | Persistenza live (partizione dati su chiavetta) | da fare |
| 5 | Installazione su disco in BIOS e con Secure Boot | da fare |
| 6 | Loader UEFI in Rust `no_std` al posto di GRUB | da fare |

## 6. Installer grafico «Installa HaikuOS»

Scelta di Ivan (12/12/2026): installer **dentro HaikuOS**, come Ubuntu, non un programma esterno.

![installer](screenshots/installer.png)

- **Quando:** all'avvio dalla chiavetta live si apre da solo; «Prova HaikuOS» porta alla scrivania, **F8** lo riapre.
- **Recupera i file:** se sul computer c'è già HaikuOS, la prima schermata offre anche di mostrarne i file, in sola lettura ([kintsugi.md](kintsugi.md)).
- **Passi:** Benvenuto → Disco (esclusi quelli in uso o sotto 2 GB) → Schema (sotto) → Conferma (pulsante rosso «Cancella e installa») → avanzamento → Riavvia.
- **Schema (`install::Mode`):** *Automatico* (consigliato): EFI + slot A/B + Kintsugi, aggiornamenti con ritorno indietro. *Partizione unica*: EFI con tutto il sistema + Kintsugi, niente `grubenv` né slot (l'aggiornamento atomico non si attiva). *Accanto ad altri sistemi*: stesso schema dell'Automatico (slot A/B trovati da GRUB per etichetta) ma solo nel più grande spazio libero (≥1,5 GB), tabella esistente intatta; limite: la nostra EFI è separata, quindi dal firmware va scelta nel menu d'avvio (nessuna voce NVRAM scritta). *Manuale*: istruzioni per Dischi (F7) e poi «Accanto». Il sistema deve entrare al 90% dello slot (o della EFI): se no errore prima di scrivere. Passo «Tu» (lingua e primo utente: nome, password due volte, min. 4 caratteri): l'installer scrive nel pool `/Library/Accounts` (Argon2id, amministratore) e `/Library/Language`; la casa cifrata e la chiave di recupero nascono al primo accesso (docs/users.md). Prova: `utente_e_lingua_nel_pool`, `partizione_unica_e_accanto` (anche reinstallazione sul vecchio schema).
- **Cosa scrive (Automatico):** GPT nuova, EFI FAT32 da 256 MiB con GRUB, loader, kernel e tema, pool Kintsugi sul resto. Al riavvio il pool viene montato come disco di sistema.
- **Da dove prende i file:** modulo GRUB `inst` (`/boot/inst.tgz` nella ISO, compresso, firmato come il resto). Il loader lo copia a 132 MB (info a 0x680). Dentro non c'è `nvfw.tar`: i firmware sono già in memoria col loro modulo, e l'installer scrive quelli. Il disco installato non ha `inst.tgz`, quindi lì l'installer non compare.
- **Live = niente scritto:** con `inst` presente il kernel non monta né formatta pool, non salva impostazioni né profilo (`mem::live`). I settori fissi di `storage.rs` si scrivono solo sul disco di `mkimage.py`: mai su quello di qualcun altro, né su un HaikuOS installato.
- **Codice:** `apps/disks/src/install.rs` (motore), `fat32.rs` (`write_files`), `wizard.rs` (schermate), `x86/kernel/src/installmode.rs`.
- **Prove:** `cargo test` in `apps/disks` (installazione + `fsck.fat`, flusso dei passi) e `x86/scripts/test-installer.sh` (dalla ISO in QEMU su disco vuoto, poi avvio UEFI e BIOS dal disco; un disco altrui deve restare intatto).
- **Non provato:** PC vero, chiavetta USB vera, dischi NVMe/AHCI veri, Secure Boot sul disco installato.
- **Prova QEMU** (`test-installer.sh`): Schema (consigliato già scelto, frecce su/giù), Tu (nome e password digitati), installazione, avvio UEFI dal disco con utente letto da /Library/Accounts.
- **Avvio BIOS e UEFI:** disco intero = GPT con «BIOS boot» 8 MiB al settore 2048 (EF02), EFI, slot, Kintsugi. `mkiso.sh` crea il nucleo GRUB i386-pc (stessa chiave nel nucleo, cerca la EFI per etichetta HAIKUOS) e `scripts/biosboot.py` prepara `BIOS/mbr.bin` (440 byte) e `BIOS/core.bin` (con la lista dei settori, come grub-bios-setup, che qui non gira); l'installer li scrive (`install::bios_boot`), la tabella protettiva del MBR resta. «Accanto» è solo UEFI. Prova SeaBIOS in `test-installer.sh`. Da verificare su PC BIOS vero.
- **Secure Boot sul disco installato:** fatto e provato in QEMU, vedi secure-boot.md.
- **Icona:** dalla chiavetta live il lanciatore ha «Installa HaikuOS» (`AppKind::Setup`, `Desk::set_live`; lo apre il kernel come Dischi).
- **Prossimi:** ridimensionare ext4 da «Accanto», slot A/B anche accanto (grub.cfg per etichetta), cifratura del volume Dati, 

## 7. Ridurre Windows (NTFS) per fare posto

Ivan (21/12/2026): l'installer deve poter ridimensionare gli altri sistemi. `apps/disks/src/ntfs.rs`:

- **Cosa fa:** legge `$MFT` → `$Bitmap` e trova l'ultimo cluster usato (senza l'ultimo del volume, che ospita la copia del settore di avvio). Si può ridurre solo fin lì: **nessun file viene spostato** (a differenza di `ntfsresize`). Per ridurre: segna usato l'ultimo cluster nuovo nella bitmap, segna il volume sporco (in `$MFT` e `$MFTMirr`: Windows rifà `chkdsk` al prossimo avvio, come con ntfsresize), poi scrive il settore di avvio nuovo e la sua copia in fondo; la partizione la riduce `ops` dopo.
- **Rifiuta** se il volume è già sporco o il `$LogFile` non è pulito (Windows non spento del tutto: Avvio rapido, ibernazione). L'ibernazione non si riconosce a coppie: l'utente deve spegnere Windows con Maiusc+Arresta.
- **Limite:** se in fondo c'è un file (o `$MFTMirr` a metà volume, come fa `mkntfs`; Windows recente lo tiene vicino all'inizio, da verificare) lo spazio liberabile è poco: allora serve Gestione disco di Windows (Riduci volume), che sposta i file.
- **Prova:** `apps/disks/tests/ntfs.rs` con gli strumenti ufficiali: `ntfsresize -i` e `ntfsfix -n` sul volume ridotto, `ntfscat` per i file identici. Non provato su un disco Windows vero.
- **Nell'installer:** «Accanto ad altri sistemi» senza spazio libero sceglie da solo (`install::shrink_plan`) il volume NTFS o ext4 da cui si può togliere di più (≥ 1,5 GB) e lo riduce. Nella conferma un **cursore** (− / +, frecce sinistra e destra) sceglie quanto prendere: parte dal massimo (al massimo 64 GiB), passi di 1 GiB (8 GiB sopra i 32 GiB liberabili). Avvisa di spegnere Windows con Maiusc+Arresta (o Linux del tutto).

## 8. Ridurre Linux (ext4)

`apps/disks/src/ext4.rs`, come `resize2fs` ma **senza spostare file**: si tolgono solo gruppi di blocchi in coda con soli metadati (bitmap uguale all'attesa, nessun inode).

- **Fa:** superblocco (blocchi, inode, liberi, `s_reserved_gdt_blocks`) e le sue copie; GDT senza i gruppi tolti; inode 7 (blocchi GDT riservati) rifatto; con `flex_bg` i metadati dei gruppi tolti che stanno nella parte tenuta tornano liberi (bitmap, conteggi, checksum `metadata_csum`/`gdt_csum`); l'ultimo gruppo tenuto ha la bitmap scritta. Il volume resta «da controllare» (`e2fsck` lo ripassa al prossimo avvio di Linux).
- **Registro (journal):** `mke2fs` lo mette a metà volume, quindi di solito sta in mezzo. Se sta tutto nella parte tolta (e è vuoto) si **toglie il registro** (`tune2fs -O ^has_journal`): da Linux si rimette con `tune2fs -j`. Se è a cavallo del taglio ci si ferma prima.
- **Rifiuta** (nel dubbio): funzioni non note, `meta_bg`, `bigalloc`, `sparse_super2`, `needs_recovery`, orfani, stato non pulito, registro non a estensioni (ext3) o non vuoto, volume più pieno di quanto si chiede. L'«occupato» arriva fin dopo l'ultimo gruppo con dati: se i dati stanno sparsi serve `resize2fs` o GParted.
- **Prove:** `apps/disks/tests/ext4.rs` con gli strumenti ufficiali: `mke2fs` (4 KiB e 1 KiB, 64bit, senza `metadata_csum`, senza `flex_bg`, ext2, 40 GiB con GDT su più blocchi, dati su tanti gruppi), `e2fsck -fn` pulito e file identici con `debugfs`; più l'installer su un disco con una partizione Linux. Non provato su un disco Linux vero.
