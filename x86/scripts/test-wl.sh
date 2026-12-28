#!/usr/bin/env bash
# Il driver Wi-Fi chiuso di Broadcom nel processo isolato (docs/driver-chiusi.md): si carica, si sigilla e
# `wlc_attach` parte. Nessun emulatore ha la scheda: al suo posto c'è `edu`, e il driver si deve arrendere
# senza toccare il resto. Vuole WL_BLOB=/percorso/wlc_hybrid.o_shipped_x86_64 (non sta nel repo).
# Lascia il kernel di prova in build/: rifare build.sh.
set -uo pipefail
: "${WL_BLOB:?percorso di wlc_hybrid.o_shipped_x86_64}"
WL_BLOB="$(realpath "$WL_BLOB")"
cd "$(dirname "$0")/.."
(cd ../apps/wl && RUSTC_BOOTSTRAP=1 cargo build -q --release) || exit 1
KERNEL_FEATURES=wl-prova scripts/build.sh >/dev/null 2>&1 || exit 1
rm -f build/wl.log
timeout 200 qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 512M -display none -no-reboot -serial file:build/wl.log -device edu,dma_mask=0xffffffff \
  -fw_cfg name=opt/prova/prog-wl,file=../apps/wl/target/x86_64-scrivania/release/wl \
  -fw_cfg name=opt/prova/blob-wl,file="$WL_BLOB" >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 360); do grep -aqF -e "[wl] prova finita" -e "PANIC" build/wl.log 2>/dev/null && break; sleep 0.5; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -a -E "wl|driver|PANIC" build/wl.log
grep -aqF "[wl] driver caricato e sigillato" build/wl.log && grep -aqE "\[wl\] wlc_attach: esito [0-9]" build/wl.log && ! grep -aqF PANIC build/wl.log
