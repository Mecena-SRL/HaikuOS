# Calcolatrice

Modello: GNOME Calcolatrice, con la tastiera scientifica di KCalc. Guardate anche quelle di macOS e Windows.
Cuore unico `apps/calcolatricecore` (app isolata `apps/calc`, scrivania `desk/src/apps/calc.rs`, Cerca).

## C'è

- **Numeri esatti**: conti in decimale a 18 cifre (`num.rs::Dec`). `0,1+0,2−0,3` fa 0, `123456789×987654321` fa
  121.932.631.112.635.269. A schermo gli interi per intero, il resto a 15 cifre. Funzioni (sin, ln…) a 15 cifre.
- **Viste**: Base (Ctrl 1), Scientifica (Ctrl 2), Programmatore (Ctrl 3: HEX, DEC, OCT, BIN insieme, 64 bit,
  AND OR XOR NOT, `<<` `>>`, mod; un clic su una riga cambia base).
- **Conto scritto per intero** con anteprima, precedenze, parentesi, percentuali, annulla e ripeti, cursore.
- **Cronologia** (40 righe, Su richiama, clic riprende), **memoria**, decimali fissi, punto delle migliaia.
- **Unità**: lunghezze, pesi, volumi, tempi, temperature, velocità, dati, aree, pressioni, energia.
  Si scrive `5 km in mi` o si sceglie dal menu «Converti».
- **Copia e incolla** (Ctrl C, Ctrl V, menu «Modifica»): copia il risultato; incollando capisce `1.234,50 €`.
  Vale per ogni app isolata che dichiara il record 22: all'app gli appunti arrivano solo quando si incolla.
- Giorno e sera, finestra stretta e larga, tutto da tastiera; resta tutto dopo il riavvio.

## Manca

- Leggere il risultato con il lettore di schermo (mattone comune a tutte le app isolate).
- Cronologia nel Programmatore.

## Scelto di non fare

- **Valute**: servono i cambi presi da internet, e la Calcolatrice non ha il permesso di rete.
- Finanza (rate, interessi), date, grafici di funzioni, RPN: sono altri strumenti (Griglia li copre in parte).
- Funzioni iperboliche, parole a 8/16/32 bit, numeri complessi: uso raro, peso in più.
