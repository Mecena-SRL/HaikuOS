#!/bin/sh
# Mette in $1 la pagina di Moviola: il programma compilato per il web, chi lo muove e i filmati di prova della cartella $2.
set -e
su=$(realpath "$1"); film=${2:+$(realpath "$2")}
cd "$(dirname "$0")"
RUSTFLAGS="-C target-feature=+simd128" cargo build -q --release --target wasm32-unknown-unknown
mkdir -p "$su"
cp pagina/* "$su/"
cp target/wasm32-unknown-unknown/release/moviola_web.wasm "$su/moviola.wasm"
[ -z "$film" ] || cp "$film"/*.mp4 "$su/"
