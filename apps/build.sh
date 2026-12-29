#!/bin/sh
# Compila le app fuori dal kernel per x86-64 e ARM64 in apps/bin/ (le includono i kernel).
set -e
cd "$(dirname "$0")"
# PIE (ASLR) e CFI: x86-64 con `endbr64` (IBT), ARM64 con BTI e PAC sugli indirizzi di ritorno.
# Le opzioni -Z servono il compilatore stabile con RUSTC_BOOTSTRAP (solo per le app).
x86="-C relocation-model=pie -Zcf-protection=branch"
arm="-C relocation-model=pie -Zbranch-protection=bti,pac-ret -Cunsafe-allow-abi-mismatch=branch-protection"
for app in ciao punto calc orologio dizionario calendario contatti posta telefono strumenti-iso testo foto musica anteprima archivi; do
    for t in x86_64 aarch64; do
        if [ "$t" = x86_64 ]; then f="$x86"; else f="$arm"; fi
        # Archivi: AES senza istruzioni vettoriali (le app isolate sono senza virgola mobile), e solo x86-64:
        # ARM64 tiene le app in pagine troppo piccole per lui.
        if [ "$app" = archivi ]; then [ "$t" = aarch64 ] && continue; f="$f --cfg aes_force_soft"; fi
        # Telefono: la voce cifrata, stessa ragione.
        if [ "$app" = telefono ]; then f="$f --cfg poly1305_force_soft --cfg chacha20_force_soft"; fi
        # Con `alloc` su ARM64 la libreria già pronta non è PIC: si ricompila (`rustup component add rust-src`).
        std=""
        if [ "$t" = aarch64 ] && grep -q "extern crate alloc" "$app/src/main.rs"; then std="-Zbuild-std=core,alloc"; fi
        # Anche l'ordinamento di `core` (Musica) porta con sé tabelle non PIC.
        if [ "$t" = aarch64 ] && grep -q "sort_unstable" "$app/src/main.rs"; then std="-Zbuild-std=core,alloc"; fi
        (cd "$app" && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$f" cargo build -q --release --target "$t-unknown-none" $std)
        cp "$app/target/$t-unknown-none/release/$app" "bin/$app-$t.elf"
    done
done
# Kernel a 32 bit: la stessa `ciao` in ELF32 (il bersaglio Linux fa da «i686 nudo», con ld).
(cd ciao && CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_LINKER=ld \
    RUSTFLAGS="$x86 -C linker-flavor=ld -C link-arg=-melf_i386" cargo build -q --release --target i686-unknown-linux-gnu)
cp ciao/target/i686-unknown-linux-gnu/release/ciao bin/ciao-i686.elf
# App di prova per le app grandi: solo x86-64 (ARM64 tiene le app dentro una statica).
(cd grande && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release --target x86_64-unknown-none)
cp grande/target/x86_64-unknown-none/release/grande bin/grande-x86_64.elf
# Monitor attività: solo x86-64, dove il kernel misura.
(cd monitor && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release --target x86_64-unknown-none)
cp monitor/target/x86_64-unknown-none/release/monitor bin/monitor-x86_64.elf
# App di prova per la superficie di pixel: solo x86-64.
(cd pixel && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release --target x86_64-unknown-none)
cp pixel/target/x86_64-unknown-none/release/pixel bin/pixel-x86_64.elf
# App di prova per i thread chiesti dall'app (`thread.rs`): solo x86-64.
(cd fili && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release --target x86_64-unknown-none)
cp fili/target/x86_64-unknown-none/release/fili bin/fili-x86_64.elf
# Il gestore della macchina virtuale: solo x86-64, processo grande del kernel.
(cd vm && RUSTC_BOOTSTRAP=1 cargo build -q --release)
cp vm/target/x86_64-scrivania/release/vm bin/vm-x86_64.elf
# App di prova per il suono (`kit.rs`): solo x86-64.
(cd suono && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release --target x86_64-unknown-none)
cp suono/target/x86_64-unknown-none/release/suono bin/suono-x86_64.elf
# La finestra File del sistema nelle app GTK 3: una libreria Linux senza libc.
(cd hgtk && cargo build -q --release --target x86_64-unknown-linux-gnu)
cp hgtk/target/x86_64-unknown-linux-gnu/release/libhgtk.so bin/hgtk-x86_64.so
# Anche per i programmi a 32 bit (`rustup target add i686-unknown-linux-gnu`).
(cd hgtk && RUSTFLAGS="-Clinker-flavor=ld -Clink-arg=-melf_i386" cargo build -q --release --target i686-unknown-linux-gnu)
cp hgtk/target/i686-unknown-linux-gnu/release/libhgtk.so bin/hgtk-i386.so
# L'officina delle app Linux: un programma Linux nostro (`rustup target add x86_64-unknown-linux-musl`).
(cd officina && cargo build -q --release --target x86_64-unknown-linux-musl)
gzip -9nc officina/target/x86_64-unknown-linux-musl/release/officina > bin/officina-x86_64.gz
# I PDF di Anteprima: solo x86-64, con la virgola mobile vera.
(cd pagine && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86 --cfg aes_force_soft" cargo build -q --release -Zjson-target-spec --target ../scrivania/x86_64-scrivania.json -Zbuild-std=core,alloc -Zbuild-std-features=compiler-builtins-mem)
cp pagine/target/x86_64-scrivania/release/pagine bin/pagine-x86_64.elf
# Haiku Studio isolato: solo x86-64 (ha bisogno di 16 MB di spazio: l'heap grande del kernel).
(cd studio && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release --target x86_64-unknown-none)
cp studio/target/x86_64-unknown-none/release/studio bin/studio-x86_64.elf
# I giochi in finestra: con la virgola mobile vera, come la scrivania.
for g in scacchi carte wilkanoid ottone kart avventura flipper taverna citta dos-finestra console; do
    (cd $g && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release -Zjson-target-spec --target ../scrivania/x86_64-scrivania.json -Zbuild-std=core,alloc -Zbuild-std-features=compiler-builtins-mem)
    n=${g%-finestra} # dos-finestra si chiama dos
    cp $g/target/x86_64-scrivania/release/$n bin/$n-x86_64.elf
done
# Proiettore: come i giochi, coi codec di sistema.
(cd proiettore && RUSTC_BOOTSTRAP=1 RUSTFLAGS="$x86" cargo build -q --release -Zjson-target-spec --target ../scrivania/x86_64-scrivania.json -Zbuild-std=core,alloc -Zbuild-std-features=compiler-builtins-mem)
cp proiettore/target/x86_64-scrivania/release/proiettore bin/proiettore-x86_64.elf
# Programma Linux senza libc (stesso file su Linux e su HaikuOS col cuscinetto): serve binutils.
for p in "ciao -T linux/linux.ld" muro eco vettori coro; do
    set -- $p
    as "linux/$1.s" -o linux/p.o
    ld $2 $3 --build-id=none -s -z noexecstack linux/p.o -o "bin/linux-$1-x86_64.elf"
done
# Lo stesso, a 32 bit.
as --32 linux/vecchio.s -o linux/p.o
ld -m elf_i386 --build-id=none -s -z noexecstack linux/p.o -o bin/linux-vecchio-i386.elf
# La pagina dell'ora che ogni programma Linux trova in memoria (`Session::clock`): 4096 byte giusti.
as linux/vdso.s -o linux/p.o
ld -shared -soname linux-vdso.so.1 --hash-style=both -T linux/vdso.ld --build-id=none -z noexecstack -z max-page-size=4096 linux/p.o -o bin/linux-vdso-x86_64.elf
objcopy --strip-section-headers bin/linux-vdso-x86_64.elf
rm linux/p.o
# La libreria C dei programmi Windows e quella delle finestre, a 64 e a 32 bit (`rustup target add x86_64-pc-windows-gnu
# i686-pc-windows-gnu`, pacchetto `gcc-mingw-w64`).
for l in hcrt huser; do
    (cd $l && RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C link-args=-nostartfiles -C link-self-contained=no" cargo build -q --release --target x86_64-pc-windows-gnu)
    cp $l/target/x86_64-pc-windows-gnu/release/$l.dll bin/$l-x86_64.dll
    (cd $l && RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C link-args=-nostartfiles -C link-self-contained=no -C link-args=-Wl,--kill-at,--enable-stdcall-fixup" cargo build -q --release --target i686-pc-windows-gnu)
    cp $l/target/i686-pc-windows-gnu/release/$l.dll bin/$l-i686.dll
done
# Caricatore e libreria di sistema dei programmi del Mac: un programma Linux nostro senza libc.
(cd hmac && RUSTFLAGS="-C relocation-model=pie -C target-feature=+crt-static -C link-args=-nostartfiles -C link-args=-nostdlib -C link-args=-static-pie" cargo build -q --release --target x86_64-unknown-linux-gnu)
python3 - hmac/target/x86_64-unknown-linux-gnu/release/hmac bin/hmac-x86_64.z <<'PY'
# Compresso a pezzi da 64 KB: li scioglie `cushion/src/lib.rs`.
import struct, sys, zlib
d = open(sys.argv[1], 'rb').read()
def z(b): c = zlib.compressobj(9, 8, -15); return c.compress(b) + c.flush()
p = [z(d[i:i + 65536]) for i in range(0, len(d), 65536)]
at = [8 + 4 * len(p)]
for x in p: at.append(at[-1] + len(x))
open(sys.argv[2], 'wb').write(struct.pack('<%dI' % (len(at) + 1), len(d), *at) + b''.join(p))
PY
# I programmi di prova del Mac (pacchetti `clang` e `lld`), per Intel e per Apple Silicon: gli header sono nostri (`mac/mac.h`),
# uno solo con tutti i nomi.
h=$(mktemp -d)
for n in ctype errno locale math setjmp signal stdio stdlib string time wchar; do echo '#include "mac.h"' > "$h/$n.h"; done
for n in cstdio cstring exception typeinfo windows.h; do echo '#include "cpp.h"' > "$h/$n"; done
# Al linker basta sapere come si chiamano le librerie.
tbd() { printf -- '--- !tapi-tbd\ntbd-version: 4\ntargets: [ x86_64-macos, arm64-macos ]\ninstall-name: %s\n...\n' "$1"; }
tbd /usr/lib/libc++.1.dylib > "$h/libc++.tbd"; tbd /System/Library/Frameworks/AppKit.framework/Versions/C/AppKit > "$h/AppKit.tbd"
for a in x86_64 arm64; do
    lega() { ld64.lld -arch $a -platform_version macos 11.0 11.0 -undefined dynamic_lookup -x $2 "$h/p.o" -o "bin/mac-$1-$a"; }
    for p in "libc win/libc.c" "sistema mac/sistema.c -fixup_chains" "apple mac/apple.c" "oggetti mac/oggetti.m" "foundation mac/foundation.m" "comandi mac/comandi.m $h/AppKit.tbd"; do
        set -- $p
        clang -target $a-apple-macos11 -fblocks -Os -ffreestanding -fno-builtin -nostdlibinc -I "$h" -I mac -w -c "$2" -o "$h/p.o"
        lega "$1" "$3"
    done
    # Il C++: le eccezioni con la stessa prova di Windows, il resto con la nostra.
    for p in "eccezioni win/cpp.cpp" "cpp mac/cpp.cpp"; do
        set -- $p
        clang++ -target $a-apple-macos11 -std=c++17 -Os -fno-builtin -nostdlibinc -nostdinc++ -I "$h" -I mac -w -c "$2" -o "$h/p.o"
        lega "$1" "-fixup_chains $h/libc++.tbd"
    done
done
rm -r "$h"
