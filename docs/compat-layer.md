# Layer di compatibilità: .deb, .rpm, sorgenti Linux, .exe, .dmg

Stato: proposta + fase 1 (`debpkg/`). Ipotesi non misurate: **da verificare**.
Estende [recompiler-compat-layer.md](recompiler-compat-layer.md) (strade A/B/C, qui resa concreta).

## 1. Proposta raccomandata

Compatibilità **a strati, dal più realistico al meno**, sempre come **programmi utente** sopra la sandbox esistente
(ring 3/EL0, ELF64, quote dal monolite: [app-sandbox.md](app-sandbox.md), [monolith-resources.md](monolith-resources.md)).
Nessun isolamento nuovo, nessuna logica Linux/Windows/Mac nel monolite. Niente emulazione della CPU (decisione già presa).

| # | Strato | Cosa fa | Realismo |
|---|---|---|---|
| 1 | Pacchetti come contenitori | `.deb` (ar+tar) e `.rpm` (header + cpio) letti in sola lettura; i file vanno nella sandbox del pacchetto | Alto. **Fase 1 fatta** (`.deb` non compresso) |
| 2 | Decompressione | gz (deflate), poi xz/zstd: servono a quasi tutti i pacchetti reali | Alto, lavoro puro (`no_std`) |
| 3 | Sorgenti Linux | Ricompilatore C→Rust ([recompiler.md](recompiler.md)): nativo, niente ABI Linux | Medio: la traduzione reale non è mai girata (rete dell'ambiente cloud bloccata per `api.deepseek.com`) |
| 4 | ABI Linux (ELF) | Loader (`elfload`, già ELF64) + traduttore di syscall x86-64 in programma utente; sono `int 0x80`/`syscall` → `Call` della sandbox | **Fatto** su x86-64, statici e dinamici (sotto) |
| 5 | Windows `.exe` (PE) | Loader PE + sottoinsieme Win32 console | Basso. GUI/DirectX = Wine (milioni di righe): non realistico |
| 6 | macOS `.dmg` / Mach-O | `.dmg` = disco (HFS+/APFS) compresso; poi Mach-O + librerie Apple chiuse | Molto basso. Darling è enorme e dipende da framework proprietari |

**Aggiornamento 21/12/2026:** lo strato 4 gira su x86-64 anche coi programmi dinamici (bash, python, gcc, cargo di Ubuntu): cosa c'è e cosa manca in [process-cushion.md](process-cushion.md) §6. Windows avrà un layer **nativo** (decisione di Ivan), non Wine sopra quello Linux.

**Aggiornamento 09/12/2026:** lo strato 4 è la personalità "Linux leggera" del [cuscinetto del processo](process-cushion.md) (fase 1 fatta: `cushion/`). Per la compatibilità completa si aggiunge una VM con un kernel Linux vero dove la CPU ha la virtualizzazione (non è emulazione). Windows: VM con licenza dell'utente; Android: AOSP nella VM; macOS: nessuna strada lecita con HaikuOS come host.

Il `.dmg` non è un programma: va prima letto come immagine (zlib/lzfse + APFS/HFS+, già nel [piano file system](compatibility.md)).
Anche con i file in mano, le app Mac usano framework Apple (AppKit, Metal) non ridistribuibili: **non si promette**.

## 2. Licenze: riuso di Wine, Darling, ecc.

HaikuOS è MIT o Apache 2.0 (decisione di Ivan).

| Progetto | Licenza | Scelta |
|---|---|---|
| Wine | LGPL 2.1+ | Solo come **specifica** e per i test. Copiare codice obbligherebbe a rilasciare le parti LGPL con le loro condizioni (collegamento dinamico, sostituibilità): non compatibile con un monolite statico |
| Darling | GPL 3 + parti APSL | Solo come specifica. Niente codice |
| Kernel Linux | GPL 2 | Solo come specifica (la tabella delle syscall è documentata nel manuale `man 2 syscalls`) |
| musl, Go runtime | MIT / BSD | Possibili da **eseguire** (binari statici), non da copiare |
| Specifiche ELF, PE/COFF, `ar`, `tar`, Debian policy | Libere | Si leggono e si implementano da zero |

Regola: scrivere da zero dalla specifica, nessun file GPL/LGPL nel repo. Firmware proprietario resta permesso, confinato in
[firmware-sandbox.md](firmware-sandbox.md): non riguarda questo layer.

## 3. Costo (monolite e hardware piccolo)

- **Monolite:** invariato. Il layer ottiene quote come ogni app (thread, RAM, VRAM): `Ledger` decide, il layer non può superarle.
- **Fase 1 (`debpkg`):** niente allocazione, nessuna dipendenza; sta in poche centinaia di byte di stack. Il chiamante tiene il pacchetto in memoria: su GBA (288 KB) un `.deb` reale **non entra**; il lettore va usato in flusso (fase 2) o su macchine ≥ 64 MB.
- **Strato 4:** traduttore di syscall piccolo (decine di syscall per `ls`/`cat`), ma **ogni app Linux** ha un proprio slot: costo = slot + stato del file system. Solo hardware con MMU e ≥ 16 MB (**da misurare**).
- **Strati 5-6:** centinaia di MB di librerie. **Esclusi** dall'hardware piccolo per costruzione; il resto è utilizzabile solo su desktop/server.

## 4. Sicurezza

- Un pacchetto è dato non fidato: percorso assoluto, `..`, componenti vuote o tipo sconosciuto **rifiutano l'intero pacchetto** (`debpkg::Error`).
- I collegamenti simbolici sono emessi come `Link`, mai seguiti dal lettore; chi scrive li crea solo dentro la radice del pacchetto.
- Gli script `postinst`/`prerm` **non si eseguono** nel sistema: eventualmente solo dentro la sandbox del pacchetto (fase successiva, con quote proprie).

## 5. Fasi

1. **Fatta:** `debpkg` (ar + tar/ustar/GNU, nomi lunghi `L`, validazione dei percorsi, 6 test; verificato con un `.deb` vero creato con `dpkg-deb -Znone`).
2. **Prossima:** decompressione deflate/xz/zstd `no_std` + `control.tar` (nome, versione, dipendenze) → `.deb` reali.
3. `.rpm` (header + cpio), sempre sola lettura.
4. Traduttore di syscall minimo per un ELF64 statico (iniziato: [process-cushion.md](process-cushion.md)) (`hello`, `cat`) con output identico a Linux.
5. Esecuzione di una sorgente reale col ricompilatore, quando la rete di `api.deepseek.com` è raggiungibile.
6. Windows PE console, solo se serve davvero: decisione di Ivan.

## 6. Da verificare

- Quanti pacchetti Debian/Ubuntu reali si installano con soli file statici (molti hanno dipendenze dinamiche e `postinst`).
- Syscall minime per i primi programmi (`strace`).
- Dimensione reale dello slot di un'app Linux sulla sandbox.
