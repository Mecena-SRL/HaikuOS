#!/usr/bin/env bash
# Modelli linguistici (docs/modelli-linguistici.md): un modellino vero (llm/tests/prova.gguf) risponde come
# llama.cpp all'avvio, poi si scarica dall'host, si apre dal disco e risponde mentre la scrivania disegna.
# 1) solo processore, due core; 2) con una scheda 3D (virgl, Xvfb e Mesa nell'host): stesse parole anche da lei.
# `--vero file.gguf [RAM]`: col kernel già pronto, solo un modello vero scaricato a parte (lento: senza KVM minuti).
# `--no-build`: il kernel c'è già (KERNEL_FEATURES=prova-llm scripts/build.sh).
set -uo pipefail
vero=""
[ "${1:-}" = --vero ] && vero=$(realpath "$2")
cd "$(dirname "$0")/.."
[ "${1:-}" = --no-build ] || [ -n "$vero" ] || KERNEL_FEATURES=prova-llm bash scripts/build.sh >build/llm-build.log 2>&1 || { echo "FALLITO build"; tail -5 build/llm-build.log; exit 1; }
fail=0
check() { if grep -qF -- "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -qF -- "$2" "$1"; then echo "FALLITO presente: $2"; grep -F -- "$2" "$1" | head -3; fail=1; else echo "OK    assente: $2"; fi; }
boot() { # $1 = log, resto = opzioni
  local log=$1; shift
  rm -f "$log" build/llm-disk.img && truncate -s "${DISCO:-3G}" build/llm-disk.img
  python3 scripts/llm-server.py 8099 "${vero:-../llm/tests/prova.gguf}" >"$log.sito" 2>&1 &
  local site=$!
  timeout "${TEMPO:-300}" qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
    -drive file=build/llm-disk.img,format=raw,if=ide,index=1,media=disk,snapshot=off -m "${RAM:-1G}" -smp "${CORE:-2}" -no-reboot \
    -netdev user,id=n0 -device virtio-net-pci,netdev=n0 -serial file:"$log" "$@" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 1 $((${TEMPO:-300} * 2 - 20))); do
    grep -qF -e "] modello dalla rete" -e "] modello dal disco" -e "[PANIC]" -e "[ECCEZIONE]" "$log" 2>/dev/null && break
    sleep 0.5
  done
  kill $pid $site 2>/dev/null; wait $pid $site 2>/dev/null
  grep -aF -e "modello" -e "scheda " "$log" | head -40
}
if [ -n "$vero" ]; then
  RAM=${3:-2G} CORE=4 DISCO=8G TEMPO=${TEMPO:-1500}
  L=build/llm-vero.log
  boot $L -display none -cpu max
  check $L "[ok] modello dalla rete: scaricato, aperto, risponde, tolto"
  absent $L "[ERRORE] modello"
  absent $L "[PANIC]"
  rm -f build/llm-disk.img
  exit $fail
fi
echo "--- 1: processore ---"
L=build/llm1.log
boot $L -display none -cpu max
check $L "[ok] modello di prova: 32 parole giuste"
check $L "[modello] prova.gguf scaricato e verificato"
check $L "[ok] modello dalla rete: scaricato, aperto, risponde, tolto"
absent $L "[ERRORE] modello"
absent $L "[PANIC]"
if grep -q "bytes=0-" $L.sito && [ "$(grep -c /modello $L.sito)" -ge 2 ]; then echo "OK    linea caduta, collegamento chiesto di nuovo"; else echo "FALLITO linea caduta"; fail=1; fi

echo "--- 2: scheda 3D ---"
own=""
if [ -z "${DISPLAY:-}" ]; then
  Xvfb :97 -screen 0 1280x1024x24 >/dev/null 2>&1 & own=$!
  export DISPLAY=:97; sleep 1
fi
L=build/llm2.log
LIBGL_ALWAYS_SOFTWARE=1 boot $L -display gtk,gl=on -device VGA,vgamem_mb=16 -device virtio-gpu-gl-pci
[ -n "$own" ] && kill $own 2>/dev/null
check $L "anche dalla scheda"
check $L "[ok] modello dalla rete: scaricato, aperto, risponde, tolto"
absent $L "[ERRORE] modello"
absent $L "[PANIC]"
rm -f build/llm-disk.img
exit $fail
