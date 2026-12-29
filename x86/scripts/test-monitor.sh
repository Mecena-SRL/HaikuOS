#!/usr/bin/env bash
# Monitor attività (docs/monitor.md): il comando `monitor tutto` nel sistema vero. I conti devono tornare con quanto hanno
# lavorato i core, e la Calcolatrice non deve pesare su servizi che non usa. Stampa le misure: serve anche a chi ottimizza.
# Uso: test-monitor.sh [app da aprire prima...]   (richiede build/haikuos.img)
set -euo pipefail
cd "$(dirname "$0")/.."
log=build/monitor.log
rm -f build/monitor.img; truncate -s 64M build/monitor.img
passi=("wait:[desk] scrivania pronta" key:ret sleep:4)
for a in "${@:-calcolatrice}" terminale; do passi+=(key:meta_l "type:$a" key:ret sleep:3); done
QEMU_DRIVES="-snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -drive file=build/monitor.img,format=raw,if=ide,index=1,media=disk" \
  python3 scripts/qemu-ui.py $log "${passi[@]}" "type:monitor tutto -s" key:ret "wait:RICHIESTE/S  " sleep:1
rm -f build/monitor.img
python3 - $log <<'P'
import re, sys
t = open(sys.argv[1], errors="replace").read()
t = t[t.index("Monitor attività di HaikuOS"):].replace("\r", "")
print(t[: t.index("\n[") if "\n[" in t else None])
conti, core = (int(n.replace(".", "")) for n in re.search(r"Sui conti (\S+) µs, i core ne hanno lavorati (\S+)\.\n", t).groups())
assert abs(conti - core) <= core * 0.005, f"i conti non tornano: {conti} contro {core} µs"
righe = [re.split(r"  +", r) for r in t.split("µS AL SECONDO")[1].split("\n\n")[0].splitlines()]
testa = righe[0][1:]
for r in righe[1:]:
    if r[0] == "Calcolatrice":
        d = dict(zip(testa, r[1:]))
        assert d["SUO"] != "-" and d["KERNEL"] != "-", "la Calcolatrice non lavora?"
        assert all(d.get(x, "-") == "-" for x in ("RETE", "SUONO", "IA", "MESSAGGI", "VPN", "NAS", "MK-RETE", "MK-AUDIO")), f"la Calcolatrice pesa dove non c'entra: {d}"
print("test-monitor: ok")
P
