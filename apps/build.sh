#!/bin/sh
# Compila le app fuori dal kernel per x86-64 e ARM64 in apps/bin/ (le includono i kernel).
set -e
cd "$(dirname "$0")"
for app in ciao punto calc; do
    for t in x86_64 aarch64; do
        (cd "$app" && cargo build -q --release --target "$t-unknown-none")
        cp "$app/target/$t-unknown-none/release/$app" "bin/$app-$t.elf"
    done
done
# Programma Linux senza libc (stesso file su Linux e su HaikuOS col cuscinetto): serve binutils.
as linux/ciao.s -o linux/ciao.o
ld -T linux/linux.ld --build-id=none -z noexecstack linux/ciao.o -o bin/linux-ciao-x86_64.elf
rm linux/ciao.o
