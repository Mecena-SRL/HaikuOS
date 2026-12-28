#!/bin/bash
# Un gioco OpenGL vero sopra di noi, e la stessa partita rifatta sopra Mesa.
#   partite.sh registra NOME SECONDI comando…  gioca su di noi e tiene ogni chiamata in /tmp/partite/NOME.trace
#   partite.sh confronta NOME [OGNI]           la rifà su di noi e su llvmpipe: quanto differisce una foto ogni OGNI fotogrammi (100)
#   partite.sh misura NOME                     fotogrammi al secondo, uno dopo l'altro
# Vuole i pacchetti apitrace, xvfb, python3-numpy, python3-pil, e la libreria di `vkapi.sh` col suo manifesto (/tmp/vkapi/noi.json).
D=/tmp/partite; mkdir -p $D; che=$1; nome=$2; shift 2
export LIBGL_ALWAYS_SOFTWARE=1 SDL_AUDIODRIVER=dummy ALSOFT_DRIVERS=null VK_LOADER_DEBUG=none
su() { # su noi|mesa comando…, in uno schermo finto suo
  local v=(GALLIUM_DRIVER=llvmpipe); [ $1 = noi ] && v=(VK_DRIVER_FILES=${NOI:-/tmp/vkapi/noi.json} MESA_LOADER_DRIVER_OVERRIDE=zink); shift
  env "${v[@]}" xvfb-run -a -s "-screen 0 ${MISURA:-1280x720}x24 -noreset" timeout -k 2 ${SECONDI:-900} "$@"
}
case $che in
  registra) SECONDI=$1; shift; rm -f $D/$nome.trace; su noi apitrace trace --api=${API:-gl} -o $D/$nome.trace "$@" > $D/$nome.log 2>&1; ls -s --block-size=M $D/$nome.trace;;
  misura) for chi in noi mesa; do echo "$chi: $(su $chi glretrace --headless -b $D/$nome.trace 2>&1 | tail -1)"; done;;
  confronta)
    for chi in noi mesa; do rm -rf $D/$nome-$chi; mkdir $D/$nome-$chi; su $chi glretrace --call-nos=0 --snapshot-prefix=$D/$nome-$chi/ --snapshot-interval=${1:-100} $D/$nome.trace > $D/$nome-$chi.log 2>&1; done
    python3 - $D/$nome <<'P'
import sys, os, numpy as np
from PIL import Image
for f in sorted(os.listdir(sys.argv[1] + '-noi')):
    a, b = [np.asarray(Image.open(f'{sys.argv[1]}-{chi}/{f}').convert('RGB')).astype(np.int16) for chi in ('noi', 'mesa')]
    d = np.abs(a - b).max(2)
    print(f, f'uguali {(d == 0).mean():.1%}, fino a 4 su 255 {(d <= 4).mean():.2%}, oltre 16 {(d > 16).mean():.3%}, oltre 64 {(d > 64).mean():.4%}')
P
    ;;
esac
