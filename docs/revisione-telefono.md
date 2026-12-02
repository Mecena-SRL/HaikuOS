# Revisione grafica dell'app telefono

> Stato: revisione su anteprima host (`apps/phone/examples/preview.rs`, 480x800). Ogni misura non fatta è **da verificare**.
> Limite dell'anteprima: il rendering ignora il colore del testo (`Img::text` usa sempre `T2`). Quindi i problemi di contrasto nei messaggi sono **da verificare** su schermo reale.

Screenshot: [telefono-revisione/phone_tre_schede.png](screenshots/telefono-revisione/phone_tre_schede.png) (da sinistra: Telefono, Messaggi, Rubrica).

## Tabella per scheda

| Scheda | Grafica | Problemi |
|---|---|---|
| Telefono | OK: tastierino 3x4 leggibile, pulsante Chiama ben visibile, righe larghe | Nessun tasto cancella (`phone.backspace()` esiste ma non è collegato a nessun tocco). Un numero sbagliato non si corregge |
| Messaggi | Parziale: elenco chiaro | Mostra il numero e non il nome (Mario Rossi e Anna Bianchi sono in rubrica). Nessuna anteprima del testo. Nelle conversazioni il colore del testo (`T0`) sulle bolle `T1` ha contrasto basso: **da verificare** |
| Rubrica | OK: elenco ordinato, righe da 72 px | Nessuna ricerca né indice alfabetico. Nessun modo di aggiungere un contatto dalla schermata |
| Barra schede (tutte) | Parziale | Etichette quasi a filo del bordo ("Telefono"). Il segnalino arancio di "Messaggi" è stretto sul testo. Altezza 64 px: **da verificare** rispetto a 48 px minimi |

## Cosa manca per un uso vero

1. Tasto cancella nel tastierino.
2. Nome del contatto nell'elenco messaggi.
3. Campo di scrittura per i messaggi: la tastiera virtuale (vedi [tastiere.md](tastiere.md)) non è ancora collegata a questa app.
4. Colore del testo nell'anteprima, per vedere i contrasti.

## Note

- Nessuna misura su hardware. Dimensioni da verificare.
- Le tre schede sono state rese con lo stesso codice di `draw.rs`: le immagini sono quelle reali del prototipo host.
