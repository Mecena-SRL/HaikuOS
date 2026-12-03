# Sistema grafico (GUI comune)

> Regole: [graphic-bible.md](graphic-bible.md). Codice: `gui/`. Ogni valore non misurato su hardware è **da verificare**.

## 1. Cosa c'è (fatto, testato su host)

Crate `gui/` (`haiku-gui`), `no_std`, senza heap, stesso codice per GBA e x86:

| Modulo | Contenuto |
|---|---|
| `palette.rs` | 4 token T0–T3, valori GBA 15 bit e sRGB; test che i due coincidono |
| `layout.rs` | Misure della bibbia: barra 12, titolo 10, chiudi 8×8, icona 16, griglia 4 col. passo 48×40 da (8,24) |
| `wm.rs` | Pila finestre (max 6), apertura centrata, portare in primo piano, chiudi, passa finestra, hit test |
| `shell.rs` | Regole di input (tasti e puntatore), icone, focus desktop/finestra, nessun disegno |
| `render.rs` | Disegno su trait `Canvas` (`fill`, `text`): barra, icone (normale/selezionata/aperta), finestre (titolo attivo T2, inattivo T1) |

Tasti (come `desktop-concept.md` §5):
- Desktop: croce sceglie icona, **A** apre (o porta in primo piano se già aperta). **Select** cambia pagina: 12 icone per pagina (4 colonne × 3 righe; una quarta riga porterebbe l'etichetta fuori dallo schermo).
- Finestra: **B** chiude, **Select**/**R** cambia finestra, **Start** va al desktop, il resto va all'app (`Event::ToApp`).
- Puntatore: click icona = apre; click su chiudi = chiude; click su contenuto = `Event::Tap` con coordinate relative; click su finestra non in cima = la porta in primo piano.

App di sistema native (x86, verificate in QEMU con `x86/scripts/shots-apps.py`):

| Modulo | App | Contenuto |
|---|---|---|
| `files.rs` | FILE | Cartelle, lista o griglia (Ctrl+G), anteprima a destra, percorso cliccabile, Spazio segna, Ctrl+A/C/X/V, Canc con conferma, F2/Ctrl+R rinomina in linea, Ctrl+N nuova cartella |
| `console.rs` | TERMINALE | Scrollback 48 righe, cursore (frecce, Home/Fine, Canc), cronologia 16 (Su/Giù), PagSu/PagGiù, Tab completa, Ctrl+C/L/U; titolo `TERMINALE - /percorso` |
| `settings.rs` | IMPOSTAZIONI | Pannelli Schermo, Lingua, Fuso orario, Utente, Tema, Sistema; Ctrl+S salva sul disco ATA (40 byte con checksum) |
| `appmenu.rs` | tutte | Menu dell'app (F10 o clic sull'icona del titolo) con scorciatoie |

FILE e TERMINALE usano lo stesso file system in memoria (`sysapps::vfs`, 64 nodi): `/home`, `/sistema`, `/disco` (file letti da HAIKUFS1).

Finestre: trascinamento dal titolo, **ridimensionamento** dalla maniglia in basso a destra (minimo 80×50), massimizza, riduci, Ctrl+W chiude, Alt+Tab cambia finestra (Tab da solo va all'app se lo usa). **Apertura morbida**: 12 px in 5 passi, 200 ms (`Shell::tick`, `render::draw_live`), disattivabile da Impostazioni.

Risoluzione minima dell'interfaccia: **480×272 punti logici** (`layout::SCREEN_MIN_W/H`, come la prima PSP). Le finestre non superano lo schermo; le tre app stanno intere a 480×272 (test `system_apps_fit_the_minimum_screen`). Anteprime: `design/screens/sys_*_480x272.png` e `sys_*_1920x1080.png` (`desktop_vector -- W H out.ppm sys=N`). Il GBA resta un target per logica e kernel, non per le schermate di riferimento.

### Compositore (`compose.rs`)

Ogni finestra ha la sua superficie; lo schermo si ricompone con comandi `Fill`/`Copy`/`Blend` su VRAM lineare, con gli stessi campi e la stessa semantica di `sim::gpu::Cmd` (preparato per lo scarico di `sim/src/offload.rs`: `Stats` dà i byte per `Job::Copy` e `Job::Blend`).

- Ordine del pittore: sfondo (barra e icone comprese, `render::draw_desktop`), poi per ogni finestra l'ombra (Blend da una riga T0, opacità 100/255, 2 punti) e la finestra (`render::draw_window`: Copy se opaca, Blend in dissolvenza). Menu e banner (`render::draw_overlays`) si disegnano sopra, sullo schermo.
- Le parti coperte da una finestra opaca non generano comandi; angoli arrotondati di 4 punti (fuori dall'arco si vede ciò che sta sotto); si ricompone solo la zona danneggiata; copie contigue fuse in un comando.
- `compose::run` esegue sulla CPU con la semantica della GPU simulata; `compose::scene` costruisce i livelli dalla `Shell`.
- Misure su host (release, `desktop_vector -- W H out.ppm compose`, tre finestre): trascinamento di 12 punti a 480×272: 0,07 ms (683 comandi) contro 12,6 ms del ridisegno completo; a 1920×1080: 0,65 ms (2052 comandi) contro 182 ms. Anteprime `design/screens/compose_*.png`.
- **Nel kernel x86** (`x86/kernel/src/comp.rs`): superfici gestite da [vram.md](vram.md) (`vram/`); piano di ogni fotogramma da `gui/src/damage.rs` (puntatore e trascinamento ricompongono senza ridisegnare, un tasto ridisegna solo la finestra attiva). In QEMU a 3840×2160 il trascinamento passa da 202 a 19 ms per fotogramma. Con poca memoria il kernel disegna diretto.

Terminale: le righe vanno a capo alla larghezza della finestra (sull'ultimo spazio), la riga di comando scorre in orizzontale per tenere visibile il cursore. Nomi troppo lunghi nelle app: `..` finale (backend vettoriali).

Test (`cargo test` in `gui/`): `compose.rs`, `files.rs`, `terminal.rs`, `settings.rs`, `wm.rs` per le app e le finestre; inoltre 
- `bible.rs`: token, misure, etichette maiuscole.
- `usability.rs`: ogni app aperta in ≤ 5 tasti (griglia 9 icone); chiudi = 1 tasto; cambio finestra = 1 tasto; riaprire non duplica.
- `render.rs`: pixel attesi di barra, bordi, titolo attivo/inattivo, chiudi, corpo.

## 2. Cosa manca

1. **GBA**: `gba/src/desktop.rs` (939 righe) usa ancora la sua logica. Va sostituito da `haiku-gui` con un `Canvas` sopra il buffer 240×160 e il font 3×5 di `gba/src/font.rs`. Compila (vedi §3), ma non è collegato.
2. **x86**: fatto. `x86/boot/stage2.asm` imposta VBE 0x142 (640×480×32), con ripiego su 0x112 (24 bit), e mappa 3–4 GB. `x86/kernel/src/fb.rs` implementa `Canvas` a scala 2×. `x86/kernel/src/input.rs` legge tastiera (set 1: frecce, Z=A, X=B, Tab=Select, Invio=Start) e mouse PS/2 in polling (sinistro = click). Verificato in QEMU via QMP: tasti (freccia, Z apre, X chiude) e movimento del cursore. Non verificato: click su un'icona via mouse; la sensibilità del mouse va tarata.
3. **Scala grande**: `gba/src/scale.rs` ingrandisce il 240×160 con fattore intero. Su x86 oggi si usa scala 2× fissa (vedi §2.2).
4. **Finestre**: trascinamento e ridimensionamento fatti (x86). Niente tiling né aggancio ai bordi.
5. **Testo**: solo 3×5 maiuscole. Niente vettoriale.
6. **Orologio** nella barra: RTC in UTC più lo scarto del fuso scelto in Impostazioni. L'ora legale non è gestita.
7. **Hardware**: nessuna verifica su Game Boy Advance né su x86 reale; in QEMU solo il framebuffer. Tutto il comportamento grafico è verificato solo da test sui pixel su host.

## 3. Da verificare

- Animazione di apertura su hardware: sotto QEMU senza KVM a 3840×2160 un frame costa ~220 ms, quindi i 5 passi non si vedono. Il budget va misurato su macchina reale o con KVM.
- Leggibilità del testo vettoriale a 480×272 con scala 1 (anteprime su host, non su schermo reale).

- Leggibilità del 3×5 su schermo GBA reale (T2 su T1).
- Tasti: 5 tasti per un'app è accettabile con 9 icone; con più icone il limite cresce (da misurare con utenti reali).
- Dimensione di `Wm` (6 finestre × 20 byte circa) dentro la RAM del GBA: da misurare con il linker.

## 4. Ordine suggerito

1. Collegare `gba/src/gui.rs` a `main.rs` al posto di `desktop.rs`. Non fatto: `desktop.rs` ha la logica delle app (contenuto delle finestre, tasti per app), da portare. Serve un emulatore GBA per verificarlo: non c'è in questa sessione.
2. x86: tarare la sensibilità del mouse; ICONE a pagine con mouse (scroll o pulsanti pagina).
3. Test di usabilità con una persona (non solo conteggio tasti).
