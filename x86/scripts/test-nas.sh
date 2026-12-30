#!/usr/bin/env bash
# WebDAV (HTTPS) e SFTP del NAS nel kernel vero, in QEMU, con client veri (curl e paramiko).
# Richiede: qemu-system-x86_64, nasm, curl, python3 con paramiko. Build con la feature `nas-test`
# (utente anna/uno, condivisione «Prova»; WebDAV su 8443, SFTP su 2222, HaikuNet su 7777 dell'host).
set -uo pipefail
cd "$(dirname "$0")/.."
KERNEL_FEATURES=nas-test bash scripts/build.sh >/dev/null || exit 1
rm -f build/kintsugi.img build/nas.log && truncate -s 64M build/kintsugi.img
qemu-system-x86_64 -smp 2 -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -drive file=build/kintsugi.img,format=raw,if=ide,index=1,media=disk -m 512M -display none \
  -device VGA,vgamem_mb=64 -no-reboot -serial file:build/nas.log \
  -netdev user,id=n0,hostfwd=tcp::8443-:443,hostfwd=tcp::2222-:22,hostfwd=tcp::7777-:7777,hostfwd=tcp::8081-:81,hostfwd=udp::51821-:51820 -device virtio-net-pci,netdev=n0 &
Q=$!
trap 'kill $Q 2>/dev/null' EXIT
for _ in $(seq 120); do grep -q "scrivania pronta" build/nas.log 2>/dev/null && break; sleep 1; done
fail=0
chk() { if [ "$2" = "$3" ]; then echo "OK    $1"; else echo "FALLITO $1 ($2 != $3)"; fail=1; fi; }
C="curl -sk -m 60 -u anna:uno"; U=https://127.0.0.1:8443/Prova
chk "PUT"      "$($C -X PUT --data-binary ciao $U/a.txt -o /dev/null -w '%{http_code}')" 201
chk "GET"      "$($C $U/a.txt)" ciao
chk "PROPFIND" "$($C -X PROPFIND -H 'Depth: 1' $U/ -o /dev/null -w '%{http_code}')" 207
chk "MKCOL"    "$($C -X MKCOL $U/S -o /dev/null -w '%{http_code}')" 201
chk "MOVE"     "$($C -X MOVE -H "Destination: $U/S/b.txt" $U/a.txt -o /dev/null -w '%{http_code}')" 201
chk "DELETE"   "$($C -X DELETE $U/S/b.txt -o /dev/null -w '%{http_code}')" 204
# Il kernel cancella questo file dopo una copia, lo cerca e lo rimette (`kfs::prova_cancellati`).
chk "file cancellato ritrovato nella copia" "$($C $U/Persi/lettera.txt)$(grep -c 'file cancellato ritrovato' build/nas.log)" "cara anna1"
chk "password sbagliata" "$(curl -sk -m 60 -u anna:no $U/ -o /dev/null -w '%{http_code}')" 401
chk "bruno non può usare WebDAV (403)" "$(curl -sk -m 60 -u bruno:due $U/ -o /dev/null -w '%{http_code}')" 403
# Regole di accesso delle cartelle (ACL di Kintsugi): carla scrive nella condivisione, ma non dove le regole lo vietano.
K="curl -sk -m 60 -u carla:tre"
st() { "$@" -o /dev/null -w '%{http_code}'; }
chk "carla scrive nella condivisione" "$(st $K -X PUT --data-binary c $U/c.txt)" 201
chk "carla non vede la cartella riservata" "$($K -X PROPFIND -H 'Depth: 1' $U/ | grep -c 'Solo-anna')" 0
chk "carla non la legge (404)" "$(st $K $U/Solo-anna/f.txt)" 404
chk "carla non ci scrive" "$(st $K -X PUT --data-binary c $U/Solo-anna/n.txt | grep -c '^40[349]')" 1
chk "carla legge dove può solo leggere" "$($K $U/Lettura/f.txt)" dentro
chk "carla non lo cambia (403)" "$(st $K -X PUT --data-binary c $U/Lettura/f.txt)" 403
chk "carla non ci crea file (403)" "$(st $K -X PUT --data-binary c $U/Lettura/n.txt)" 403
chk "carla non lo cancella (403)" "$(st $K -X DELETE $U/Lettura/f.txt)" 403
chk "anna crea un file nella cartella riservata" "$(st $C -X PUT --data-binary segreto $U/Solo-anna/n.txt)" 201
chk "carla non legge nemmeno quello nuovo (404)" "$(st $K $U/Solo-anna/n.txt)" 404
chk "anna sposta un file nella cartella in sola lettura" "$(st $C -X MOVE -H "Destination: $U/Lettura/c.txt" $U/c.txt)" 201
chk "carla ora lo legge soltanto (403)" "$(st $K -X PUT --data-binary x $U/Lettura/c.txt)" 403
# Limiti di spazio di Kintsugi: la cartella Stretta tiene 1000 byte, carla 3000 in tutto il volume.
B() { head -c "$1" /dev/zero | tr '\0' x; }
chk "nella cartella col limite ci sta" "$(B 900 | st $C -X PUT --data-binary @- $U/Stretta/a)" 201
chk "oltre il limite della cartella (507)" "$(B 200 | st $C -X PUT --data-binary @- $U/Stretta/b)" 507
chk "il file che c'era resta" "$($C $U/Stretta/a | wc -c)" 900
chk "spostarci dentro un file che non ci sta (507)" "$(B 500 | st $C -X PUT --data-binary @- $U/grande; st $C -X MOVE -H "Destination: $U/Stretta/g" $U/grande)" 201507
chk "carla scrive fino al suo limite" "$(B 2900 | st $K -X PUT --data-binary @- $U/di-carla)" 201
chk "carla oltre il suo limite (507)" "$(B 200 | st $K -X PUT --data-binary @- $U/di-carla2)" 507
chk "anna no" "$(B 5000 | st $C -X PUT --data-binary @- $U/di-anna)" 201
# Firewall acceso: una porta senza servizio non risponde (timeout, exit 28), non rifiuta (exit 7).
curl -s -m 6 http://127.0.0.1:8081/ >/dev/null 2>&1; chk "firewall: porta chiusa scartata (exit 28)" "$?" 28
# VPN server: il dispositivo abbinato («Prova», chiave [1; 32]) entra nel tunnel e raggiunge solo i servizi accesi.
VPN=$(cd ../wg && timeout 120 cargo run -q --example client -- 127.0.0.1:51821 2>/dev/null); echo "$VPN" | sed "s/^/      /"
echo "$VPN" | grep -q "FALLITO" && fail=1; echo "$VPN" | grep -q "443.*OK" || fail=1
if timeout 60 python3 scripts/nas-sftp-client.py bruno 2>&1 | grep -q '^RIFIUTATO'; then echo "OK    bruno non può usare SFTP"; else echo "FALLITO bruno SFTP"; fail=1; fi
if timeout 280 python3 scripts/nas-sftp-client.py | tail -1 | grep -q '^OK'; then echo "OK    SFTP (paramiko)"; else echo "FALLITO SFTP"; fail=1; fi
HN=$(timeout 120 python3 scripts/nas-hnet-client.py); echo "$HN" | grep -E "OK|FALLITO"
CODE=$(echo "$HN" | sed -n 's/^CODE //p')
sleep 2
if [ -n "$CODE" ] && grep -q "abbinamento in attesa: Intruso codice $CODE" build/nas.log; then echo "OK    HaikuNet: stesso codice sui due lati ($CODE)"; else echo "FALLITO HaikuNet: codice sul log"; fail=1; fi
echo "$HN" | grep -q '^OK$' || fail=1
kill $Q 2>/dev/null; wait $Q 2>/dev/null
bash scripts/build.sh >/dev/null 2>&1   # kernel normale di nuovo
exit $fail
