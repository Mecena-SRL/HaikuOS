
# Render schermi: diagonale fisica

Stessa densità (~315 PPI) per 7" e 14": elementi identici in dimensione fisica, più superficie sul monitor più grande.

| Schermo | Risoluzione | Diagonale | PPI | Scala (px per punto logico) | Griglia logica |
|---|---|---|---|---|---|
| PSP | 480×272 | 4,3" | ≈128 | 2 | 240×135 |
| Monitor | 1920×1080 | 7" | ≈315 | 8 | 240×135 |
| Monitor | 3840×2160 | 14" | ≈315 | 8 | 480×270 |

Il 4K ha il doppio dei punti logici in ogni direzione: quattro volte la superficie del 1080p, con icone e finestre della stessa dimensione fisica.

La griglia icone scala con la larghezza logica: a 480 punti il passo raddoppia (icone distribuite su tutta la superficie). Le icone restano della stessa dimensione fisica.

## App di sistema (`sys_*`)

`sys_file_manager`, `sys_terminal`, `sys_settings` a 480×272 (scala 1, 480×272 punti logici) e 1920×1080 (scala 3, 640×360), con la stessa scala del kernel x86 (`fb::scale_for`). Generati con `cd gui && cargo run --release --features wide-font --example desktop_vector -- W H out.ppm sys=N` (N = 1, 2, 6).

## Compositore (`compose_*`)

`compose_480x272.png`, `compose_1920x1080.png`: FILE, TERMINALE e IMPOSTAZIONI in superfici separate, schermo ricomposto con Copy/Blend (`desktop_vector -- W H out.ppm compose`).
