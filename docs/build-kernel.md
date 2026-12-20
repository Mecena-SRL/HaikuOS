# Compilare e provare il kernel x86

Nell'ambiente cloud (Ubuntu, Rust stable) il kernel compila e parte in QEMU con questi passi.
Il solo pezzo che mancava era il target Rust `x86_64-unknown-none` (errore «can't find crate for `core`»).

```sh
rustup target add x86_64-unknown-none
apt-get update && apt-get install -y qemu-system-x86   # nasm, objcopy, python3 ci sono già
cd x86
bash scripts/build.sh          # ~1,5 min, crea build/haikuos.img
bash scripts/test-qemu.sh      # avvia in QEMU headless e verifica le righe [ok]
```

Gli altri `x86/scripts/test-*.sh` si lanciano allo stesso modo dopo `build.sh`.
Senza `apt-get update` prima, `apt-get install` non trova `qemu-system-x86`.
