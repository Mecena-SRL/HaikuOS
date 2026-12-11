# Secure Boot: firma di GRUB

Catena di fiducia della ISO, senza shim:

1. **Firmware UEFI** controlla `EFI/BOOT/BOOTX64.EFI` (GRUB) con il certificato del progetto registrato in `db`.
2. **GRUB** porta nel nucleo la chiave GPG e controlla `grub.cfg`, loader, kernel e moduli ([iso.md](iso.md#avvio-verificato)).

GRUB è costruito con `--disable-shim-lock`: senza, GRUB di Ubuntu sotto Secure Boot cerca shim e si ferma (`shim_lock protocol not found`). Il lockdown di GRUB resta attivo.

## Firmare

`mkiso.sh` firma GRUB dentro `/efi.img` della ISO (mtools sul posto + `sbsign`), poi scrive `x86/build/sb/db.cer`, il certificato da registrare nel firmware.

- Prova: senza variabili crea `build/sb/db.key` e `db.crt` (RSA 2048, 10 anni). Solo per test.
- Vera: `HAIKU_SB_KEY=/percorso/db.key HAIKU_SB_CERT=/percorso/db.crt bash scripts/mkiso.sh`.

Chiave vera, una volta, su una macchina offline:

```
openssl req -new -x509 -newkey rsa:2048 -nodes -days 3650 \
  -subj "/CN=HaikuOS Secure Boot/" -keyout db.key -out db.crt
```

`db.key` resta fuori dal repo e fuori dalla macchina di build quando non serve. `db.crt` e `db.cer` sono pubblici.

Requisiti: `openssl`, `sbsigntool`, `mtools`, `grub-efi-amd64-bin` (GRUB 2.12).

## Provare

`bash scripts/test-secure-boot.sh` (dopo `mkiso.sh`). Usa `OVMF_CODE_4M.secboot.fd` con il certificato in PK, KEK e db (`virt-fw-vars`, `pip install virt-firmware`):

- la ISO firmata parte fino a `HaikuOS 0.1` sulla seriale;
- la stessa ISO con la firma tolta da GRUB (`sbattach --remove`) è rifiutata dal firmware (`Access Denied`).

Verificato in QEMU 8.2 con OVMF di Ubuntu 24.04. Hardware vero: **da verificare**.

## Sul PC

I PC escono con le sole chiavi Microsoft in `db`: una ISO firmata solo da noi viene rifiutata. Due strade:

- **Registrare la chiave** (consigliato): nel setup UEFI, Secure Boot in modalità personalizzata (Custom/Setup Mode), poi aggiungere `db.cer` a `db`. Il desktop di Ivan (i5 + GTX 1060) dovrebbe permetterlo: menù e nomi cambiano per marca.
- **Spegnere Secure Boot**: la ISO parte lo stesso e la firma GPG dentro GRUB resta attiva.

Mac con chip T2 (MacBook Pro 2019): il T2 accetta solo firme Apple o Microsoft. Serve "Nessuna sicurezza" in Utility Sicurezza Avvio.

## Manca

- Shim firmato da Microsoft (avvio senza registrare chiavi): richiede la revisione Microsoft, non fattibile ora.
- `BOOTIA32.EFI` (UEFI a 32 bit) viene firmato se presente, ma non è provato.
- Revoca: una chiave compromessa va messa in `dbx` e sostituita in `db`.
