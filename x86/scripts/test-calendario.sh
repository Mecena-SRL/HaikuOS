#!/usr/bin/env bash
# Calendario nel sistema avviato contro il server CalDAV di prova sull'host: collega l'account dal modulo, scarica,
# crea un evento e lo manda. Niente esce dal computer. Schermate in build/calendario-*.ppm. Serve qemu-system-x86.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/certs.sh
printf 'subjectAltName=IP:10.0.2.2\n' > $T/dav.ext
openssl x509 -req -in $T/srv.csr -CA $T/ca.pem -CAkey $T/ca.key -CAcreateserial -days 2 -extfile $T/dav.ext -out $T/dav.pem 2>/dev/null
KERNEL_FEATURES=posta-test ./scripts/build.sh >build/calendario-build.log 2>&1 || { echo "FALLITO build"; exit 1; }
python3 -I ../tools/dav-prova.py 8443 --tls $T/dav.pem $T/srv.key >/dev/null 2>build/calendario-server.log &
srv=$!
trap 'kill $srv' EXIT
rm -f build/kintsugi.img && truncate -s 64M build/kintsugi.img
QEMU_EXTRA="-netdev user,id=n0 -device virtio-net-pci,netdev=n0" python3 scripts/qemu-ui.py build/calendario.log \
  wait:"scrivania" sleep:5 key:ret sleep:3 key:esc sleep:2 key:meta_l+spc sleep:3 type:calendario key:ret sleep:6 \
  key:ret sleep:5 \
  rel:-800,-24 click sleep:2 type:prova key:alt_r+semicolon type:haiku.test key:tab type:pw key:tab key:ctrl+shift+backspace \
  type:https://10.0.2.2:8443/ shot:build/calendario-1.ppm key:ret sleep:15 shot:build/calendario-2.ppm \
  key:ctrl+n sleep:2 type:dentista key:ret sleep:12 shot:build/calendario-3.ppm "$@"
grep -q "^PUT /cal/prova/casa/" build/calendario-server.log && echo "OK    evento arrivato al server" || { echo "FALLITO invio"; exit 1; }
