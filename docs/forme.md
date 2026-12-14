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

Secondo passo (fatto):

- Telefono a tocco (`Desk::pollice`): i verbi della zona libera (`App::head`) scendono in una barra in
  fondo al foglio, con segno e parola (`paint_head`; `foot_h` = `status_h` + `thumb_h`; `press` li
  prende dalla cache `Win::head`). Senza tocco (PSP col mouse) restano nell'intestazione.
- **Alt da solo** apre il ☰ del foglio davanti (`Desk::lone`, `hamburger`), come la barra dei menu di
  Windows e KDE: tutti i verbi si raggiungono da tastiera e dal pad.
- Console: niente freccia, riga in fondo coi tasti del pad (A Scegli, B Indietro, Start Menu). Il pad
  arriva alla scrivania come tasti (regola per i driver, ancora da scrivere): croce = frecce, A = Invio, tenere A = tasto Menu, B = Esc, tenere B =
  Super (Indice), Start = Alt da solo (☰), Select = Super+Spazio (Cerca), L/R = Alt+Maiusc+Tab/Alt+Tab.

Prossimo passo: resa a caratteri (la pittura registra anche una griglia di celle, mandata sulla
seriale; F10 ☰, Maiusc+F10 menu, Ctrl+Spazio Indice). Da fare poi: gesti del tocco (Indietro dal
bordo, tocco lungo), fuoco ben visibile anche dentro le app per la TV.

Prove: `desk/tests/desk.rs` `la_forma_segue_schermo_e_ingressi`,
`sul_telefono_i_verbi_stanno_sotto_il_pollice_e_alt_apre_il_menu`; anteprime `preview W H DIR forme`
(con `HAIKU_TOUCH=1` per il tocco, `HAIKU_PAD=1` per la console) a 360×720, 768×1024, 1280×800, 480×272; schermate
`design/screens/identity/forme-*.png` (`forme-psp-kernel.png` dal kernel in QEMU). PSP simulata alle 12:
riapertura 673 ms per 9 app (667 dopo il primo passo, 713 prima), PC 378 ms come prima.
