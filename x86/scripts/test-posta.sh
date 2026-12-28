#!/usr/bin/env bash
# Posta nel sistema avviato contro il server di prova sull'host (IMAP 993 cifrato, SMTP 587 con STARTTLS): aggiunge
# l'account dal modulo, scarica, apre, manda. Niente esce dal computer. Schermate in build/posta-*.ppm.
# Serve root (porte 993 e 587) e qemu-system-x86.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/certs.sh
printf 'subjectAltName=IP:10.0.2.2\n' > $T/posta.ext
openssl x509 -req -in $T/srv.csr -CA $T/ca.pem -CAkey $T/ca.key -CAcreateserial -days 2 -extfile $T/posta.ext -out $T/posta.pem 2>/dev/null
KERNEL_FEATURES=posta-test ./scripts/build.sh >build/posta-build.log 2>&1 || { echo "FALLITO build"; exit 1; }
python3 -I ../tools/posta-prova.py 993 587 --tls $T/posta.pem $T/srv.key >build/posta-server.log 2>&1 &
srv=$!
trap 'kill $srv' EXIT
rm -f build/kintsugi.img && truncate -s 64M build/kintsugi.img
QEMU_EXTRA="-netdev user,id=n0 -device virtio-net-pci,netdev=n0" python3 scripts/qemu-ui.py build/posta.log \
  wait:"scrivania" sleep:5 key:ret sleep:3 key:esc sleep:2 key:meta_l+spc sleep:3 type:posta key:ret sleep:6 key:ret sleep:5 \
  rel:-336,-621 sleep:1 click sleep:3 type:prova key:alt_r+semicolon type:haiku.test key:tab type:"prova pw" \
  key:tab type:10.0.2.2 key:tab type:10.0.2.2:587 sleep:2 shot:build/posta-1.ppm key:ret sleep:12 shot:build/posta-2.ppm \
  key:down sleep:3 shot:build/posta-3.ppm key:ctrl+n sleep:1 type:amico key:alt_r+semicolon type:haiku.test key:tab \
  type:"saluti dal sistema" key:tab type:"ciao a tutti" key:ctrl+m sleep:3 shot:build/posta-menu.ppm key:down key:ret sleep:4 shot:build/posta-allegato.ppm key:ctrl+ret sleep:12 shot:build/posta-4.ppm "$@"
grep -q consegnato build/posta-server.log && echo "OK    inviato dal sistema avviato" || { echo "FALLITO invio"; exit 1; }
