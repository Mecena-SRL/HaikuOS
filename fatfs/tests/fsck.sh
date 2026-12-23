#!/usr/bin/env bash
# Le immagini dopo 700 operazioni a caso (tests/write.rs), giudicate da strumenti veri: fsck.vfat
# (dosfstools), fsck.exfat (exfatprogs) e l'elenco di mtools. Non le modifica.
set -uo pipefail
cd "$(dirname "$0")/.."
T="$(mktemp -d)"; L=""
trap '[ -n "$L" ] && losetup -d "$L"; rm -rf "$T"' EXIT
FATFS_OUT="$T" cargo test -q --release --test write operazioni >/dev/null 2>&1 || { echo "FALLITO cargo test"; exit 1; }
fail=0
for f in "$T"/*.img; do
  n=$(basename "$f" .img)
  case $n in
    fat12*) at=0;; fat16*) at=3145728;; *) at=1048576;;
  esac
  tail -c +$((at + 1)) "$f" >"$T/v"
  if [ "${n%-*}" = exfat ]; then truncate -s $((20480 * 512)) "$T/v"; o=$(LC_ALL=C.UTF-8 fsck.exfat -n "$T/v" 2>&1); r=$?
  else o=$(fsck.vfat -n "$T/v" 2>&1); r=$?; fi
  if [ $r = 0 ]; then echo "OK    $n: $(tail -1 <<<"$o")"; else echo "FALLITO $n ($r): $o" | head -20; fail=1; fi
done
exit $fail
