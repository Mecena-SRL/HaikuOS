# Aggiornamenti atomici da GitHub

Richiesta di Ivan (21/12/2026): da Impostazioni › Sistema il sistema si aggiorna dal repository
GitHub, in modo che un aggiornamento a metà non lasci mai il PC senza avvio.

## 1. Idea in una riga

Due copie del sistema (**slot A e B**). Si scrive sempre quella che non è in uso; si prova al
riavvio successivo **una volta sola**; se il nuovo sistema non dice «sto bene» entro poco, il PC
torna da solo alla copia di prima. I dati delle persone (Kintsugi) non si toccano mai.

## 2. Disco (PC x86, installer nuovo)

| GPT | Contenuto | Dimensione |
|---|---|---|
| 1 `EFI` | GRUB, `grub.cfg`, tema, `grubenv` (1 KB) | 256 MiB |
| 2 `HAIKU-A` | FAT32: `boot/loader.elf`, `kernel.bin`, `kernel32.bin`, `nvfw.tar` (firmware delle schede), `setos.efi` (MacBook Pro con due GPU) | 128 MiB |
| 3 `HAIKU-B` | come A | 128 MiB |
| 4 `HaikuOS` | Kintsugi: utenti, app, impostazioni | resto |

Uno slot si riscrive **da zero** (formattazione + file contigui, `apps/disks/src/fat32.rs`): niente
FAT da modificare a metà. Lo stato vive in `grubenv`, un blocco fisso di 1024 byte che si riscrive
in un colpo (un settore e mezzo, stessi cluster: GRUB e kernel lo sovrascrivono sul posto).

Variabili di `grubenv`:

| Nome | Chi la scrive | Significato |
|---|---|---|
| `haiku_slot` | kernel, dopo l'avvio sano | slot buono (`a`/`b`) |
| `haiku_try` | kernel, dopo uno scaricamento verificato | slot da provare **una** volta |
| `haiku_dma` | GRUB (`1`, `2`, `n`) e kernel (vuoto) | avvii con la protezione DMA che non sono arrivati alla scrivania; `n` = spenta ([thunderbolt-usb4.md](thunderbolt-usb4.md) §4) |
| `haiku_boot` | GRUB, prima di avviare | slot avviato ora |

## 3. Avvio e ritorno indietro

```
GRUB: load_env → boot = haiku_try se c'è, se no haiku_slot
      haiku_try = "" ; haiku_boot = boot ; save_env   (il tentativo è consumato subito)
      avvia (disco, gpt2 o gpt3)
kernel: scrivania pronta + 60 s senza panico → haiku_slot = haiku_boot
```

Se il kernel nuovo si blocca, va in panico o non arriva alla scrivania, al riavvio (anche forzato)
`haiku_try` è già vuoto e GRUB riparte da `haiku_slot`, cioè dalla copia vecchia. Se GRUB non
riesce nemmeno a caricarlo, passa da solo (`fallback`) alla voce «HaikuOS (versione precedente)»,
che scrive `haiku_boot` con l'altra lettera: il kernel non conferma mai la copia rotta.
Per accorgersene GRUB scrive anche `haiku_tried` (lo slot provato): se il kernel si trova avviato da
un altro slot, la prova è fallita. Lo scrive nel diario e manda l'avviso «Aggiornamento non
riuscito: la build N non è partita, sei sulla build M».

«Torna alla versione precedente» = `haiku_try` = l'altro slot, se contiene una build valida.

**Formato dei dati.** Tornare indietro non deve lasciare file illeggibili: ogni slot dichiara in `boot/formato.txt`
quale scrittura di Kintsugi legge (`slots::FORMAT`, da `mkiso.sh`), e il kernel usa un formato nuovo solo se tutti gli
slot con un sistema lo dichiarano (`slots::all_read`). Chi aggiunge un formato alza il numero:
1 = record Zstd, 2 = anche il registro dei salvataggi (un sistema che non lo conosce monta il pool senza gli ultimi).
Il piano delle copie automatiche e la data che le blocca un sistema vecchio invece li ignora, e può perderli se cambia il volume.

## 4. Fiducia

1. `manifest.txt` della release: `build`, `sha256`, `size`, `sig` (Ed25519 su
   `haiku-update v1 / build / sha256`, `updfetch::signed_message`). Chiave pubblica fissata nel
   kernel a compilazione (`HAIKU_RELEASE_PUBKEY`); senza chiave nessun aggiornamento è accettato.
2. Build ≤ quella in uso: rifiutata (niente ritorno forzato a versioni vecchie con difetti noti).
3. `slot.tar` (ustar dei file dello slot, con `kernel.bin` compresso in LZ4 che il loader dello stesso slot scioglie, meno il microcodice, che passa dallo slot avviato; al massimo 64 MB, ma i sistemi installati prima del 22/12 ne scaricano 32: il 31/12/2026 sono 62, e `mkiso.sh` si ferma se non ci sta; i sistemi dal 28/12 al 31/12/2026 rifiutano oltre un quarto della memoria libera, circa 35 MB: vanno reinstallati una volta; da lì in poi 96): SHA-256 uguale al manifest **prima** di scrivere il disco.
4. Con Secure Boot (ISO e, in futuro, disco installato) GRUB controlla ancora la firma GPG di ogni
   file: `slot.tar` porta anche i `.sig`, firmati con la chiave ricavata dalla frase segreta (secure-boot.md). Coerente con [secure-boot.md](secure-boot.md) e con
   [firmware-sandbox.md](firmware-sandbox.md): il firmware chiuso resta nel suo modulo, firmato come il resto.

5. `slot.tar` porta anche `boot/system.sig`: la firma, con la stessa chiave, del volume sigillato che il kernel fa
   su Kintsugi con quei file (docs/kintsugi.md, «Volumi sigillati»). La build è dentro ciò che si firma.

Trasporto: HTTPS del kernel (`tlsio.rs`, radici Mozilla). Il TLS protegge il canale, la firma
protegge il contenuto: un mirror o una cache non fidata non può cambiare nulla.

## 5. Canali (GitHub Releases)

| Canale | Manifest |
|---|---|
| Stabile | `releases/latest/download/manifest.txt` |
| Anteprima | `releases/download/anteprima/manifest.txt` (release fissa, sostituita a ogni build) |

Differenziali: **v2**. Il manifest elencherà lo SHA-256 di ogni file; i file uguali si copiano
dallo slot in uso e si scaricano solo gli altri. Con quattro file da pochi MB oggi non conviene.

## 6. Quando si scarica

Solo se: rete presente, corrente collegata **o** batteria ≥ 40 %. Automatico (a scelta, acceso di
serie): un minuto dopo l'avvio e poi ogni 24 h controlla il manifest e, se c'è una build nuova,
manda un avviso; scaricare resta un tocco («Scarica e prepara»), perché oggi lo scaricamento
blocca la scrivania (client HTTP bloccante): una barra sottile in fondo allo schermo si muove a
ogni 64 KB ricevuti, poi i pixel tornano com'erano. **Non riavvia mai da solo.** Ogni passo va nel diario `/Library/Logs/Aggiornamenti.log`
(data, build, esito) e sulla seriale.

## 7. Impostazioni › Sistema

Isola «Aggiornamenti»: versione e slot in uso; stato (Aggiornato / Disponibile N / Scaricamento
x % / Pronto); **Cerca aggiornamenti**; **Riavvia per applicare** (solo se pronto); **Torna alla
versione precedente** (solo se l'altro slot è valido); Canale Stabile/Anteprima; Aggiornamento
automatico. Avanzamento nella barra della riga, non in una finestra a parte.

## 8. Altre forme

- **Live USB/ISO**: non si aggiorna (si rifà la chiavetta); Impostazioni lo dice.
- **Disco installato e firmato prima del 23/12/2026**: GRUB rifiutava `grubenv`, che non ha firma, e avviava sempre lo slot A. Ora `grub.cfg` lo legge con `--skip-sig`, ma quel file sta nella partizione EFI, che gli aggiornamenti non toccano: serve reinstallare.
- **Disco installato col vecchio schema** (solo EFI): niente slot; serve reinstallare. Messaggio chiaro.
- **Telefoni (Nexus 7, Raspberry)**: stesso schema con due partizioni `boot_a/boot_b` dove il
  bootloader lo permette (Android A/B) o con U-Boot `bootcount`. Dopo il PC.
- **GBA**: la cartuccia non si riscrive da sola; aggiornamento = file `.gba` nuovo dal PC.
- **Pacchetti `.hpk`** ([package-format.md](package-format.md)): le app si aggiornano a parte,
  con la stessa chiave radice; il sistema non li tocca.

## 9. Stato

| Passo | Dove | Stato |
|---|---|---|
| Download + firma + SHA-256 | `updfetch/` | fatto (prima di questo lavoro) |
| Logica A/B senza rete | `desk/src/updates.rs` | fatto, da estendere |
| Disco con slot + `grubenv` | `apps/disks/src/slots.rs`, `install.rs`, `fat32::find` | fatto, prove sull'host |
| `grub.cfg` con tentativo unico e `fallback` | `x86/scripts/grub.cfg`, `install-disk.sh` | **provato in QEMU** (`test-update-slots.sh`: copia rotta → si torna ad A; copia buona → parte e il kernel la conferma) |
| Kernel: scaricamento, scrittura slot, conferma, diario, controllo giornaliero | `x86/kernel/src/update.rs` | **provato in QEMU** da server locale (`test-update-e2e.sh`: scarica, verifica, scrive B, riavvia, conferma); da GitHub **da verificare** |
| Installer dentro HaikuOS col nuovo disco | `apps/disks/src/install.rs` | **provato in QEMU** (`test-installer.sh`) |
| Interfaccia | `desk/src/apps/settings.rs` (id 110-115), `desk/src/updates.rs` | fatto, anteprima `preview … aggiornamenti` |
| Pubblicazione: firma su GitHub (scelta di Ivan 21/12) | `.github/workflows/release.yml`, `x86/scripts/mkrelease.sh` | fatto; secret `HAIKU_UPDATE_SEED` messo da Ivan il 21/12 |

Build: `HAIKU_BUILD` a compilazione (la CI usa 100 + numero dell'esecuzione); a mano vale 1.
Chiave: il secret `HAIKU_UPDATE_SEED` è una frase lunga scelta da Ivan; il seme Ed25519 è il suo
SHA-256 e la chiave pubblica si ricava nella CI a ogni build. Cambiare la frase = chiave nuova: i
sistemi già installati non accetterebbero più gli aggiornamenti (si reinstalla).

Note di prova: in QEMU con OVMF serve la macchina `pc` con disco IDE (l'AHCI di q35 non parte) ed
e1000; il kernel guarda da sé il primo disco IDE, che Kintsugi non registra fuori dalla chiavetta.
Il kernel era a 6 KB dal limite di 16 MB della mappa a pagine piccole (`paging::NPT`): ora 32 MB.
