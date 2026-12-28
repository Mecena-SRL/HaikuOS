# App Android su HaikuOS

Deciso il 28/12/2026. Sostituisce «AOSP nella VM» di [process-cushion.md](process-cushion.md) §5.

## 1. Strada

Android vero (AOSP) **dentro il cuscinetto Linux** (`cushion/`), senza macchina virtuale: come Waydroid, ma senza un kernel Linux.
Così gira anche dove la virtualizzazione non c'è, e usa il Wayland, i file e i permessi che il cuscinetto ha già.

Scartati: la VM (chiede VT-x/EL2, altra memoria, codice privilegiato); [Android Translation Layer](https://gitlab.com/android_translation_layer/android_translation_layer)
come base (GPL-3.0, rifà il framework e fa partire poche app).

**Un solo ambiente Android per tutte le app** (proposta): è Android a separarle per utente; un sistema a testa peserebbe troppo.

## 2. Passi

| # | Cosa | Stato |
|---|---|---|
| 1 | **binder** (`cushion/src/binder.rs`): il centralino fra app e servizi | fatto |
| 2 | Ciò che `init`, `servicemanager` e `logd` chiedono al cuscinetto (proprietà, socket, cgroup finti) | |
| 3 | ART da terminale: un `.dex` che scrive una riga | |
| 4 | zygote, `system_server`, più di 256 compiti per sessione | |
| 5 | Finestra sul Wayland del cuscinetto, tocco, audio | |
| 6 | File `.hapk` in Applicazioni, Installa apre gli `.apk`, permessi del sistema, Cestino, icona d'origine | |

## 3. Binder

Scritto dal protocollo: numeri e strutture dall'intestazione pubblica `linux/android/binder.h` (GPL-2.0 con eccezione per le
syscall), il driver di Linux non è letto né copiato. Ci sono: tre centralini, gestore del contesto, maniglie e conteggi, chiamate
annidate, `oneway` in ordine, descrittori, buffer a pezzi (`hwbinder`), avvisi di morte, contesto di sicurezza (finto:
`untrusted_app`). Mancano: `FREEZE`, priorità, `SELinux` vero. Vive in una sessione: non si parla fra app diverse del sistema.

Prove: `cd cushion && cargo test --release binder` (quattro fra processi finti, e `tests/binder.c` con le strutture vere).

## 4. L'immagine Android

Non sta nel repo né nel kernel: si scarica al primo uso.

- **No alle GSI di Google**: la [licenza](https://developer.android.com/topic/generic-system-image/releases) vieta di
  ridistribuirle e le concede solo per collaudare app.
- Candidata: le immagini di Waydroid (LineageOS 20 = Android 13, `system.img` + `vendor.img`, x86_64 e arm64). In gran parte
  Apache 2.0, con parti BSD e GPL: **da verificare sull'immagine** prima di distribuirla o scaricarla in automatico.

## 5. Cosa non andrà

- Play Store e servizi Google Play: proprietari. [microG](https://github.com/microg/GmsCore) (Apache 2.0) ne copre una parte.
- App che pretendono Play Integrity: molte banche e pagamenti, alcuni giochi e streaming.
- Le altre si installano da file `.apk` o da F-Droid.

## 6. App solo ARM su PC Intel

Si traducono coi traduttori comuni (`apps/a64`; `apps/a32` da fare): solo il codice dell'app, mentre libc, grafica e suono
escono verso codice nativo.
