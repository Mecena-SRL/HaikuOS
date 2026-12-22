#!/usr/bin/env bash
# Compila ogni crate puro (lib con no_std) per più architetture: x86 a 64 e 32 bit,
# ARM a 64 e 32 bit. Così un protocollo o un atomo scritto una volta resta lo stesso codice
# ovunque (docs/hardware-vocabulary.md). Uso: tools/check-archs.sh [crate...]
# Target richiesti: rustup target add x86_64-unknown-none i686-unknown-linux-gnu \
#   aarch64-unknown-none thumbv7em-none-eabi
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
TARGETS=(x86_64-unknown-none i686-unknown-linux-gnu aarch64-unknown-none thumbv7em-none-eabi)
# Kernel x86-64 senza SSE (soft-float): la crittografia deve usare l'implementazione software, con le
# stesse opzioni del kernel (x86/kernel/.cargo/config.toml).
export CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS='--cfg sha2_backend="soft" --cfg aes_force_soft --cfg polyval_force_soft --cfg poly1305_force_soft --cfg chacha20_force_soft --cfg curve25519_dalek_backend="serial"'
# Crate solo per l'host: dipendono da librerie che richiedono un sistema operativo.
EXCLUDED=" tls "   # ring e getrandom
# Opzioni per crate: il simulatore compila senza std solo i moduli puri.
opts() { case "$1" in sim) echo "--no-default-features" ;; esac; }
if [ $# -gt 0 ]; then
  CRATES=("$@")
else
  CRATES=()
  for d in */; do
    d=${d%/}
    [[ "$EXCLUDED" == *" $d "* ]] && continue
    [ -f "$d/Cargo.toml" ] && [ -f "$d/src/lib.rs" ] && grep -q "no_std" "$d/src/lib.rs" && CRATES+=("$d")
  done
fi
fail=0
printf "%-12s" "crate"; for t in "${TARGETS[@]}"; do printf " %-24s" "$t"; done; echo
for c in "${CRATES[@]}"; do
  printf "%-12s" "$c"
  for t in "${TARGETS[@]}"; do
    # shellcheck disable=SC2046
    if cargo build -q --lib --manifest-path "$c/Cargo.toml" --target "$t" $(opts "$c") >/dev/null 2>&1; then
      printf " %-24s" "OK"
    else
      printf " %-24s" "FALLITO"; fail=1
    fi
  done
  echo
done
echo "Esclusi (solo host):$EXCLUDED"
exit $fail
