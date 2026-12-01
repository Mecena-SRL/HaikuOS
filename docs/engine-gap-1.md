# Motore: confronto con Unity e Godot (ciclo 1)

Metodo: 15 agenti Haiku hanno confrontato HaikuOS con Unity e Godot su 15 aree (scena, editor, asset, shader, fisica, animazione, audio, UI, input, scripting, export, profiler, prefab, rendering, rete e salvataggi). Poi 45 agenti hanno proposto 150 idee, votate in 90 triadi con pesi uguali.

## Scelta di Ivan
Toolkit UI nostro e leggero, senza motore esterno (card del 28/11, opzione A).

## Prime idee in classifica (punteggio massimo 6)
1. Font bitmap 6x8 e label in modalità immediate (UI e testo)
2. Header HGS2 versionato con CRC32 e validazione in decode (formato e sicurezza)
3. Input a bitset con pressed, released e held, più coda eventi (input)
4. Tema const con font 8x8 per i pannelli (look)
5. Ispettore a campi tabellari con selezione da tastiera (editor)
6. Tween con easing a costo zero (animazione)

## Prossimo passo
Font bitmap e label immediate-mode, poi input a bitset. Il resto della classifica va nella prossima ondata.
