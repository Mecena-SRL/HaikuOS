#!/bin/sh
# Banco di prova: fotografa il sistema vero e rifà le tavole che lo confrontano con la regola.
# Uso: design/banco/fai.sh [cartella delle tavole]. Da rifare dopo ogni scelta sui mattoni dell'interfaccia.
set -e
cd "$(dirname "$0")/../.."
v=design/banco/vere
out=${1:-/tmp/banco}
mkdir -p $v/giorno $v/sera $v/telefono $v/moviola $v/creative "$out"
(cd desk && cargo build --release --example preview -q 2>/dev/null)
p=desk/target/release/examples/preview
# Ora, cartella e scena, quattro alla volta. Foglio, fascicolo, menu e apricon servono anche alle tavole 15 e 16 del manuale.
{
  for s in banco foglio fascicolo menu menu_isola apricon settings impostazioni_pagine proprieta dischi_nuova password \
    installa calcolatrice kate documenti appunti konsole campi puntatore porta costruttore music regolazioni player stato \
    overlays giorno blocco indice isole_basso cartellini apertura; do echo "12 giorno $s"; done
  for s in banco apertura; do echo "22 sera $s"; done
} | xargs -P4 -L1 sh -c 'HAIKU_HOUR=$0 '$p' 2560 1600 '$v'/$1 $2 2>/dev/null'
HAIKU_HOUR=12 HAIKU_TOUCH=1 HAIKU_SCALE=2 $p 768 1560 $v/telefono banco 2>/dev/null
# Moviola e Diapason ci sono solo nella vecchia scrivania creativa (si legge soltanto, non si tocca).
(cd creative-desk && cargo build --release --example preview -q 2>/dev/null)
creative-desk/target/release/examples/preview 2560 1600 $v/moviola moviola 2>/dev/null
creative-desk/target/release/examples/preview 2560 1600 $v/creative diapason-editor 2>/dev/null
# Le tavole: le app oggi e domani, Diapason coi giri, il linguaggio delle app, le app del banco, i testi, i controlli, scrivere, il puntatore, i player, il sistema, l'Indice aperto.
printf '%s\n' app-oggi app-domani diapason linguaggio banco testi controlli editor puntatore player sistema indice-grande |
  OUT="$out" xargs -P4 -I% env PAGINA=design/banco/%.html node design/manuale/foto.js 2
