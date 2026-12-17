# Telefono a tasti (Tastierino)

Ivan (17/12/2026): partire dalle funzioni di base (telefono, rubrica, messaggi, impostazioni) e far
funzionare le app principali anche su uno schermo piccolo con tastiera fisica, come il remake del
Nokia 3310 (240×320, tastierino ITU, due tasti funzione, croce e OK). Sesta forma di
[forme.md](forme.md): la stessa scrivania, le stesse app, solo disposizione e ingressi.

## Ingressi → eventi (`desk/src/tastierino.rs`)

| Tasto | Evento | Fa |
| --- | --- | --- |
| Croce | frecce | si sceglie |
| OK | Invio | conferma |
| Funzione destro | Esc | Indietro (nella schermata di inizio: Rubrica) |
| Funzione sinistro | Alt da solo | ☰ del foglio (nell'inizio: Menu = Indice) |
| Fine (rosso) | Super da solo | Indice |
| Chiama (verde) | Ctrl+Invio | verbo «Chiama»/«Termina» |
| C | Backspace | cancella |
| 0-9, *, # | cifre | cifre; dove si scrive, **tocchi ripetuti** (2 = a b c 2 à ç…, `#` cambia abc, Abc, 123) |

Le app non sanno che c'è un tastierino: vedono tasti. Dove si scrive lo dice `App::typing`
(`Desk::scrive`). Il pezzo T9 con il Dizionario è il passo dopo.

## Forma (`Forma::Tastierino`, `Ingressi::tasti`)

- Scelta da sola con tastierino senza puntatore né tocco; il kernel dice `tasti: true`.
- Nessun Orizzonte, nessuna barra di sistema a pannello: una **riga di stato** (tacche, ora, batteria),
  il foglio a tutta area e in fondo la **riga dei tasti funzione**: Menu | OK (o lo stato dell'app) |
  Indietro; in un menu: Scegli | Chiudi. Corpo 13, righe da 22, angoli 3 (`Theme::tasti`).
- Inizio: ora grande, data, **Menu** (Indice) e **Rubrica**; niente file sul fondo.
- Funziona anche a 128×160 (prova in `preview`).

## Menu delle app (icone o elenco)

Come un Symbian o un Nokia: il menu si apre con Fine o con Menu nell'inizio. **A icone** (griglia di 3
colonne, 2 sotto i 160 punti) o **a elenco** (numerato); il tasto sinistro passa dall'una all'altra, e la
scelta si salva (Impostazioni › Menu, `Config::menu_icone`, di base a icone). Croce per muoversi, OK
apre, Indietro esce, le cifre 1-9 aprono la voce col numero. Nessuna ricerca: sul telefono a tasti si
sceglie, non si scrive.

Nel menu stanno solo le app che sono state provate una per una a 240×320 (`preview 240 320 DIR
tastierino_app`): **Messaggi, Rubrica, Telefono, Calendario, Orologio, Calcolatrice, Testo, Foto,
Musica, Strumenti, Dizionario, Impostazioni**. Le altre (Browser, Posta, File, Anteprima, Documenti,
Griglia, Scena, Terminale, Server, Dischi, Haiku Studio, Punto, Informazioni) sono nella cartella
**Altre app**, ultima voce: si aprono lo stesso, ma non sono pensate per quello schermo (tabelle,
barre di strumenti, diapositive). Ogni app sale dalla cartella al menu quando ha una vista piccola.

![Menu a icone, a elenco, cartella](../design/screens/identity/tastierino-menu.png)

## App di base

| App | Su schermo piccolo |
| --- | --- |
| Telefono | Scheda Telefono (numero grande, ultime cifre, Chiama/Fine) e Messaggi (elenco con ▲▼, OK apre la conversazione, si scrive a tocchi ripetuti); ◄ ► tra le schede. Stessa logica di `haiku-phonecore` |
| Rubrica | Il cuore `haiku-contatti` già si adatta: elenco, preferiti e lettere con ▲▼ |
| Impostazioni | Elenco di scelte: Luce, Sfondo, Testo, Lingua; ◄ ► cambiano, salvate nei tavoli come sempre |

![Tastierino 240×320](../design/screens/identity/tastierino-griglia.png)

## Avvio

Resta quello di ogni forma: bootloader (GRUB/UEFI, ARM64, Pi) → kernel → `desk::run`. Il kernel del
telefono dice `Ingressi { tasti: true, puntatore: false, .. }` e la scrivania parte nella forma giusta,
con il primo avvio (lingua, luce, mano, password) già pensato per frecce e OK.

## Da fare, in ordine

1. Driver del tastierino nel kernel (matrice di righe e colonne via GPIO o USB HID) → `Tastierino::tasto`.
2. Impostazioni di base vere: suoneria e volume, luminosità, data e ora, rete, PIN della SIM, Informazioni
   (servono i valori dal kernel).
3. T9 col Dizionario; viste piccole per le app della cartella «Altre app» (Posta, File, Browser…).
4. Messaggi veri col modem (`sim`), notifica di SMS e chiamata in arrivo sulla riga di stato.
5. Telefono vero: Pi con SIM7600 (`telefono-hardware`), poi un Android con tastiera.

Nota: `griglia_like_calc` e due prove di `apps::griglia` falliscono già su `main` (indipendenti da qui).
