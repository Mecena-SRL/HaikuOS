#!/usr/bin/env bash
# Archivio dei firmware per il modulo GRUB "nvfw" (x86/kernel/src/fwbox.rs). Uso: mkfw.sh <tar> <cartelle di firmware/...>
# I file Wi-Fi si somigliano molto fra loro: viaggiano in archivi compressi insieme, uno per famiglia
# (`fwbox::family`). Il kernel li apre e controlla misura e impronta di ogni file originale.
set -euo pipefail
OUT="$(realpath -m "$1")"; shift
FW="$(cd "$(dirname "$0")/../../firmware" && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
for d in "$@"; do cp -r "$FW/$d" "$T/"; done
TAR=(tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime=@0 --mode=0644 --sort=name)
pack() { # cartella, archivio, modelli dei nomi (fra apici: si sciolgono nella cartella)
    cd "$T/$1"; local n=$2; shift 2
    # shellcheck disable=SC2048,SC2086
    set -- $*
    "${TAR[@]}" -cf - "$@" | xz --format=lzma --lzma1=preset=9e,lc=0,lp=2,pb=2 > "$n.tar.lzma"; rm "$@"
}
P=()
[ ! -d "$T/iwlwifi" ] || { (pack iwlwifi iwlwifi 'iwlwifi-*.ucode iwlwifi-*.pnvm') & P+=($!); }
[ ! -d "$T/rtw89" ] || { (pack rtw89 rtw89 'rtw*.bin') & P+=($!); }
[ ! -d "$T/mt7921" ] || { (pack mt7921 mt7921 'WIFI_*.bin') & P+=($!); }
for p in "${P[@]}"; do wait "$p"; done
tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 -cf "$OUT" -C "$T" --exclude='*.md' --exclude=bluetooth/pacco "$@"
