#!/usr/bin/env bash
# La rubrica di sistema nel sistema avviato: Contatti aggiunge una persona, al riavvio c'è ancora, e
# Telefono la vede dopo il permesso. Schermate in build/contatti-*.ppm. Serve qemu-system-x86.
set -euo pipefail
cd "$(dirname "$0")/.."
./scripts/build.sh >build/contatti-build.log 2>&1 || { echo "FALLITO build"; exit 1; }
rm -f build/kintsugi.img && truncate -s 64M build/kintsugi.img
apri() { echo wait:scrivania sleep:5 key:ret sleep:3 key:esc sleep:2 key:meta_l+spc sleep:3 "type:$1" key:ret sleep:6; }
python3 scripts/qemu-ui.py build/contatti-1.log $(apri contatti) \
  key:ctrl+n sleep:1 type:zelinda key:tab key:tab type:3331234567 key:ret sleep:6 shot:build/contatti-1.ppm
grep -q "contatti: rubrica salvata" build/contatti-1.log && echo "OK    rubrica salvata" || { echo "FALLITO salvataggio"; exit 1; }
python3 scripts/qemu-ui.py build/contatti-2.log $(apri contatti) shot:build/contatti-2.ppm \
  key:ctrl+w sleep:2 key:meta_l+spc sleep:3 type:telefono key:ret sleep:4 shot:build/contatti-3.ppm \
  key:ret sleep:8 shot:build/contatti-4.ppm type:333 sleep:4 shot:build/contatti-5.ppm
