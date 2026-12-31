#!/usr/bin/env bash
# Crea x86/build/haikuos.iso avviabile da VM (BIOS/UEFI via GRUB, Multiboot2).
# Contenuto: loader Multiboot2 (x86/boot/loader.asm), kernel x86-64 e i686 e firmware delle schede come
# moduli, grub.cfg e ciò che dice ai MacBook Pro di non spegnere la GPU Intel (x86/boot/setos.rs).
# Requisiti: nasm, binutils (ld), lz4, grub-mkrescue (grub-pc-bin, xorriso, mtools), openssl, sbsigntool.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
# Senza grub-efi-amd64-bin la ISO parte solo da BIOS: UEFI (UTM, OVMF) non la vede.
[ -d /usr/lib/grub/x86_64-efi ] || { echo "manca grub-efi-amd64-bin (UEFI)"; exit 1; }
# Con grub-efi-ia32-bin grub-mkrescue aggiunge BOOTIA32.EFI: UEFI a 32 bit su CPU a 64 bit
# (Mac Intel 2006-2008, tablet Bay Trail). Da verificare su hardware vero.
[ -d /usr/lib/grub/i386-efi ] || echo "avviso: senza grub-efi-ia32-bin niente avvio da UEFI a 32 bit"
bash scripts/build.sh                       # kernel -> build/kernel.bin
bash scripts/build32.sh                     # kernel i686 -> build/kernel32.bin
# Il kernel viaggia compresso (lo scioglie il loader), sempre col nome kernel.bin che GRUB e aggiornamenti conoscono.
# Il pacco dei file resta com'è in coda (il loader lo riconosce); l'installer riceve il solo kernel.
lz4 -l -9 -q -f build/kernel.nudo build/kernel.nudo.lz4
cat build/kernel.nudo.lz4 build/kernel.coda > build/kernel.lz4
nasm -f elf32 boot/loader.asm -o build/loader.o
ld -m elf_i386 -Ttext 0x4400000 -e _start -o build/loader.elf build/loader.o
rustup -q target add x86_64-unknown-uefi
rustc --edition 2021 -O -C panic=abort --target x86_64-unknown-uefi boot/setos.rs -o build/setos.efi
rm -rf build/iso build/haikuos.iso
mkdir -p build/iso/boot/grub
cp build/loader.elf build/setos.efi build/kernel32.bin build/iso/boot/
cp build/kernel.lz4 build/iso/boot/kernel.bin
cp scripts/grub.cfg build/iso/boot/grub/
# Tema del menu di avvio: immagini (mkbg.py) e caratteri DejaVu (fonts-dejavu-core), firmati sotto.
F=/usr/share/fonts/truetype/dejavu
rm -rf build/theme
python3 scripts/mkbg.py build/theme && cp scripts/theme/theme.txt build/theme/
grub-mkfont -s 18 -r 0x20-0x7e,0xa0-0xff -o build/theme/sans18.pf2 $F/DejaVuSans.ttf
grub-mkfont -s 44 -r 0x20-0x7e -o build/theme/bold44.pf2 $F/DejaVuSans-Bold.ttf
cp -r build/theme build/iso/boot/grub/
# Avvio verificato: GRUB porta la chiave pubblica nel suo nucleo e rifiuta ogni file senza firma
# valida (grub.cfg, loader, kernel, moduli). Moduli e font solo dentro il nucleo: sul disco non
# c'è nulla da caricare senza firma. Chiave vera: GNUPGHOME + HAIKU_BOOT_KEY; altrimenti una di prova.
# Con HAIKU_BOOT_SEED (la frase del secret HAIKU_UPDATE_SEED, in CI) la chiave si ricava dalla frase
# (scripts/bootkey.py): è sempre la stessa, così i `.sig` degli aggiornamenti tornano con il GRUB già installato.
if [ -n "${HAIKU_BOOT_SEED:-}" ]; then
    python3 scripts/bootkey.py pub - > build/boot.pub
    signall() { find "$@" -type f ! -name '*.sig' -print0 | xargs -0 python3 scripts/bootkey.py sign -; }
else
if [ -z "${HAIKU_BOOT_KEY:-}" ]; then
    export GNUPGHOME="$ROOT/build/gnupg" HAIKU_BOOT_KEY="HaikuOS boot test"
    [ -d "$GNUPGHOME" ] || { mkdir -m700 -p "$GNUPGHOME"
        gpg -q --batch --passphrase '' --quick-gen-key "$HAIKU_BOOT_KEY" rsa3072 sign never; }
    echo "avviso: chiave di avvio di prova (build/gnupg)"
fi
gpg -q --batch --yes --export "$HAIKU_BOOT_KEY" > build/boot.pub
signall() { find "$@" -type f ! -name '*.sig' -exec gpg -q --batch --yes -u "$HAIKU_BOOT_KEY" --detach-sign {} \;; }
fi
# Secure Boot: firma GRUB (EFI/BOOT/*.EFI dentro /efi.img, modificato sul posto nella ISO) con la
# chiave del progetto. Chiave vera: HAIKU_SB_KEY + HAIKU_SB_CERT; altrimenti una di prova.
# build/sb/db.cer è il certificato da registrare nel firmware (docs/secure-boot.md).
if [ -z "${HAIKU_SB_KEY:-}" ]; then
    HAIKU_SB_KEY=build/sb/db.key HAIKU_SB_CERT=build/sb/db.crt
    [ -f "$HAIKU_SB_KEY" ] || { mkdir -p build/sb; openssl req -new -x509 -newkey rsa:2048 -nodes \
        -subj "/CN=HaikuOS Secure Boot test/" -days 3650 -keyout "$HAIKU_SB_KEY" -out "$HAIKU_SB_CERT" 2>/dev/null; }
    echo "avviso: chiave Secure Boot di prova (build/sb)"
fi
mkdir -p build/sb && openssl x509 -in "$HAIKU_SB_CERT" -outform der -out build/sb/db.cer
# Archivio d'installazione (modulo GRUB "inst"): l'app «Installa HaikuOS» lo scrive nel disco
# scelto; install-disk.sh copia la stessa cartella build/esp. Anche il disco installato è
# verificato: GRUB con la chiave GPG nel nucleo e firmato Secure Boot, ogni file con il suo .sig
# (come slot.tar degli aggiornamenti, docs/aggiornamenti.md §4).
rm -rf build/esp && mkdir -p build/esp/EFI/BOOT build/esp/boot/grub
grub-mkimage -k build/boot.pub --disable-shim-lock -O x86_64-efi -p /boot/grub -o build/esp/EFI/BOOT/BOOTX64.EFI \
    part_gpt fat normal search probe test loadenv regexp echo multiboot2 all_video gfxterm gfxmenu png font chain smbios reboot halt serial \
    pgp gcry_rsa gcry_sha256 gcry_sha512
sbsign --key "$HAIKU_SB_KEY" --cert "$HAIKU_SB_CERT" --output build/esp/EFI/BOOT/BOOTX64.EFI build/esp/EFI/BOOT/BOOTX64.EFI >/dev/null
# Firmware nel modulo GRUB "nvfw" (tar ustar, file non modificati con la loro licenza): chiavetta Wi-Fi
# AR9271, schede AMD (docs/gpu-amd.md) e NVIDIA (docs/gpu-nvidia.md), Bluetooth (firmware/bluetooth/SOURCE.md),
# processore audio dei portatili Intel (firmware/sof/SOURCE.md),
# Wi-Fi Intel, MediaTek e Realtek (SOURCE.md in firmware/iwlwifi, mt7921 e rtw89).
# `bluetooth/pacco` sta nel pacco di sistema (sistema/lista.txt). Il disco BIOS non cambia.
FW_DIRS=(ath9k_htc amdgpu bluetooth iwlwifi mt7921 nvidia rtw89 sof)
(cd ../firmware && find "${FW_DIRS[@]}" -maxdepth 1 \( -name "LICEN[CS]E.*" -o -name "NOTICE.*" \) -exec cp -t ../x86/build/iso/boot/ {} \;)
# I driver Realtek e MediaTek sono scritti a partire da codice BSD: l'avviso viaggia col sistema.
cp ../rtw89/LICENSE-BSD build/iso/boot/LICENSE.rtw89-driver
cp ../mt7921/LICENSE-BSD build/iso/boot/LICENSE.mt7921-driver
bash scripts/mkfw.sh build/nvfw.tar "${FW_DIRS[@]}"
cp build/nvfw.tar build/iso/boot/
cp build/loader.elf build/setos.efi build/kernel32.bin build/nvfw.tar build/esp/boot/
cp build/kernel.lz4 build/esp/boot/kernel.bin
# Cosa di Kintsugi legge questo sistema (`slots::FORMAT`): sta nello slot, anche negli aggiornamenti.
echo 2 > build/esp/boot/formato.txt
# Microcodice delle CPU (docs/microcode.md): file dei produttori con la loro licenza, modulo GRUB "ucod".
# Sta anche nel disco installato e negli aggiornamenti, che copiano boot/.
tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 \
    -cf build/esp/boot/ucode.tar -C ../firmware --exclude='*.md' microcode
# Firma del volume sigillato (docs/kintsugi.md), con la chiave degli aggiornamenti; senza la frase il disco
# installato non ha il volume.
if [ -n "${HAIKU_BOOT_SEED:-}" ]; then
    printf %s "$HAIKU_BOOT_SEED" | sha256sum | cut -c1-64 | bash scripts/mkseal.sh "${HAIKU_BUILD:-1}" build/esp
fi
cp -r scripts/grub.cfg build/theme build/esp/boot/grub/
signall build/esp/boot
# Ogni misura ha il suo posto in memoria o sul disco: oltre ci si ferma, al 90% si avvisa (in CI è un'annotazione).
limite() {
    local n; n=$(stat -c %s "$1")
    echo "misura $(basename "$1"): $((n >> 10)) KB su $(($2 >> 10))"
    [ "$n" -le "$2" ] || { echo "::error::$(basename "$1") troppo grande: $3"; exit 1; }
    [ "$n" -le $(($2 * 9 / 10)) ] || echo "::warning::$(basename "$1") oltre il 90% del limite: $3"
}
# Il loader salterebbe un modulo più grande del suo posto (`FW_MAX`, `UC_MAX` in loader.asm).
limite build/esp/boot/nvfw.tar $((0x1000000)) "FW_MAX in loader.asm"
limite build/esp/boot/ucode.tar $((0x800000)) "UC_MAX in loader.asm"
# Disco di prova e avvio BIOS: il kernel non compresso (`FS_LBA` in mkimage.py).
limite build/kernel.bin $((108 << 20)) "FS_LBA in mkimage.py"
# Il loader scioglie il kernel a 1 MB, e quello compresso (col pacco in coda) lo tiene subito sotto di sé, a 68 MB:
# non si devono toccare. Quanto occupano dopo lo controlla build.sh.
limite build/kernel.nudo $((0x4400000 - 0x101000 - $(stat -c %s build/kernel.lz4))) "spazio fra kernel e loader"
# L'aggiornamento (`mkrelease.sh`: lo slot senza microcodice): un sistema installato non ne scarica di più. Va visto qui,
# prima di unire: nel rilascio è tardi. Un file finto, lungo uguale, per usare la stessa misura.
truncate -s "$(tar --format=ustar -cf - -C build/esp $(cd build/esp && find boot -maxdepth 1 -type f ! -name 'ucode.tar*' | sort) | wc -c)" build/aggiornamento.tar
limite build/aggiornamento.tar $((64 << 20)) "IMAGE_MAX e MAX_BODY_BYTES dei sistemi già installati"
rm build/aggiornamento.tar
# Avvio BIOS del disco installato: nucleo di GRUB i386-pc con la stessa chiave nel nucleo; trova la
# EFI per etichetta (HAIKUOS) e legge grub.cfg da lì. L'installer lo scrive nella partizione «BIOS boot».
mkdir -p build/bios build/esp/BIOS
printf '%s\n' 'search --no-floppy --label HAIKUOS --set=root' 'set prefix=($root)/boot/grub' 'configfile $prefix/grub.cfg' > build/bios/early.cfg
grub-mkimage -O i386-pc -d /usr/lib/grub/i386-pc -c build/bios/early.cfg -k build/boot.pub -p /boot/grub -o build/bios/core.img \
    biosdisk part_gpt fat normal configfile search search_label probe test loadenv regexp echo multiboot2 all_video gfxterm gfxmenu png font \
    chain reboot halt serial pgp gcry_rsa gcry_sha256 gcry_sha512
python3 scripts/biosboot.py /usr/lib/grub/i386-pc/boot.img build/bios/core.img build/esp/BIOS
# Firmware e microcodice sono già in memoria coi loro moduli: l'installer li prende da lì.
# Lo stesso il pacco dei file: kernel.bin.sig firma il file intero, l'installer lo ricompone.
rm -rf build/inst && cp -r build/esp build/inst && cp build/kernel.nudo.lz4 build/inst/boot/kernel.bin
tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 \
    -cf - -C build/inst --exclude=boot/nvfw.tar --exclude=boot/ucode.tar BIOS EFI boot | gzip -9n > build/iso/boot/inst.tgz
# Oltre IN_MAX (loader.asm) il loader lo salterebbe e la chiavetta non saprebbe installare: meglio fermarsi qui.
limite build/iso/boot/inst.tgz $((0x1c00000)) "IN_MAX in loader.asm"
cp build/esp/boot/ucode.tar build/iso/boot/
signall build/iso
# File troppo grandi per il pacco (modelli dell'IA, docs/file-di-sistema.md): quelli di sistema/grandi.txt che
# stanno in HAIKU_GRANDI (cartella) vanno in /sistema della ISO. Dopo le firme: li verifica il kernel.
python3 scripts/grandi.py iso "${HAIKU_GRANDI_LISTA:-../sistema/grandi.txt}" "${HAIKU_GRANDI:-build/grandi}" build/iso/sistema
# Se con il modello medio si supera il tetto di GitHub per un file, la ISO esce senza: resta nella release
# «modelli-N», da copiare nella cartella HaikuOS di una chiavetta (docs/ia-locale.md).
if [ "$(du -sb build/iso | cut -f1)" -gt $((2 * 1024 * 1024 * 1024 - (48 << 20))) ]; then
    echo "::warning::ISO oltre il tetto: il modello medio resta fuori"
    rm -f build/iso/sistema/qwen3.5-2b-q4.gguf*
fi
# Segno di questa ISO: il GRUB di UEFI la riconosce tra i dischi (sotto).
segno=/boot/haikuos-$(date +%s%N).id
: > "build/iso$segno"
# Senza shim: la catena è firmware → GRUB (firma Secure Boot) → tutto il resto (firma GPG).
grub-mkrescue -k build/boot.pub --disable-shim-lock --install-modules="" --fonts="" --locales="" --themes="" \
    --modules="normal part_msdos part_gpt iso9660 search multiboot2 all_video gfxterm serial test echo pgp font gfxmenu png chain smbios reboot halt gcry_rsa gcry_sha256 gcry_sha512" \
    -o build/haikuos.iso build/iso
rm -rf build/iso
efi="build/haikuos.iso@@$(( $(xorriso -indev build/haikuos.iso -report_el_torito plain 2>/dev/null \
    | awk '/boot img :.*UEFI/{print $NF}') * 2048 ))"
# Il GRUB di grub-mkrescue cerca la ISO con le firme già obbligatorie: `search` allora non trova
# niente e da chiavetta (UEFI, anche i Mac) si ferma a «grub>». Il nostro cerca a firme spente, che
# guarda solo se il file c'è, e le riaccende prima di leggere qualunque cosa (test-iso-usb.sh).
printf '%s\n' 'set check_signatures=no' "search --no-floppy --file --set=root $segno" 'set check_signatures=enforce' \
    'set prefix=($root)/boot/grub' 'configfile $prefix/grub.cfg' > build/sb/iso.cfg
for f in $(mdir -b -i "$efi" ::/EFI/BOOT/); do
    # Si guarda il file, non il nome: con grub-efi-ia32-bin anche `boot.efi`, quello dei Mac, è a 32 bit.
    mcopy -n -o -i "$efi" "$f" build/sb/boot.efi
    pe=$(od -An -tu4 -j60 -N4 build/sb/boot.efi)
    case $(od -An -tx2 -j$((pe + 4)) -N2 build/sb/boot.efi) in *014c) piattaforma=i386-efi ;; *) piattaforma=x86_64-efi ;; esac
    grub-mkimage -O $piattaforma -c build/sb/iso.cfg -k build/boot.pub --disable-shim-lock -p /boot/grub -o build/sb/boot.efi \
        part_msdos part_gpt part_apple iso9660 fat normal configfile search test loadenv regexp echo multiboot2 all_video \
        gfxterm gfxmenu png font chain smbios reboot halt serial pgp gcry_rsa gcry_sha256 gcry_sha512
    sbsign --key "$HAIKU_SB_KEY" --cert "$HAIKU_SB_CERT" --output build/sb/boot.efi build/sb/boot.efi >/dev/null
    mcopy -o -i "$efi" build/sb/boot.efi "$f"
done
xorriso -indev build/haikuos.iso -report_el_torito plain 2>/dev/null | grep -q "UEFI" \
    || { echo "ISO senza avvio UEFI"; exit 1; }
limite build/haikuos.iso $((2 * 1024 * 1024 * 1024 - 1)) "l'immagine (tetto di GitHub per un file)"
echo "x86/build/haikuos.iso pronto"
