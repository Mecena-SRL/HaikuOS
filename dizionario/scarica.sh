#!/bin/sh
# Porta il file del Dizionario nella cartella data: dalla nostra release «dizionario-N» (N in VERSIONE),
# se manca lo rifà dalle fonti fisse (licenze in docs/dizionario.md). Deve coincidere con l'impronta di
# sistema/grandi.txt. Se non ci riesce avvisa e basta: l'immagine esce senza, con le poche parole di bordo.
# `scarica.sh CARTELLA rifai` salta la release (è come la si fa).
dest=${1:-modelli}
qui=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$dest"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
file=$dest/dizionario.hdz
giusto() { grep -qxF "$(python3 "$qui/../x86/scripts/grandi.py" riga "$file" 2>/dev/null)" "$qui/../sistema/grandi.txt"; }
prendi() { # nome url sha256
  curl -fsSL --retry 4 --retry-delay 30 --retry-all-errors --max-time 600 -o "$tmp/$1" "$2" &&
    echo "$3  $tmp/$1" | sha256sum -c -
}
rifai() {
  omw=https://raw.githubusercontent.com/omwn/omw-data/406bf83b3c507a3d1f26e88252d5d66893fd36bf/wns
  prendi it-dictionary.json https://huggingface.co/datasets/snizio/parsed-italian-wiktionary/resolve/0e04898d04594dabfafb6f5e018a3f42452e53c2/it-dictionary.json \
    fe276f338b6bd3e2a94b9e520f44c7e3a583beecb1b0cf9c8295a4c2dd2645b9 &&
  prendi wn-data-ita.tab $omw/ita/wn-data-ita.tab 251ac0097ef81a7ed0d283f6852953106a37dbb8c1b9f93d87079641c271eafa &&
  prendi wn-data-eng.tab $omw/eng/wn-data-eng.tab d1409d88addcdb890b1606dd280b558cca4258b1f33bd580d54ed949daad1ede &&
  python3 -I "$qui/fai.py" tutto "$tmp" "$file"
}
if [ "$2" != rifai ]; then
  curl -fsSL --retry 3 --max-time 600 -o "$file" \
    "https://github.com/Mecena-SRL/HaikuOS/releases/download/dizionario-$(cat "$qui/VERSIONE")/dizionario.hdz" && giusto && exit 0
fi
rifai && giusto && exit 0
rm -f "$file"
echo "::warning::il file del Dizionario non c'è: l'immagine esce senza"
