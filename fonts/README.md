# Font di sistema

Una cartella per famiglia, con la sua licenza accanto: quasi tutti SIL Open Font License 1.1 (`OFL.txt`);
DejaVu e Twemoji ne hanno una propria (`LICENSE.txt`), libera come le altre.

| Font | File | Licenza | Uso |
|---|---|---|---|
| Inter | Inter/Inter-Variable.ttf | OFL | sans alternativo |
| Noto Sans | NotoSans/NotoSans-Regular.ttf | OFL | sans alternativo |
| Source Sans 3 | SourceSans3/SourceSans3-Regular.ttf | OFL | sans alternativo |
| Noto Serif | NotoSerif/NotoSerif-Regular.ttf | OFL | **lettura (default serif)** |
| Source Serif 4 | SourceSerif4/SourceSerif4-Regular.ttf | OFL | **titoli della scrivania** (Carta e luce) |
| JetBrains Mono | JetBrainsMono/JetBrainsMono-Regular.ttf | OFL | **terminale (default mono)** |
| Noto Sans Mono | NotoSansMono/NotoSansMono-Regular.ttf | OFL | mono alternativo |
| Source Code Pro | SourceCodePro/SourceCodePro-Regular.ttf | OFL | mono alternativo |
| Space Mono | SpaceMono/SpaceMono-Regular.ttf | OFL | display / giochi |
| Atkinson Hyperlegible | AtkinsonHyperlegible/AtkinsonHyperlegible-Regular.ttf | OFL | **UI (default sans)**, Carta e luce |
| Courier Prime | CourierPrime/CourierPrime-Regular.ttf | OFL | macchina da scrivere (al posto di Courier) |
| Comic Neue | ComicNeue/ComicNeue-Regular.ttf | OFL | fumetto, stile Comic Sans (originale, non è Comic Sans) |
| Caveat | Caveat/Caveat-Variable.ttf | OFL | corsivo a mano (variabile, peso regolare) |
| HaikuOS Sans, HaikuOS Serif | Liberation/{Sans,Serif}-{Regular,Bold,Italic,BoldItalic}.ttf | OFL | pagine web: Arial, Helvetica, Times (Liberation ridotto; la licenza vuole un altro nome) |
| Gelasio | Gelasio/Gelasio-{Roman,Italic}.ttf | OFL | pagine web: Georgia (variabile, 400-700) |
| Inter per le pagine | Inter/Inter-Pagine.ttf | OFL | pagine web: `system-ui` (variabile, 100-900) |
| HaikuOS Segni | DejaVu/Segni.ttf | Bitstream Vera | pagine web: Verdana, simboli, frecce, matematica e gli altri alfabeti (DejaVu Sans ridotto) |
| Twemoji | Twemoji/Twemoji.ttf | CC-BY 4.0 (disegni), OFL (file) | emoji a colori di tutto il sistema |
| HaikuOS CJK (WenQuanYi Micro Hei) | CJK/Cjk.woff2 | Apache 2.0 | cinese, giapponese, coreano: ripiego della scrivania |

Tutti i file sono TrueType (contorni vettoriali). Default scelti in `gui/src/vfont.rs` (`default_font`); i file sono incorporati in `gui/src/fonts.rs` e letti da `gui/src/ttf.rs`.
I caratteri delle pagine web sono copie ridotte: le rifà `fonts/riduci.py`, l'elenco dei nomi sta in `apps/browser/src/faces.rs` (`SYSTEM`).
La scrivania (`desk/src/text.rs`) segue `docs/carta-e-luce.md`: Atkinson per il testo, Source Serif 4 per i titoli, JetBrains Mono per il codice.
