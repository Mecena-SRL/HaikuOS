#!/usr/bin/env bash
# Utenti di sistema e casa cifrata in QEMU, su un disco Kintsugi nuovo:
# 1. primo avvio: /Library/Accounts scritto; Invio entra e crea /Users/admin cifrata; la prima
#    password da Impostazioni dà la chiave di recupero (schermata shot-recupero.ppm);
# 2. riavvio: Invio vuoto non entra, la password giusta apre utente e casa; F7 (Dischi) chiede
#    la password dell'amministratore (shot-admin.ppm), poi per 5 minuti non la richiede
#    (Dischi è una finestra: la seriale dice quando compare e quando sparisce, Ctrl+W la chiude).
set -euo pipefail
cd "$(dirname "$0")/.."
rm -f build/kintsugi.img && truncate -s 64M build/kintsugi.img
UI=scripts/qemu-ui.py
python3 $UI build/serial-acc1.log "wait:utenti salvati in /Library/Accounts" key:ret \
  "wait:/Users/admin creata e cifrata" "wait:[ok] accesso: admin" "wait:cassaforte nella casa cifrata" sleep:2 \
  key:meta_l+spc sleep:3 type:impostazioni key:ret sleep:8 \
  key:down key:down key:down key:down key:down key:down key:down sleep:3 type:segreta1 key:ret \
  "wait:utenti salvati in /Library/Accounts" "wait:casa di admin aperta, chiave di recupero nuova" sleep:4 \
  shot:build/shot-recupero.ppm key:ret "wait:[ok] accesso: admin"
python3 $UI build/serial-acc2.log "wait:utenti caricati da /Library/Accounts" "wait:scrivania pronta" sleep:3 \
  key:ret sleep:4 "absent:[ok] accesso" type:segreta1 key:ret "wait:casa di admin aperta" "wait:[ok] accesso: admin" \
  sleep:2 key:f7 sleep:3 shot:build/shot-admin.ppm type:sbagliata key:ret sleep:4 "absent:dischi aperto" \
  type:segreta1 key:ret "wait:dischi aperto dalla scrivania" sleep:3 key:ctrl+w "wait:dischi chiuso" sleep:2 \
  key:f7 "wait:dischi aperto dalla scrivania"
echo "OK utenti di sistema, casa cifrata e conferma dell'amministratore"
