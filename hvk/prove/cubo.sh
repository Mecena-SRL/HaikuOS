#!/bin/bash
# Il cubo di prova di Khronos (vkcube) col nostro Vulkan e con quello di Mesa: gli stessi fotogrammi devono dare la stessa fotografia, a
# meno di qualche pixel sui bordi. Poi in una finestra di Wayland, dove basta che arrivi in fondo. Prima `vkapi.sh`, che compila la
# libreria. Vuole vulkan-tools, xvfb, weston, gdb, ffmpeg, python3-numpy.
D=/tmp/cubo; mkdir -p $D; rm -f $D/*.rgb; chmod 700 $D
Xvfb :87 -screen 0 640x640x24 2>/dev/null & X=$!
XDG_RUNTIME_DIR=$D weston --backend=headless --renderer=pixman --socket=cubo >$D/weston.txt 2>&1 & W=$!
trap 'kill $X $W' EXIT; sleep 1
foto() { # nome manifesto funzione: ferma l'app quando sta per mostrare il fotogramma dopo quello che si vuole
	local g=(-ex "set breakpoint pending on" -ex "break $3" -ex "run --suppress_popups --c 400") prima=0
	for k in 10 70 150; do
		g+=(-ex "ignore 1 $((k - prima))" -ex c -ex "shell sleep 0.2; ffmpeg -loglevel error -f x11grab -draw_mouse 0 -video_size 640x640 -i :87 -frames:v 1 -pix_fmt rgb24 $D/$1-$k.rgb"); prima=$((k + 1))
	done
	DISPLAY=:87 HVK_DIRE=1 VK_DRIVER_FILES=$2 timeout 60 gdb -batch "${g[@]}" -ex kill vkcube 2>&1 | grep hvk:
}
foto noi /tmp/vkapi/noi.json xcb_shm_put_image
foto mesa /usr/share/vulkan/icd.d/lvp_icd.json xcb_put_image
python3 - $D <<'P'
import numpy as np, sys
for k in (10, 70, 150):
    a, b = (np.fromfile(f'{sys.argv[1]}/{n}-{k}.rgb', np.uint8).astype(int) for n in ('noi', 'mesa'))
    d = (abs(a - b).reshape(-1, 3).max(1) > 2).sum(); print(f'fotogramma {k}: {(b > 0).sum() // 3} pixel accesi, {d} diversi', '' if d < 100 and b.any() else 'NO')
P
XDG_RUNTIME_DIR=$D WAYLAND_DISPLAY=cubo HVK_DIRE=1 VK_DRIVER_FILES=/tmp/vkapi/noi.json timeout 20 vkcube-wayland --suppress_popups --c 60 && echo "Wayland: 60 fotogrammi"
