#!/usr/bin/env bash
# Dischi che non rispondono o sbagliano (docs/storage-atoms.md §4d), in QEMU, per NVMe e AHCI:
#   pausa   il disco tace oltre 5 s, poi torna: si azzera il controller e l'operazione riesce;
#   morto   il disco non torna: fuori servizio, e il sistema si avvia lo stesso;
#   errore  un settore dà errore di I/O una volta: l'errore si riporta, poi il disco funziona.
# NVMe: il disco si blocca col limite di banda di QEMU (molte richieste in volo), tolto via QMP.
# AHCI: il disco sta su nbd-lento.py, che risponde dopo 7 s (una volta o sempre). Il limite di banda
# qui non va: azzerando la porta QEMU aspetta le richieste rallentate e si bloccherebbe anche lui.
# Richiede build/haikuos.img.
set -uo pipefail
cd "$(dirname "$0")/.."
T=$(mktemp -d build/rec.XXXX); trap 'rm -rf "$T"' EXIT

one() { # $1 = nvme|ahci, $2 = pausa|morto|errore
  local k=$1 m=$2 d="$T/$1-$2" dev drv log nbd=
  log=build/rec-$k-$m.log; mkdir -p "$d"; rm -f "$log"
  cp --sparse=always build/haikuos.img "$d/boot.img"
  truncate -s 64M "$d/t.img"; python3 scripts/blk-area.py "$d/t.img" 2048 >/dev/null
  drv="file=$d/t.img,format=raw,if=none,id=t0,discard=unmap"
  case $m in
    errore) # la prima richiesta che tocca il settore 4096 (in piena area di prova) fallisce con EIO
      printf '[inject-error]\nevent = "none"\niotype = "write"\nerrno = "5"\nsector = "4096"\nonce = "on"\n' > "$d/dbg"
      drv="file=blkdebug:$d/dbg:$d/t.img,format=raw,if=none,id=t0,discard=unmap,werror=report,rerror=report" ;;
    *)
      if [ "$k" = nvme ]; then
        drv="$drv,throttling.bps-total=4096"
      else
        python3 scripts/nbd-lento.py "$d/nbd" "$d/t.img" 7 $([ $m = pausa ] && echo 1 || echo 0) & nbd=$!
        for _ in $(seq 1 50); do [ -S "$d/nbd" ] && break; sleep 0.1; done
        drv="file=nbd:unix:$PWD/$d/nbd,format=raw,if=none,id=t0"
      fi ;;
  esac
  dev=(-device nvme,serial=rec0,drive=t0)
  # AHCI: il disco sta sul secondo controller, così si prova anche che non conta solo il primo.
  [ "$k" = ahci ] && dev=(-device ahci,id=a0 -device ahci,id=a1 -device ide-hd,drive=t0,bus=a1.0)
  qemu-system-x86_64 -drive file="$d/boot.img",format=raw,if=ide,index=0,media=disk -drive "$drv" "${dev[@]}" \
    -m 512M -display none -device VGA,vgamem_mb=64 -no-reboot -serial file:"$log" \
    -qmp unix:"$d/qmp",server,nowait >"$d/qemu.err" 2>&1 &
  local pid=$! freed=0 held=0
  for _ in $(seq 1 900); do
    sleep 0.1
    # Lento dal primo messaggio del kernel, cioè dopo le letture di QEMU e del BIOS.
    if [ -n "$nbd" ] && [ $held = 0 ] && [ -s "$log" ]; then held=1; kill -USR1 $nbd; fi
    if [ -z "$nbd" ] && [ "$m" = pausa ] && [ $freed = 0 ] && grep -qF "non risponde" "$log" 2>/dev/null; then
      freed=1
      timeout 20 python3 - "$d/qmp" <<'PY'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw"); f.readline()
z = dict.fromkeys(["bps", "bps_rd", "bps_wr", "iops", "iops_rd", "iops_wr"], 0)
for c in ({"execute": "qmp_capabilities"}, {"execute": "block_set_io_throttle", "arguments": {"device": "t0", **z}}):
    f.write(json.dumps(c) + "\n"); f.flush(); f.readline()
PY
    fi
    grep -qE "\[ok\] framebuffer VBE con desktop|^\[PANIC|^\[ECCEZIONE\] sistema fermo" "$log" 2>/dev/null && break
    kill -0 $pid 2>/dev/null || break
  done
  # La risposta in ritardo (7 s) arriva col disco già fuori servizio: non deve toccare la memoria.
  [ -n "$nbd" ] && [ $m = morto ] && sleep 4
  kill -9 $pid $nbd 2>/dev/null; wait $pid $nbd 2>/dev/null
}

check() { # $1 = log, $2 = presente|assente, $3 = testo
  local r=assente; grep -qF -- "$3" "$1" && r=presente
  if [ $r = "$2" ]; then echo "OK    $(basename "$1" .log): $2: $3"; else echo "FALLITO $(basename "$1" .log): non $2: $3"; fail=1; fi
}

fail=0
for m in pausa morto errore; do
  one nvme $m & one ahci $m & wait
  for k in nvme ahci; do
    L=build/rec-$k-$m.log
    check $L presente "[blk] ${k}0:"
    check $L presente "[ok] framebuffer VBE con desktop"
    check $L assente "[PANIC"
    check $L assente "[ECCEZIONE]"
    [ $m = morto ] || check $L assente "dopo TRIM byte"
    case $m in
      pausa) check $L presente "$k: il disco non risponde"; check $L presente "[blk] ${k}0: area di prova"; check $L assente "fuori servizio" ;;
      morto) check $L presente "$k: disco fuori servizio"; check $L assente "verifica ok (" ;;
      errore) check $L presente "[errore] ${k}0: scrittura dell'area di prova fallita"; check $L presente "[blk] ${k}0: area di prova"; check $L assente "fuori servizio" ;;
    esac
  done
done
exit $fail
