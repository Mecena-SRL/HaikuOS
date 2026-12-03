# Tastiere virtuali: stato dell'arte e primo motore

> Stato: primo motore in `desk/src/keyboard.rs`, con test e anteprime. Niente hardware. Ogni dato numerico non misurato è **da verificare**.

## 1. Stato dell'arte (sintesi, da verificare sulle fonti)

- **Telefono:** Gboard (Android) e la tastiera iOS usano previsione delle parole, digitazione a scorrimento (glide), accenti con pressione prolungata e bersagli dei tasti che si adattano al dito. Dimensione minima di un bersaglio: circa 44 pt (Apple HIG) e 48 dp (Material) — **da verificare**.
- **Tablet:** tastiera a due metà o flottante, con righe complete come su PC.
- **PC su schermo tattile:** tastiera a tasti ISO/ANSI completa, come `osk` di Windows o le tastiere di GNOME e KDE.
- **Layout italiano:** ISO IT con à è é ì ò ù, come base comune.

## 2. Scelta di progetto

- **Un solo motore, tre forme.** I tasti sono dati (`Key { w, a }`, larghezza in metà-unità). Forma e spaziatura cambiano solo i dati: `Form::Desk`, `Form::Tablet`, `Form::Phone`.
- **Niente heap.** Posizioni in array fisso (`MAX_KEYS = 80`). Lo stato è `shift`, `caps`, `layer`.
- **Accenti sui tasti.** Nel telefono c'è una riga dedicata (è é à ò ù ì). Pressione prolungata: non ancora fatta.
- **Nessuna previsione di parole, nessun gesto di scorrimento** in questo passo.

## 3. Risultati

| Forma | Area di prova | Tasti | Note |
|---|---|---|---|
| PC | 1280x300 | 53 | Riga numeri, ISO IT |
| Tablet | 1024x400 | 53 | Stesse righe, spaziatura maggiore |
| Telefono | 480x340 | 44 | 5 righe, tasto più piccolo circa 42-45 px di lato, **da verificare** |
| Telefono simboli | 480x340 | 34 | Livello "123" |

Anteprime: [screenshots/tastiere/tastiere_pc_tablet.png](screenshots/tastiere/tastiere_pc_tablet.png), [screenshots/tastiere/tastiere_telefono.png](screenshots/tastiere/tastiere_telefono.png).

## 4. Test

`cargo test` in `desk/`: nessuna sovrapposizione di tasti, tasti dentro l'area, bersagli del telefono ≥ 40 px, tocco sul tasto giusto, maiuscole (uno, due = blocco), accenti e livello simboli.

## 5. Prossimi passi

1. Collegare la tastiera alla scheda Messaggi e al tastierino del telefono.
2. Pressione prolungata per gli accenti.
3. Misure su hardware reale (dimensioni tocco, latenza).
