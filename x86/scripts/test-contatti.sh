#!/usr/bin/env bash
# La rubrica di sistema nel sistema avviato: Contatti aggiunge una persona, al riavvio c'è ancora, si
# allinea con un server CardDAV di prova sull'host (TLS) e Telefono la vede dopo il permesso.
# Schermate in build/contatti-*.ppm. Niente esce dal computer. Serve qemu-system-x86.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/certs.sh
printf 'subjectAltName=IP:10.0.2.2\n' > $T/dav.ext
openssl x509 -req -in $T/srv.csr -CA $T/ca.pem -CAkey $T/ca.key -CAcreateserial -days 2 -extfile $T/dav.ext -out $T/dav.pem 2>/dev/null
KERNEL_FEATURES=posta-test ./scripts/build.sh >build/contatti-build.log 2>&1 || { echo "FALLITO build"; exit 1; }
python3 -I ../tools/dav-prova.py 8443 --tls $T/dav.pem $T/srv.key --log >build/contatti-server.log 2>&1 &
srv=$!
trap 'kill $srv' EXIT
rm -f build/kintsugi.img && truncate -s 64M build/kintsugi.img
apri() { echo wait:scrivania sleep:5 key:ret sleep:3 key:esc sleep:2 key:meta_l+spc sleep:3 "type:$1" key:ret sleep:6; }
export QEMU_EXTRA="-netdev user,id=n0 -device virtio-net-pci,netdev=n0"
# Al primo avvio Contatti chiede la rete: Invio consente.
python3 scripts/qemu-ui.py build/contatti-1.log $(apri contatti) key:ret sleep:5 \
  key:ctrl+n sleep:1 type:zelinda key:tab key:tab type:3331234567 key:ret sleep:6 shot:build/contatti-1.ppm
grep -q "contatti: rubrica salvata" build/contatti-1.log && echo "OK    rubrica salvata" || { echo "FALLITO salvataggio"; exit 1; }
python3 scripts/qemu-ui.py build/contatti-2.log $(apri contatti) shot:build/contatti-2.ppm \
  key:ctrl+k sleep:2 type:prova key:alt_r+semicolon type:esempio.it key:tab type:pw key:tab type:10.0.2.2:8443 \
  sleep:2 shot:build/contatti-3.ppm key:ret sleep:25 shot:build/contatti-4.ppm \
  key:ctrl+w sleep:2 key:meta_l+spc sleep:3 type:telefono key:ret sleep:4 key:ret sleep:8 type:333 sleep:4 shot:build/contatti-5.ppm
grep -q "PUT /card/prova/rubrica/" build/contatti-server.log && echo "OK    mandato al server" || { echo "FALLITO sincronizzazione"; exit 1; }
