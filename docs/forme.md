# Un sistema, cinque forme

Ivan (14/12/2026): semplicità, eleganza, modularità e adattabilità tra scrivania, tablet, telefono,
console e terminale. Documento esteso con tabelle e schema: «HaikuOS: un sistema, cinque forme»
(Claude Doc). Le sei scelte di gusto sono approvate da Ivan (14/12/2026, tutti i consigli).

## Regole

1. **L'app dichiara, il sistema disegna**: verbi, documenti, elenchi, stato; il sistema ne fa
   intestazione, ☰, menu, riga in fondo e avvisi nella forma giusta.
2. **Una grammatica**: Conferma, Indietro, Menu, Cerca, Sistema (tabella sotto).
3. **Stessi nomi e posti** in ogni forma («Apri» in cima, Cestino e Proprietà in fondo, × sigilla).
4. **Misura da ingresso e distanza**: tocco ≥ 44 punti (WCAG 2.5.5), mouse righe compatte, TV fuoco
   ben visibile, terminale una cella.
5. **Niente di nascosto**: ogni verbo dal ☰ e da Cerca; un gesto nuovo ha sempre quello classico.
6. **Poco spazio, un foglio alla volta**; gli altri nell'Orizzonte.
7. **Stessa identità** Carta e luce, anche in TV e nel terminale.

## Forme

| Forma | Quando (`Forma::scegli`) | Fogli |
| --- | --- | --- |
| Scrivania | da 840 punti, con puntatore | liberi e sovrapposti |
| Tablet | 600-840 punti, o tocco senza mouse | fermi, a tutta area, due affiancati (Super+←/→, menu del foglio) |
| Telefono | sotto 600 punti | uno alla volta; nell'Orizzonte solo i fogli, i preferiti restano nell'Indice |
| Console | solo pad (TV, palmari) | uno alla volta |
| Terminale | niente grafica (seriale, rete, avvio in testo) | la stessa scrivania in caratteri |

Soglie delle classi di finestra di Android. La PSP (480×272) col mouse di QEMU è Telefono, col pad
Console. Un tablet con tastiera e mouse diventa scrivania.

## Grammatica per forma

| Gesto | Scrivania | Tablet e telefono | Console | Terminale |
| --- | --- | --- | --- | --- |
| Conferma | clic, Invio | tocco | A | Invio |
| Indietro | Esc | gesto dal bordo, ‹ | B | Esc |
| Menu dell'oggetto | clic destro, tasto Menu | tocco lungo | tenere A | Maiusc+F10 |
| ☰ dell'app | clic sul ☰ | tocco sul ☰ | Start | F10 |
| Cerca | Super+Spazio | scrivere nell'Indice | Select | Ctrl+Spazio, Spazio |
| Sistema e Indice | Super | gesto dal basso | tenere B | Ctrl+Spazio |

Nel terminale Super non arriva: Ctrl+Spazio fa le sue veci (Ctrl+Spazio, L = Super+L).

## Nel codice

Primo passo (fatto):

- `config::Forma` (`scegli`, `fissa`, `nome`) e `Config::forma` (Impostazioni › Schermo e testo:
  Automatica o forzata; sugli schermi stretti un solo pulsante che passa alla forma dopo).
- `config::Ingressi` (tocco, pad, puntatore) ← `Desk::set_inputs`, detto dal kernel.
- `Desk::forma` si calcola in `restyle`; se cambia, `fit_forma`: nelle forme fisse ogni foglio riempie
  `work()` e la cornice libera resta in `saved`, sulla scrivania torna. `open` apre a tutta area;
  `press` non sposta e non ridimensiona; `zoom` e `toggle_full` tornano a tutta area; `tile` solo su
  scrivania e tablet; `tables_text`/`load_tables` usano la cornice libera.
- Tocco: `Theme::tocco` (righe e intestazione ≥ 44, barra 28), menu a righe da 44, Orizzonte alto 48,
  riga in fondo senza tasti (eco e stato), nessuna freccia senza puntatore (`draw_pointer`).
- `Ctx::forma`: un'app la usa solo per disporre il proprio contenuto, mai per cambiare nomi o verbi.

Prossimi passi: verbi dell'app in basso sul telefono; fuoco ben visibile e tasti del pad nella riga in
fondo sulla console; resa a caratteri (la pittura registra anche una griglia di celle, mandata sulla
seriale; F10 ☰, Maiusc+F10 menu, Ctrl+Spazio Indice).

Prove: `desk/tests/desk.rs` `la_forma_segue_schermo_e_ingressi`; anteprime `preview W H DIR forme`
(con `HAIKU_TOUCH=1` per il tocco) a 360×720, 768×1024, 1280×800, 480×272; schermate
`design/screens/identity/forme-*.png` (`forme-psp-kernel.png` dal kernel in QEMU). PSP simulata alle 12:
riapertura 667 ms per 9 app (prima 713), PC 378 ms come prima.
