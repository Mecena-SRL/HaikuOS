#!/bin/sh
# Mette in $1 la pagina di Moviola: il programma compilato per il web, chi lo muove e i filmati di prova della cartella $2.
set -e
su=$(realpath "$1"); film=${2:+$(realpath "$2")}
cd "$(dirname "$0")"
# I percorsi di chi compila non finiscono nella pagina.
RUSTFLAGS="-C target-feature=+simd128 --remap-path-prefix=$(realpath ../../..)=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$(rustc --print sysroot)=rust" cargo build -q --release --target wasm32-unknown-unknown
mkdir -p "$su"
cp pagina/* "$su/"
cp target/wasm32-unknown-unknown/release/moviola_web.wasm "$su/moviola.wasm"
[ -z "$film" ] || cp "$film"/*.mp4 "$su/"
