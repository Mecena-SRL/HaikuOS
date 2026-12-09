#!/usr/bin/env bash
# Utenti di sistema in QEMU: /Library/Accounts creato al primo avvio, password impostata da
# Impostazioni, al riavvio Invio vuoto non entra e la password giusta sì. Disco Kintsugi nuovo.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -f build/kintsugi.img && truncate -s 64M build/kintsugi.img
UI=scripts/qemu-ui.py
python3 $UI build/serial-acc1.log "wait:utenti salvati in /Library/Accounts" key:ret "wait:[ok] accesso: admin" sleep:2 \
  key:meta_l+spc sleep:3 type:impostazioni key:ret sleep:8 \
  key:down key:down key:down key:down key:down key:down key:down sleep:3 type:segreta1 key:ret \
  "wait:utenti salvati in /Library/Accounts" sleep:1
python3 $UI build/serial-acc2.log "wait:utenti caricati da /Library/Accounts" "wait:scrivania pronta" sleep:3 \
  key:ret sleep:4 "absent:[ok] accesso" type:segreta1 key:ret "wait:[ok] accesso: admin"
echo "OK utenti di sistema"
