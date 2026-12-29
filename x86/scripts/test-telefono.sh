#!/usr/bin/env bash
# Il Telefono nel sistema avviato contro un centralino vero (Asterisk) sull'host: si collega l'account,
# chiama l'eco (la voce va e torna), riattacca, riceve una chiamata. Schermate in build/telefono-*.ppm.
# Niente esce dal computer. Serve qemu-system-x86 e il pacchetto `asterisk`.
set -euo pipefail
cd "$(dirname "$0")/.."
./scripts/build.sh >build/telefono-build.log 2>&1 || { echo "FALLITO build"; exit 1; }
T=$(mktemp -d)
trap 'kill $pid 2>/dev/null; rm -rf $T' EXIT
mkdir -p $T/etc $T/run $T/log $T/db
printf '[directories]\nastetcdir => %s/etc\nastrundir => %s/run\nastlogdir => %s/log\nastdbdir => %s/db\nastspooldir => %s/db\nastvarlibdir => /usr/share/asterisk\nastdatadir => /usr/share/asterisk\n' $T $T $T $T $T > $T/etc/asterisk.conf
cat > $T/etc/pjsip.conf <<C
[udp]
type=transport
protocol=udp
bind=0.0.0.0:5060
[ada]
type=endpoint
context=prove
disallow=all
allow=alaw,ulaw
auth=ada
aors=ada
direct_media=no
rtp_symmetric=yes
force_rport=yes
rewrite_contact=yes
[ada]
type=auth
auth_type=userpass
username=ada
password=segreta
[ada]
type=aor
max_contacts=1
remove_existing=yes
C
printf '[prove]\nexten => 600,1,Answer()\n same => n,Echo()\n[ospite]\nexten => s,1,Answer()\n same => n,Wait(30)\n' > $T/etc/extensions.conf
printf '[modules]\nautoload=yes\n' > $T/etc/modules.conf
printf '[general]\nrtpstart=17000\nrtpend=17100\nstrictrtp=no\n' > $T/etc/rtp.conf
printf '[general]\n[logfiles]\nmessages => notice,warning,error,verbose\n' > $T/etc/logger.conf
asterisk -C $T/etc/asterisk.conf -f >$T/log/out 2>&1 & pid=$!
ast() { asterisk -C $T/etc/asterisk.conf -rx "$1"; }
for _ in $(seq 40); do ast "core show uptime" >/dev/null 2>&1 && break; sleep 0.5; done
# Il registro del centralino, mentre la scrivania fa i suoi passi.
rm -f build/telefono-[1-5].ppm
(for _ in $(seq 300); do ast "pjsip show contacts" | grep -q 'ada/sip' && echo REGISTRATO; ast "core show channels concise" | grep -q '!600!' && { echo ECO; ast "pjsip show channelstats"; }; ast "core show channels concise" | grep -q '^PJSIP/ada.*!Ring' && echo ARRIVO; sleep 2; done) >build/telefono-centralino.log 2>&1 & spia=$!
# A chiamata finita, il centralino chiama lui.
(for _ in $(seq 300); do sleep 2; [ -f build/telefono-4.ppm ] && { sleep 3; ast "channel originate PJSIP/ada extension s@ospite"; break; }; done) >/dev/null 2>&1 & chiama=$!
export QEMU_EXTRA="-netdev user,id=n0 -device virtio-net-pci,netdev=n0 -audiodev wav,id=a0,path=build/telefono.wav -device ich9-intel-hda -device hda-duplex,audiodev=a0"
rm -f build/kintsugi.img build/telefono-qemu.out build/telefono-[1-5].ppm && truncate -s 64M build/kintsugi.img
python3 -u scripts/qemu-ui.py build/telefono.log wait:scrivania sleep:5 key:ret sleep:3 key:esc sleep:2 key:meta_l+spc sleep:3 type:telefono key:ret sleep:8 key:ret sleep:5 \
  shot:build/telefono-1.ppm key:ctrl+k sleep:2 type:10.0.2.2 key:tab type:ada key:tab type:segreta key:ret sleep:10 shot:build/telefono-2.ppm \
  key:esc sleep:2 type:600 key:ret sleep:12 shot:build/telefono-3.ppm key:ctrl+ret sleep:4 shot:build/telefono-4.ppm \
  sleep:12 shot:build/telefono-5.ppm sleep:5 >build/telefono-qemu.out 2>&1 &
qemu=$!
wait $qemu || true
kill $spia $chiama 2>/dev/null || true
cp $T/log/messages build/telefono-asterisk.log
grep -q REGISTRATO build/telefono-centralino.log && echo "OK    account collegato" || echo "FALLITO registrazione"
grep -q '^ECO' build/telefono-centralino.log && echo "OK    chiamata all'eco" || echo "FALLITO chiamata"
grep -q '^ARRIVO' build/telefono-centralino.log && echo "OK    chiamata in arrivo" || echo "FALLITO chiamata in arrivo"
# La voce dell'eco è silenzio (nessun microfono vero): quel che si sente è la suoneria.
[ "$(tail -c +45 build/telefono.wav 2>/dev/null | tr -d '\0' | head -c 1000 | wc -c)" = 1000 ] && echo "OK    suoneria" || echo "FALLITO suoneria"
