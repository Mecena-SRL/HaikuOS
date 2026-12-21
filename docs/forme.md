# Un sistema, cinque forme

Ivan (14/12/2026): semplicità, eleganza, modularità e adattabilità tra scrivania, tablet, telefono,
console e terminale. Documento esteso con tabelle e schema: «HaikuOS: un sistema, cinque forme»
(Claude Doc). Le sei scelte di gusto sono approvate da Ivan (14/12/2026, tutti i consigli).
Misure, griglie e composizioni di ogni forma: [manuale-design.md](manuale-design.md) §4 e §8.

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
| Telefono | sotto 600 punti | uno alla volta; a tocco niente Orizzonte ma la lineetta dei gesti ([telefono.md](telefono.md) §2; la barra si riaccende in Impostazioni) |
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
| Cerca | Super+Spazio | scrivere nell'Indice | Select | Ctrl+Spazio e scrivere |
| Sistema e Indice | Super | gesto dal basso | tenere B | Ctrl+Spazio |

Nel terminale Super non arriva: Ctrl+Spazio apre l'Indice (come Super da solo); le combinazioni con
Super si trovano in Cerca e nel menu del foglio (Alt+Spazio). F10 è il ☰ anche dove l'app lo usa
(File: «Nuova cartella…» resta nel ☰).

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

- Telefono a tocco (`Desk::pollice`): prima i verbi della zona libera scendevano in una barra in fondo;
  dal 19/12/2026 l'app è a tutto schermo e il sistema disegna la riga del titolo (`paint_riga`: titolo,
  ‹, verbi di `App::head` col solo segno, ☰; nessuna riga in fondo), regola in
  [telefono.md](telefono.md) §5.1. Senza tocco (PSP col mouse) i verbi restano nell'intestazione.
- **Alt da solo** apre il ☰ del foglio davanti (`Desk::lone`, `hamburger`), come la barra dei menu di
  Windows e KDE: tutti i verbi si raggiungono da tastiera e dal pad.
- Console: niente freccia, riga in fondo coi tasti del pad (A Scegli, B Indietro, Start Menu). Il pad
  arriva alla scrivania come tasti (regola per i driver, ancora da scrivere): croce = frecce, A = Invio, tenere A = tasto Menu, B = Esc, tenere B =
  Super (Indice), Start = Alt da solo (☰), Select = Super+Spazio (Cerca), L/R = Alt+Maiusc+Tab/Alt+Tab.

Terzo passo (fatto): il terminale.

- `Ingressi::celle` → `Forma::Terminale` (sempre, anche se nelle Impostazioni c'è un'altra forma) e
  `Theme::celle` (un corpo, righe, intestazione e barre alte una cella, angoli dritti). Sfondo a
  tinta unita: poche sequenze sulla linea.
- `desk/src/celle.rs`: griglia di celle 8×16 (640×384 punti = 80×24). La scrivania disegna come
  sempre; `Painter::text_ex` mette le lettere nelle celle invece che nei pixel (`Fonts::celle`,
  `Fonts::width` = 8 punti per lettera, così tutte le misure seguono la griglia) e segna il pixel al
  centro della cella; se alla fine quel pixel è cambiato, qualcosa disegnato dopo ha coperto la lettera
  (menu sopra un foglio, fogli uno sull'altro). Lo sfondo di una cella è il pixel al suo centro.
- `draw_sym`: nel terminale ogni segno è una lettera (`GLIFI`: ← → ⌂ ≡ × ✓ ≋ …, presenti in
  JetBrains Mono e DejaVu Sans Mono).
- `Celle::ansi(prev)`: solo le celle cambiate, colori a 24 bit, cursore nascosto. `celle::tasti`:
  tasti VT100/xterm → eventi (frecce, F1-F12, Ctrl, Alt, UTF-8); Ctrl+Spazio = Super da solo (Indice),
  F10 = Alt da solo (☰). Esc alla fine dei byte letti è Esc: chi legge la linea aspetta qualche ms
  prima di passarli.
- Righe allineate alle celle nel menu (`menu_layout`) e nell'Indice (`indice_rows`, due celle). Senza
  puntatore la scelta del menu parte dalla prima voce. Menu più alti dello schermo (terminale, PSP):
  la lista scorre con le frecce (`menu_top`).
- Le misure del testo durante il disegno (`bar_items`, `gbar`, `status_rects`, `menu_layout`) usano
  i caratteri del pittore (`Desk::measure` fuori dal disegno): niente più lettere rifatte a ogni
  fotogramma in una cache vuota.

Quarto passo (fatto): senza schermo grafico la scrivania va sulla seriale.

- `x86/kernel/src/main.rs`: senza framebuffer (e con memoria) `desk::run(None)` invece del solo
  messaggio di testo. `desk::run(fo: Option<&Fb>)`: 640×384 = 80×24 celle, `Ingressi::celle`, niente
  avvio grafico, installatore, Studio e Dischi (vogliono lo schermo).
- `console.rs`: `serial` (byte grezzi), `serial_read`, `quiet`: con la scrivania sulla seriale i log
  tacciono (sporcherebbero lo schermo); panico ed eccezioni li riaccendono.
- Nel giro: i byte della seriale passano a `celle::tasti` dopo 5 ms di quiete (Esc o inizio di
  sequenza); dopo ogni fotogramma `Celle::ansi` manda solo le celle cambiate rispetto all'ultima
  griglia mandata.
- Corretti strada facendo: il menu che scorre va a righe intere (la selezione stava una riga sopra);
  l'Indice e l'Anteprima rapida chiedono fotogrammi finché dura l'entrata (prima l'Indice restava a
  metà, trasparente, fino al tasto dopo, anche sullo schermo grafico); senza puntatore (tocco,
  console, terminale) niente evidenziazione al passaggio, tranne nei menu e nei trascinamenti.
- Prova: `x86/scripts/test-terminale.sh` (QEMU con `-vga none`, la seriale su un socket, pyte come
  terminale: accesso, Indice, File, F10, ↑ fino in fondo al menu; schermate `build/terminale-*.png`).

Il telefono ha un suo documento: [telefono.md](telefono.md), identità mobile in [telefono-identita.md](telefono-identita.md), telefono a tasti in [tastierino.md](tastierino.md). Da fare poi: gesti del tocco (Indietro dal bordo, tocco lungo), fuoco ben visibile anche dentro le
app per la TV, la griglia anche sullo schermo VGA a caratteri.

Prove: `desk/tests/desk.rs` `la_forma_segue_schermo_e_ingressi`,
`sul_telefono_i_verbi_stanno_nella_riga_del_titolo_e_alt_apre_il_menu`,
`il_terminale_disegna_la_scrivania_a_caratteri`, `l_indice_entra_fino_in_fondo`; anteprime `preview W H DIR forme` e
`preview 640 384 DIR terminale` (PNG della griglia e `.ans` da mandare a un terminale vero)
(con `HAIKU_TOUCH=1` per il tocco, `HAIKU_PAD=1` per la console) a 360×720, 768×1024, 1280×800, 480×272; schermate
`design/screens/identity/forme-*.png` (`forme-psp-kernel.png` dal kernel in QEMU, `forme-terminale*.png`
dalla griglia di caratteri; il `.ans` letto da un emulatore di terminale dà la stessa schermata;
`forme-seriale-*.png` dal kernel senza grafica in QEMU). PSP simulata alle 12:
riapertura 579 ms per 9 app dopo il terzo passo (673 dopo il secondo, 713 prima delle forme: le misure
del testo non rifanno più le lettere a ogni fotogramma), PC 378 ms come prima; uguali dopo il quarto.
