#!/usr/bin/env bash
# Il telefono SIP contro un centralino vero (Asterisk), tutto su questo computer: registrazione con
# password, chiamata all'eco (la voce torna), numero occupato e inesistente, chiamata ricevuta.
# Serve il pacchetto `asterisk`.
set -euo pipefail
cd "$(dirname "$0")"
T=$(mktemp -d)
trap 'kill $pid 2>/dev/null; rm -rf $T' EXIT
mkdir -p $T/etc $T/run $T/log $T/db
cat > $T/etc/asterisk.conf <<C
[directories]
astetcdir => $T/etc
astrundir => $T/run
astlogdir => $T/log
astdbdir => $T/db
astspooldir => $T/db
astvarlibdir => /usr/share/asterisk
astdatadir => /usr/share/asterisk
C
cat > $T/etc/pjsip.conf <<C
[udp]
type=transport
protocol=udp
bind=127.0.0.1:5099
[ada]
type=endpoint
context=prove
disallow=all
allow=alaw,ulaw
auth=ada
aors=ada
direct_media=no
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
cat > $T/etc/extensions.conf <<C
[prove]
exten => 600,1,Answer()
 same => n,Echo()
exten => 486,1,Busy()
[ospite]
exten => s,1,Answer()
 same => n,Wait(2)
 same => n,Hangup()
C
printf '[modules]\nautoload=yes\n' > $T/etc/modules.conf
printf '[general]\nrtpstart=17000\nrtpend=17100\nstrictrtp=no\n' > $T/etc/rtp.conf
printf '[general]\n[logfiles]\nmessages => notice,warning,error\n' > $T/etc/logger.conf
asterisk -C $T/etc/asterisk.conf -f >$T/log/out 2>&1 & pid=$!
ast() { asterisk -C $T/etc/asterisk.conf -rx "$1"; }
for i in $(seq 40); do ast "core show uptime" >/dev/null 2>&1 && break; sleep 0.5; done
cargo build -q --example prova
p=target/debug/examples/prova
fallito=0
prova() { local nome=$1 atteso=$2; shift 2; out=$($p 127.0.0.1:5099 "$@" 2>&1) || true
    if grep -q "$atteso" <<<"$out"; then echo "OK      $nome"; else echo "FALLITO $nome"; echo "$out"; fallito=1; fi; }
prova "eco: la voce torna" "chiusa: voce=1[0-9][0-9] forte=1" ada segreta 600
prova "occupato" 'Chiuso("Occupato")' ada segreta 486
prova "numero inesistente" 'Chiuso("Numero inesistente")' ada segreta 999
prova "password sbagliata" 'Fallito("Utente o password' ada no 600
(sleep 3; ast "channel originate PJSIP/ada extension s@ospite" >/dev/null) &
prova "chiamata ricevuta, chiude l'altro" 'fine:  voce=' ada segreta
exit $fallito
