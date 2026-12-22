#!/bin/sh
# Scarica dalle raccolte CC0 solo le registrazioni che servono a fai.py: raccolte.sh CARTELLA
set -e
mkdir -p "$1" && cd "$1"
prendi() { # indirizzo, versione, percorsi...
    d=$(basename "$1"); v=$2
    git clone -q --filter=blob:none --no-checkout "https://github.com/$1" "$d"
    shift 2
    git -C "$d" -c gc.auto=0 checkout -q "$v" -- "$@"
}
prendi sgossner/VCSL c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e 'Chordophones/Zithers/Grand Piano, Steinway B/Sus' 'Idiophones/Struck Idiophones/Claps' \
    'Idiophones/Struck Idiophones/Shaker, Small' 'Idiophones/Struck Idiophones/Tambourine 1' 'Idiophones/Struck Idiophones/Cowbells'
prendi sgossner/VSCO-2-CE 440300901dfe9275fd84e0b7763af1f8443ae62e \
    'Strings/Cello Section/susvib' 'Strings/Viola Section/susvib' 'Strings/Violin Section/susVib' Woodwinds/Flute/susvib
prendi sfzinstruments/karoryfer.shinyguitar 57243cca85277dbcc120ce17c6178032f93c80f3 Samples/acoustic
prendi sfzinstruments/karoryfer.black-and-blue-basses 6e7d674cdb41be7a54dbccb15472401ad01099b9 'Samples/darkblack/reg/*_mf_*' 'Samples/darkblack/reg/*_f_*'
prendi sfzinstruments/virtuosity_drums 9f04cf9a734527edfbb0a4eee1f674e45bbf71bc \
    $(for m in oh kickmic snaremic room; do for p in kick snare hh ltom htom crash ride; do echo "Samples/$m/$p"; done; done)
