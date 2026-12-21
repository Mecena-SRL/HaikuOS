#!/bin/sh
# Banco di prova: File, Carta, Officina e Musica di giorno, di sera, strette e sul telefono, in una tavola.
# Uso: design/banco/fai.sh [cartella della tavola]. Da rifare dopo ogni scelta sui mattoni dell'interfaccia.
set -e
cd "$(dirname "$0")/../.."
v=design/banco/vere
mkdir -p $v/giorno $v/sera $v/telefono "${1:-/tmp/banco}"
(cd desk && cargo build --release --example preview -q 2>/dev/null)
p=desk/target/release/examples/preview
HAIKU_HOUR=12 $p 2560 1600 $v/giorno banco 2>/dev/null
# Il foglio e il fascicolo: la tavola 16 del manuale (design/manuale/manuale.html) usa queste foto.
HAIKU_HOUR=12 $p 2560 1600 $v/giorno foglio 2>/dev/null
HAIKU_HOUR=12 $p 2560 1600 $v/giorno fascicolo 2>/dev/null
# I menu (tasto destro, isola dell'app) per la tavola dei testi e la tavola 15.
HAIKU_HOUR=12 $p 2560 1600 $v/giorno menu 2>/dev/null
HAIKU_HOUR=12 $p 2560 1600 $v/giorno menu_isola 2>/dev/null
# I controlli (tasti, campi, selettori), la scrittura (cursore, selezione, Cerca), il puntatore e i trascinamenti.
for s in settings impostazioni_pagine proprieta dischi_nuova password installa calcolatrice kate documenti appunti konsole puntatore porta costruttore music regolazioni player stato overlays isole_basso cartellini apertura; do HAIKU_HOUR=12 $p 2560 1600 $v/giorno $s 2>/dev/null; done
for s in banco apertura; do HAIKU_HOUR=22 $p 2560 1600 $v/sera $s 2>/dev/null; done
HAIKU_HOUR=12 HAIKU_TOUCH=1 HAIKU_SCALE=2 $p 768 1560 $v/telefono banco 2>/dev/null
# Moviola c'è solo nella vecchia scrivania creativa (si legge soltanto, non si tocca).
mkdir -p $v/moviola
(cd creative-desk && cargo build --release --example preview -q 2>/dev/null)
creative-desk/target/release/examples/preview 2560 1600 $v/moviola moviola 2>/dev/null
PAGINA=design/banco/banco.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
# I testi del sistema vero contro la regola (Ivan 21/12/2026: coerenza di misure, pesi, colori, curve).
PAGINA=design/banco/testi.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
# Tasti, campi e selettori del sistema vero contro le tavole 13 e 14 (famiglia 3, i controlli).
PAGINA=design/banco/controlli.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
# Cursore, selezione, Cerca e Sostituisci del sistema vero contro la regola (famiglia 4, scrivere).
PAGINA=design/banco/editor.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
# Le forme del puntatore e i trascinamenti del sistema vero contro la regola (famiglia 5).
PAGINA=design/banco/puntatore.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
# Musica, video, Regolazioni, anteprima rapida e Moviola contro la regola (famiglia 6, i player).
PAGINA=design/banco/player.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
# Barra in alto, Regolazioni, Foglio del giorno, blocco, Indice e Cerca, Alt+Tab, Attività, Orizzonte (famiglia 7, il sistema).
PAGINA=design/banco/sistema.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
# L'Indice grande non da Mac: tre proposte sopra la scrivania vera (Ivan 21/12/2026).
PAGINA=design/banco/indice-grande.html OUT="${1:-/tmp/banco}" node design/manuale/foto.js 2
