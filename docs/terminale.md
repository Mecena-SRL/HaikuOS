# Terminale

Riferimenti: Konsole, Ghostty. Codice: `desk/src/apps/terminal.rs` (finestra), `vt.rs` (emulatore), `sh.rs` (comandi).

## C'è
- Schede (Ctrl+Maiusc+T, Ctrl+PagSu/PagGiù), vista divisa in due (Ctrl+( e Ctrl+)), nel pannello di File (F4).
- Cerca nello scorrimento (Ctrl+Maiusc+F, F3), barra di scorrimento da trascinare, chi legge indietro resta dov'è.
- Scelta col mouse (parola, riga, oltre il bordo), Copia e Incolla (Ctrl+Maiusc+C/V), avviso prima di incollare più righe.
- Testo più grande o piccolo (Ctrl + − 0, Ctrl+rotella), ricordato; cronologia ricordata (Ctrl+R; una riga che comincia con uno spazio no).
- Salva il testo nei Documenti (Ctrl+Maiusc+S), Ctrl+clic su indirizzi e file, file trascinati.
- Chi lavora nel sistema: `ps`, `top`, `monitor`, `kill` ([monitor.md](monitor.md)).
- Emulatore xterm: 256 e 24 bit, schermo a parte, zona che scorre, fermate di Tab, mouse (1000/1002/1006), incolla fra parentesi, titolo (OSC 0/2), forma del cursore, righe lunghe rimpaginate nella storia, ideogrammi ed emoji su due celle.
- Colori: quelli del sistema, carta di giorno e inchiostro di sera.

## Manca
- Ideogrammi ed emoji scritti nella riga del prompt occupano una cella sola (si allargano una volta eseguita).
- Maiusc+Ins: la tastiera del sistema non ha il tasto Ins.
- Rimpaginazione dello schermo vivo di un programma quando la finestra cambia (ci pensa il programma).

## Scelto di no
- Profili e temi: i colori seguono il sistema.
- Appunti scritti dai programmi (OSC 52): un programma non cambia gli appunti di nascosto.
- Collegamenti nascosti (OSC 8), immagini e protocollo tastiera di Kitty, legature, nome delle schede a mano, sorveglianza di attività, più di due viste, stessa scrittura in più schede.
