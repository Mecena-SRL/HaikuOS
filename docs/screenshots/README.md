# Screenshot GBA

Questi PNG sono render dalla VRAM (mode 3, 240x160), letta con libmgba da `gba/host/render_shots.c` e ingranditi 3x con pixel netti (`gba/host/render_shots.py`). Non sono screenshot dello schermo reale.

Rigenerazione:

```sh
cd gba
cargo build --release
/usr/bin/llvm-objcopy -O binary target/thumbv4t-none-eabi/release/haiku-gba haiku-gba.gba
gcc -O1 -o render_shots host/render_shots.c -lmgba
./render_shots haiku-gba.gba /tmp/raw     # serve una cartella raw vuota
python3 host/render_shots.py /tmp/raw ../docs/screenshots
```

## Schermate

- `01_desktop_lanciatore.png`: desktop con la griglia delle icone (FILES, TERM, CALC, NOTES). È il lanciatore.
- `02_calcolatrice.png`: calcolatrice aperta in una finestra sul desktop.
- `03_spazio_di_lavoro.png`: spazio di lavoro sulla radice utente: directory `docs` (blu, selezionata) e file `bench` (arancio).
- `04_visualizzatore_testo.png`: visualizzatore di testo con il file `docs/hello`.
- `05_editor.png`: editor sullo stesso file, con caratteri in corso di inserimento (arancio) e testo salvato (verde).

- `06_desktop_nove_icone.png`: desktop con nove icone su tre righe. Seconda riga: CLOCK, SETTINGS, CHESS, READ. Terza riga: REMIND.
- `07_scacchi_1e4.png`: scacchi in finestra dopo 1. e4. Tocca a Nero (B).
- `08_lettore_pagina_1.png`: lettore di testo, pagina 1 di 2.
- `09_lettore_pagina_2.png`: lettore di testo, pagina 2 di 2.

Per 06-09 usare `gba/host/render_media.c` (stessa procedura, sequenza di tasti diversa).

Non ancora presenti nel codice: browser, mail, mappe, musica, foto, compressione e gli altri programmi della lista.

## Interfaccia (ui-*.png)

`ui-00_home` … `ui-10_util`: desktop e una finestra per ogni icona (File, Term, Calc, Note, Orologio, Impostazioni, Scacchi, Lettore, Promemoria, Utility), ingranditi 3x. Render dal framebuffer del desktop (test host `paint`), non da libmgba: libmgba non è disponibile nel container. File e Note si aprono a tutto schermo, quindi mostrano il desktop. **Da verificare** con il render libmgba.

# Browser (motore `web`)

`browser-*.png` sono render software del crate `apps/browser` (nessuna rete: il sito dimostrativo
è servito da un connettore finto). Viewport minimo di progetto 480×272, poi 1280×800 e 1920×1080;
`-http` mostra l'avviso «Non sicuro», `-scroll` la pagina scorsa.

```sh
cd apps/browser
cargo run --example preview -- /tmp/prev     # scrive i PPM
python3 -c "from PIL import Image; import glob; [Image.open(f).save(f[:-4]+'.png') for f in glob.glob('/tmp/prev/*.ppm')]"
```
