# Layer di compatibilità: .deb, .rpm, sorgenti Linux, .exe, .dmg

Stato: le app Linux si installano e partono, da terminale (§0) e con le finestre (§0.3); i programmi Windows da terminale partono (§0.1), le finestre, i controlli, i dialoghi, i menu, Apri e Salva dei programmi Windows ci sono (§0.2), i programmi del Mac, Intel e Apple Silicon, partono, da terminale e, per ora LibreCAD, GrandPerspective, qBittorrent, XLD, DB Browser for SQLite e VLC, con le finestre (§0.4). Il resto è proposta; ipotesi non misurate: **da verificare**.
Estende [recompiler-compat-layer.md](recompiler-compat-layer.md) (strade A/B/C, qui resa concreta).

## 0. Installare un'app Linux (22/12/2026)

`apt install htop` nel Terminale, il nome (o un link GitHub) scritto nella finestra Installa, o un file `.deb`, `.rpm`, `.AppImage` o `.sh` aperto
(doppio clic, o `apt install ./file`). In ogni caso:

1. **L'officina** (`apps/officina`, 800 KB, un nostro programma Linux) gira **nel layer, isolata come gli altri**. Legge
   l'elenco di Ubuntu 24.04, ne controlla la firma (chiave dell'archivio fissata dentro), trova le dipendenze, chiede,
   scarica, controlla gli SHA-256 e mette insieme **un file solo**, senza manuali, traduzioni e pezzi di sistema.
   **Da un link GitHub** (`apps/officina/src/progetto.rs`): chiede a GitHub l'ultima versione (o quella del link `…/releases/tag/v1`),
   sceglie dal nome il file per Linux a 64 bit (archivio, programma da solo o `.deb`), lo scarica in TLS, ne controlla l'impronta,
   lo mette in `opt/nome`, trova i programmi e da `DT_NEEDED` i pacchetti Ubuntu con le librerie che mancano. La scheda dice
   da chi viene, perché qui una firma non c'è. Se l'autore non ha pubblicato niente di pronto, si compila (sotto). Prove: `x86/scripts/github-finto.py` (`GITHUB_FINTO=porta test-app-linux.sh github.com/chi/cosa`).
2. **La scrivania** (`desk/src/officina.rs`) riceve il file a pezzi e lo scrive sul disco man mano: 100 MB non passano mai
   tutti dalla memoria. Alla fine lo firma con una chiave di questo computer (`/Library/PackageKey`): da lì in poi, se
   cambia un byte, l'app non parte. Un `.hlw` fatto altrove si rifiuta: si reinstalla col suo nome.
3. **In Applicazioni** l'app è un file `.hlw`. Nel Cestino è disinstallata, e con lei se ne vanno le sue librerie.

**Compilare da GitHub** (`apps/officina/src/cantiere.rs`). Riconosce il progetto dai file che ha in cima e lo dice nella scheda,
con linguaggio e peso, prima di cominciare. Il cantiere sta tutto nella memoria dell'officina e sparisce con lei: in Applicazioni
arriva solo il programma con le sue librerie.

| Linguaggio | Lo riconosce da | Attrezzi | RAM |
|---|---|---|---|
| C, C++, Vala | `configure`, `autogen.sh`, `CMakeLists.txt`, `meson.build`, `*.pro`, `Makefile` | gcc e le librerie `-dev` di Ubuntu | 1 GB, 2 con le finestre |
| Go | `go.mod` | Go da proxy.golang.org | 2 GB |
| Rust | `Cargo.toml` | Rust stabile da static.rust-lang.org | 3 GB |

La rete c'è solo per scaricare (`cargo fetch`, `go mod download`, impronte controllate da loro); **il codice del progetto si
compila senza rete**. Compilati, installati e avviati sul banco di prova: cmatrix, htop, nnn, jq (C), hexyl (Rust), glow (Go).

**Non si compila (e lo dice):** librerie, siti e servizi, app per telefono, moduli del kernel, Docker,
progetti Python, TypeScript, Java e simili senza un programma pronto.

**Pacchetti Fedora** (`apps/officina/src/rpm.rs`): intestazione e archivio cpio letti da noi, impronta controllata, script non eseguiti.
Le librerie che mancano sono quelle di **Ubuntu**, trovate dal loro nome (`DT_NEEDED`): un archivio solo per tutte le app. Provati con
pacchetti veri di Amazon Linux, che viene da Fedora: htop, nano, mc, lynx, zsh, jq, sqlite, cowsay diventano app. Si rifiuta, dicendo
perché: chi vuole una glibc più nuova della 2.39, chi è scritto in Python (vuole quello di Fedora), chi è solo un pezzo di un
programma (`vim-enhanced` senza `vim-common`), chi usa una libreria che Ubuntu non ha.

**Flathub** (`apps/officina/src/flatpak.rs`), per quello che in Ubuntu non c'è (Komikku): il nome corto o intero, il link
`flathub.org/apps/…` o un `.flatpakref`. Leggiamo noi il loro archivio (OSTree): l'elenco, il commit con la firma (chiavi di Flathub
fissate dentro), i blocchi compressi già pronti (`deltas`), e di ogni file si controlla l'impronta. L'app sta in `app/`, la base su cui è
fatta (`org.gnome.Platform` e simili) in `usr/`, tutto nello stesso file; delle lingue si prende l'italiano. Le variabili le dicono la
base e l'app (`[Environment]`). Niente pacchetti di Ubuntu mescolati, tranne uno: il server X11,
in una cartella sua con le sue librerie, per chi parla ancora X11. Chi disegna in 3D si porta anche il pezzo di Mesa che la base tiene a parte
(`org.freedesktop.Platform.GL.default`), solo la parte che usa il processore: è dove entrerà il nostro motore. Chi prende il suo programma da un
altro sito (`[Extra Data]`: Spotify, Discord) lo scarica da lì, controlla l'impronta scritta su Flathub e lo apre col suo `apply_extra`, nel cantiere e
senza rete. Le parti in più che l'app o il runtime
prendono da soli (`[Extension …]`, per esempio tutti i formati video) si scaricano e si montano al loro posto. **Ancora no:** quelle facoltative e OpenH264. Un pezzo di
lingua abbandonato con una firma SHA-1 (GIMP) si salta: la firma debole non si accetta mai. Chi è fatto con Electron chiede a Flatpak una
sandbox per ogni pagina (`zypak-helper`): qui il suo posto lo prende uno script, perché l'app intera è già chiusa. Prova: `apps/officina/prove/flathub.tar.gz`, un archivio piccolo fatto
con `ostree` e `flatpak` veri; nel kernel `github-finto.py` ne serve uno intero da `CARTELLA/flathub`.

**AppImage** (`apps/officina/src/appimage.rs`): il disco SquashFS 4 in coda al file (gzip, xz, zstd) lo leggiamo noi, il suo programma
non parte mai durante l'installazione. I file vanno in `opt/nome`, scheda e icona dove le cercano tutti; le librerie che un AppImage dà
per scontate (`DI_CASA`: caratteri, X11, OpenGL, suono) sono sempre quelle di Ubuntu, anche se ne porta una sua. Provati: Scribus
1.6.7 e Avidemux 2.8.1. Anche da un link GitHub, se il progetto non pubblica altro.

**Programmi grandi:** un `.deb` che aperto supera 256 MB passa in fila, senza tenerlo (`scorri`); di un AppImage i file sopra 1 MB si
riprendono quando si scrive l'app (`Disco::file`). In memoria resta il file scaricato: per 0 A.D. (3,5 GB aperto) servono 1,8 GB liberi.

**Programmi Java e script** (28/12, `apps/officina/src/script.rs`): `.jar`, `.py`, `.sh`, `.pl`, `.rb` e `.tcl` partono con un doppio clic, `.lua` e `.php`
con «Apri con» (di solito sono pezzi di altro). Diventano un'app con dentro il file, chi lo esegue e quello che nomina. **Java:** la versione dei
tempi in cui è stato scritto (dal numero nelle sue classi: 8, 11, 17, 21 o 25), JavaFX se la usa, i certificati nel formato di Java; un `.jar` senza
`Main-Class` è una libreria, e lo si dice. **Python:** ogni `import` che non è della lingua diventa il suo pacchetto di Ubuntu (`PACCHETTI` dove il
nome cambia); da PyPI niente, perché dal nome di un `import` non si sa di chi è il pacchetto. **Shell:** i comandi che chiama, col loro pacchetto. Uno
script che non scarica e non scrive nelle cartelle di tutti non è un installer: parte e basta. Se l'installer poi non ha installato niente, idem.
Provati sul banco: PlantUML, il visore di PDFBox, CFR, una finestra JavaFX 11, tkinter con numpy e PIL, GTK 4, pygame, zenity, bash, Perl, Ruby.
**Mancano:** `.bat` e `.cmd` (vogliono `cmd.exe`), Python 2, i file che uno script cerca accanto a sé.

**Installer `.sh`** (`cantiere.rs`, `installa`): lo script gira nel cantiere, un Ubuntu appena nato con gli attrezzi comuni, dove si crede
amministratore (`unshare(CLONE_NEWUSER)`: `id -u` dà 0, fuori non cambia niente). Poi si guarda cosa c'è di nuovo sul disco e **solo
quello** entra nell'app, coi comandi trovati nelle cartelle `bin`. `sudo` esegue e basta; `apt-get install x` segna `x`, che entra nell'app
dall'archivio firmato. La scheda dice che siti nomina. Provati: uno che scarica, uno che si apre da solo (makeself), uno che
chiede pacchetti. **Non va** chi fa domande senza un'opzione per saltarle, chi installa servizi, chi vuole poi scrivere nella sua
stessa cartella (rustup, conda): l'app è in sola lettura.

**Dipendenze:** ogni app porta dentro le sue, quindi non esistono versioni che si accumulano o si rompono a vicenda. Il
doppione costa poco: le librerie stanno nel file a multipli di 64 KB e Kintsugi tiene una volta sola i blocchi uguali
(`Pool::share`).

**Cosa vede l'app:** i suoi file in sola lettura, una casa sua (`/home/user`), i file che le passa la persona. La rete la chiede
la prima volta.

**La casa sta sul disco**, un file per ogni file, in `/Library/Application Support/<id>/home` (`files::Store`; i programmi Windows
ci tengono in `.programma/` anche quello che scrivono nella loro cartella): può crescere quanto il disco, meno un ventesimo (al
massimo 256 MB) che resta al sistema, e l'app vede lo spazio vero. In memoria ci sono i nomi e gli ultimi 4 MB letti. Quello che
scrive è al sicuro ogni 10 secondi e quando si chiude. Svuotando il Cestino se ne va con l'app. Un'app aperta senza installarla
tiene tutto in memoria. Prova: `SCRIVI=… RILEGGI=… x86/scripts/test-app-linux.sh busybox-static`, `files::tests::sul_disco`.

**Aperta due volte, l'app è una sola.** Aprire di nuovo un'app Linux con le finestre che gira già, con un file o senza, avvia il suo
comando un'altra volta **dentro la stessa sessione** (`Session::again`): come su Linux, decide lei se passare il file a chi c'era
(Firefox apre una linguetta, LibreOffice un documento) o aprire un'altra finestra. Due sessioni separate scriverebbero sullo stesso
profilo. L'app finisce quando ha finito l'ultimo avviato. Prove: `riaperta` (`cushion/tests/linux.rs`), `app_riaperta`
(`desk/tests/linux.rs`), il passo `n comando` di `cushion/tests/way.rs`.

**Numeri suoi a ogni avvio.** Il primo processo ha un numero a caso (300-29.999). Chi lascia il suo scritto nella casa (Steam,
Firefox) e viene spento di colpo, la volta dopo non si ritrova lì e non si crede già aperto. Prova: `numeri_nuovi`.

**Il processore va a chi ha da fare.** Fra un fotogramma e l'altro il tempo che avanza è dei programmi aperti (`App::avanza`, 2 ms per
volta, poi si rilegge l'input); se nessuno ne ha bisogno la CPU si ferma. Dentro una sessione chi aspetta si riprova solo quando è successo
qualcosa o scade il suo termine, e comunque ogni 4 ms (`Session::moves`); chi chiede «hai finito?» (`kill` 0, `sched_yield`) cede il turno. Il
limite di memoria conta una volta sola le pagine in comune fra i processi (`Session::over`).

**Su tutti i core.** I thread che calcolano a lungo (`Task::hot`: più di 50 µs senza chiedere niente) girano insieme, uno per core, fino a 8
(`Session::drive`, `Machine::together`). Appena uno si ferma si fermano tutti, e le richieste si servono una alla volta sul core 0: mentre
girano nessuno tocca tabelle, file o memoria, quindi il resto del cuscinetto non ha serrature. Chi si è fermato fuori turno tiene da parte il
motivo coi suoi registri; se nel frattempo i registri cambiano (un segnale) si butta, e l'istruzione si ferma di nuovo da sola. I core sono
quelli della squadra del sistema (`smp::POOL`); la CPU ci entra dalla stessa finestra, con dati e stack uno per core (`kpti::entry`). Prova:
`apps/linux/coro.s`; all'avvio il kernel scrive quante volte va più veloce (2,5 su 4 core in QEMU). SuperTuxKart, a 640×480 in QEMU: un
disegno ogni 10 secondi invece di 26, pista pronta in meno di 3 minuti invece di 4. I core lavorano per il gioco tre quarti del tempo. Per
giocare davvero serve un PC vero o una scheda grafica nostra: qui il processore è finto e disegna tutto lui.

**Steam nel sistema completo** (28/12, QEMU senza KVM): si installa (698 MB, 8 minuti), si apre e in circa 3 minuti mostra «Accedi a Steam»;
i campi accettano la tastiera. L'accesso vero e i giochi li può provare solo chi ha un account. Trappola: QEMU 8.2.2 sbaglia `vpgatherdd`
con l'indice in `ymm4` (lo prende per «nessun indice») e il disegno di Chromium cade: per le app Chromium usare `-cpu max,-avx2`.

**Programmi a 32 bit (i386)** (28/12, `cushion/src/compat.rs`). Il processore li esegue da sé, senza traduttori. Una richiesta `int 0x80` prende il
numero che ha a 64 bit (`TO64`) e passa dallo stesso codice; le poche strutture di misura diversa si rifanno larghe su un «tavolo» fuori dalla
portata del programma (`Mem::lay`) e poi si ristringono. Girano nel banco shell, coreutils, Python, Perl e gcc a 32 bit (che compila e avvia i suoi programmi);
nel kernel, a ogni avvio, `apps/linux/vecchio.s`. Tutta la memoria sta sotto i 4 GB, con un muro in cima; un programma che non
dice niente della pila (quelli prima del 2004) può eseguire i dati, come su Linux. **Installa** prende i `.deb` i386 e, dal Terminale,
`apt install nome:i386`: le librerie a 32 bit sono quelle di Ubuntu 24.04 o, se una non c'è più, tutte quelle di Ubuntu 18.04 (l'ultima
completa a 32 bit), con le finestre in X11. Provati sul banco: OpenTTD 1.7 e Neverball (3D). **Mancano:** AppImage a 32 bit, `modify_ldt` (thread delle glibc antiche),
l'orologio senza fermarsi (vDSO), `clone3`.

**Programmi Linux d'epoca** (28/12, `progetto.rs`, `catalogo.rs`, `cushion/src/pulse/oss.rs`). Installa apre anche un archivio `.tar.gz` (tasto destro,
«Apri con») e un programma sciolto (doppio clic), a 32 o 64 bit. Le librerie si cercano a ritroso, un'epoca intera alla volta perché mescolate
vanno meno d'accordo: 24.04, 18.04, poi anche Ubuntu 5.10 del 2005 (GTK 1.2, libstdc++ antiche, libc5), coi suoi tre elenchi fissati per SHA-256 in
`EPOCA` e i pacchetti controllati con l'MD5 scritto lì. Quale pacchetto porta una libreria, oggi e allora, lo dicono il nome o
`src/librerie.txt` (4.000 righe fatte da `apps/officina/librerie.py` con gli elenchi dei file di Ubuntu): vale anche per i programmi a 64 bit.
Il suono di prima di ALSA è `/dev/dsp` (scrittura e `mmap`, come i giochi di id Software) e `/dev/mixer`, sullo stesso motore di PulseAudio.
Sul banco si aprono XMMS 1.2.10 (suona da OSS), Adobe Reader 7.0.1 (fino alla licenza: nessun PDF aperto), Maelstrom, Apache 1.3 del 2002 (`.tar.gz`), 2.0 e 2.2 dai `.rpm` del 2004 e 2006, il compilatore gcc 2.7 del 1997 e un programma
libc5 fatto con lui. **Non vale la pena:** a.out (servono librerie che non si trovano più), libc5 con le finestre (idem, e Installa lo dice).

La base serve anche ai programmi Windows a 32 bit, con gli stessi numeri di Linux e di Windows:
- `cpu.regs[CS] == CODE32` (0x23) è il modo a 32 bit, ogni altro valore quello a 64. Il programma lo cambia da sé, nello stesso thread, con un salto
  lontano fra 0x23 e 0x33; a ogni fermata si legge lì in quale stava. Trappola: QEMU 8.2 con SMAP (`-cpu max`) sbaglia la chiamata lontana
  (`call 0x33:…`, scrive sulla pila coi permessi del kernel) e il programma gira a vuoto; il salto (`jmp 0x33:…`) va bene, e i PC veri entrambi.
- `cpu.tls` ha tre segmenti del thread (selettori 0x63, 0x6B, 0x73; si fanno con `segment`), `cpu.seg` i selettori di FS e GS. Con 0 vale la base
  a 64 bit (`cpu.fs`, `cpu.gs`): FS a 32 bit e GS a 64 stanno insieme. `Cpu::tidy` toglie quello che la CPU non potrebbe caricare.

**Dal Terminale con altre parole.** `nome parole…` di un'app con le finestre (Linux, Windows, Mac) le dà al programma come sono scritte
(`msedge https://…`, `vlc --fullscreen film.mp4`); quelle che sono un file diventano il suo percorso, e il programma lo può aprire
(`Req::To`, `Finestra::go`, `Programma::argomenti`). Una parola sola che è un file vale come aprire quel file con l'app.

| Provati con `desk/tests/linux.rs` (`apt_install`) | Peso | Tempo (rete veloce) |
|---|---|---|
| htop, nano | 9 MB | 7 s |
| python3 | 45 MB | 19 s |
| vim | 92 MB | 37 s |

**Non si può (e lo dice):** servizi di sistema, pacchetti solo per altri processori. Node, Java e Chromium generano codice mentre
girano, e funzionano ([process-cushion.md](process-cushion.md) §6).

Prova nel sistema vero: `x86/scripts/test-app-linux.sh htop`.

## 0.1 Programmi Windows (22/12/2026)

`./programma.exe` nel Terminale, anche in catena con quelli Linux. **Layer nativo** (decisione di Ivan): niente Wine, niente
passaggio da Linux. `cushion/src/win.rs` carica il PE a 64 bit e al posto di ogni funzione importata da una DLL mette quattro
istruzioni che si fermano nel nostro codice: la funzione è scritta lì, in Rust sicuro, sopra gli stessi processi, memoria,
file e terminale del cuscinetto. Stessa sandbox: il programma vede solo la cartella in cui si è (`C:\` è la sua radice finta).

**Le librerie** (`cushion/src/win/pe.rs`): una `.dll` accanto al programma si carica come su Windows. La libreria C di Microsoft
(`msvcrt`, `ucrtbase`, `vcruntime`) è sostituita dalla nostra, `apps/hcrt`: una DLL in Rust da mezzo MB e 1500 funzioni che gira
**dentro il programma**, quindi un suo difetto non tocca il sistema. Le funzioni di sistema più chiamate (ultimo errore, dati
per thread, serrature libere) si fermano nel passaggio stesso, senza disturbare il kernel (`fast` in `win.rs`): jq su 200 000
numeri è sceso da 20 s a 0,4 s sul banco di prova.

| Programma vero | Banco di prova | Nel kernel (QEMU) | Note |
|---|---|---|---|
| ripgrep 14.1.1 (Rust) | funziona | funziona | ricerca, cartelle, thread, pipe, JSON |
| yq 4.44.6 (Go) | funziona | funziona | legge, converte e modifica file |
| jq 1.7.1 (C, UCRT) | funziona | funziona | filtri, date, espressioni regolari, matematica |

**Eccezioni** (`apps/hcrt/src/seh.rs`, `cxx.rs`), anche loro dentro il programma: C++ di MinGW e di Visual C++ (tabelle di prima
del 2019 e di oggi), panic di Rust ripresi con `catch_unwind`, errori ripresi con `recover` in Go, `__try`/`__except`/`__finally`, gestori `AddVectoredExceptionHandler`,
`dynamic_cast` e `typeid`. Un errore della CPU (indirizzo sbagliato, divisione per zero, `int3`) arriva al programma come su
Windows: il sistema mette registri ed eccezione sul suo stack e salta a `haiku_fault` (`win_fault` in `win.rs`). Se nessuno la
prende il programma si chiude e il Terminale dice perché. Le tabelle di oggi non le scrive nessun compilatore libero: la lettura è
controllata su 450 funzioni di librerie vere (senza eseguirle), l'esecuzione su un nostro programma con le tabelle riscritte
(`apps/win/cpp-ms4.py`) e con LibreOffice, che all'avvio lancia e riprende decine di eccezioni.

Nessuno è ancora stato provato su un PC vero. Anche i programmi C e Rust compilati da noi con MinGW partono, con thread e DLL.

**Librerie a programma avviato.** `LoadLibrary` trova una `.dll` accanto al programma, nella cartella in cui si è o in quelle date con
`SetDllDirectory`, con le sue dipendenze, e la avvia (`HaikuLoad` in `win.rs`, `hcrt/src/start.rs`). Una libreria con codice resta in
memoria fino alla fine anche dopo `FreeLibrary`. Le nostre DLL non hanno i numeri di quelle di Windows: chi importa per numero passa
da `by_number` in `pe.rs`.

**Il registro** (`hcrt/src/reg.rs`) è uno per app: un file nella sua casa finta (`C:\home\user\.registro`) a cui si aggiunge in coda, quindi un
programma installato ritrova le sue impostazioni e non vede quelle degli altri. Parte vuoto: non racconta niente del computer.
Cartelle speciali, permessi e testi di COM: `hcrt/src/shell.rs`. Percorsi e testi di `shlwapi`: `hcrt/src/path.rs`. Privilegi di Windows,
flussi e collegamenti nei file e avvisi quando una cartella cambia non ci sono, e la risposta è quella che darebbe Windows.

**La rete** (`hcrt/src/ws.rs`) è Winsock intero dentro il programma, sopra gli stessi collegamenti di Linux (`cushion/src/net.rs`, da
`HaikuSock` in `win.rs`): nomi, TCP, IPv6, attese con `select`, `WSAPoll`, eventi e messaggi alle finestre. La prima volta il programma
resta fermo e lo decide la persona: nel Terminale con s o n, in una finestra con la fascia «vuole usare la rete» (`Finestra::fascia`). Se è
no, il programma riceve l'errore di Windows per «vietato». Le operazioni sovrapposte (`OVERLAPPED`, code di risposte, `ConnectEx`: la rete dei
programmi Go) partono subito se possono, se no le finisce il thread `watch` (`WAITS`, `advance`). Niente porte in ascolto, UDP oltre ai nomi,
funzioni richiamate alla fine, né accesso con l'utente di un dominio.

**Altri programmi.** `CreateProcess`, `system`, `_popen` e `_spawn…` (`hcrt/src/spawn.rs`) avviano un altro `.exe` nella stessa sandbox, con gli
stessi permessi: canali, ambiente, cartella, codice d'uscita, fine forzata (`HaikuSpawn` in `win.rs`). Riceve i tre canali e le sole maniglie
che chi lo avvia ha detto di passare (`Session::inherit`), con gli stessi numeri; `DuplicateHandle` ne dà una a un programma già avviato.
`cmd.exe` non c'è, quindi niente `|` e `>`; di suo `system` capisce `pause` e `cls`. Eventi, mutex, semafori e memorie
possono avere un nome (`known`, `Named`), e due programmi vedono davvero le stesse pagine (`mem::Zone`); un evento dice quando una cartella
cambia (`eyes`). Valgono fra i programmi di una stessa app: due app non si vedono. Un'app con le finestre finisce con l'ultimo dei
suoi programmi. Un indirizzo del web (`ShellExecute`) si apre nel Browser dopo che la persona ha detto Apri, ogni volta, anche senza il permesso
della rete: potrebbe portarsi dietro dei dati. I tasti del Terminale uno per uno (`_getch`, `_kbhit`): `hcrt/src/conio.rs`.

**Programmi fatti di più processi** (Chromium: Chrome, Edge, WhatsApp). I canali con un nome (`\\.\pipe\…`, `cushion/src/win/pipe.rs`) valgono
fra i programmi di una stessa app, a messaggi o a flusso, e finiscono in una coda (`CreateIoCompletionPort`) come la rete. Un programma può
scrivere codice e poi eseguirlo; una pagina resta comunque una cosa per volta. Ogni libreria di sistema ha la sua maniglia, così una funzione
chiesta per numero si sa di chi è. Prove: `apps/win/tubi.c` e `chiede.c` (quello che Chromium chiede prima di fidarsi del sistema: maniglie in
sola lettura, chi è la persona, COM). Parte senza la sua sandbox (c'è la nostra) e disegnato dal processore (`CROMO` in `finestre.rs`, per Chrome
ed Edge: senza il disegnatore 3D di riserva, che Edge aspetta per sempre).
- **Una libreria sola per tutti** (`cushion/src/win/image.rs`): le pagine di un programma nascono dal file quando servono, già corrette per il
  posto in cui stanno, e sono le stesse per ogni processo finché qualcuno non ci scrive. Quella di Chrome è di 308 MB, e la usano tutti i suoi processi.
- **Dentro il programma, senza fermarsi da noi** (`fast` in `win.rs`): blocchi, ore, chi sono. La memoria piccola (fino a 1 KB, `apps/hcrt/src/heap.rs`)
  e i cambi di alfabeto li fa `hcrt`: avviandosi WinMerge e WinRAR si fermano da noi un decimo di prima. L'ora viene dal contatore della CPU, coi numeri che
  `Win::tick` lascia nella pagina che Windows mostra a tutti.
- **I tasti battuti in fretta** arrivano tutti: ogni messaggio si porta il suo carattere e i suoi modificatori (`Msg::own`), e `GetKeyState` dice
  com'era la tastiera a quel punto, `GetAsyncKeyState` com'è adesso.
- **DirectWrite** (`huser/src/{dwrite,sfnt,com}.rs`), i caratteri di Windows per chi disegna il testo da sé: famiglie, misure, punti, curve, caratteri
  portati dal programma, e chi scrive quello che manca. Prova: `apps/win/lettere.c`. Le scritture dell'Asia mancano: il sistema non ne ha i caratteri.
- **I caratteri che un'app porta con sé** (`font.rs`, `Fonts::own`): quelli che il suo setup metterebbe in Windows finiscono in `Windows/Fonts` del suo
  pacchetto e li vede solo lei, coi loro nomi, grassetti e corsivi; lo stesso per `AddFontResourceEx`. Solo TrueType (`.ttf`). I file si guardano dove sono:
  in memoria va quello che si usa.

**Programmi a 32 bit, da Windows XP in poi** (28/12). Girano come gli altri, sulla stessa base di quelli Linux a 32 bit (§0): stesse chiamate, servite
dallo stesso codice. Di diverso c'è, in `cushion/src/win/x86.rs`, come passano gli argomenti (sullo stack, e li toglie chi è chiamato: ogni funzione
nostra deve dichiararne il numero giusto), il `TEB` in FS, lo stack e gli errori della CPU. `hcrt` e `huser` sono gli stessi sorgenti compilati due volte;
quello che cambia sta in `hcrt/src/{x86,seh32,cxx32}.rs` (eccezioni C e C++). Ogni struttura deve avere **la misura esatta** di Windows a 32 bit:
quattro byte di troppo e la guardia dello stack del programma lo chiude. `hcrt/src/old.rs` ha quello che chiamavano i programmi di allora (`msvcrt.dll`: testi
`_mbs…`, tabelle, `_ecvt`, `_spawn…`); il testo stretto che non è UTF-8 si legge come pagina 1252. Provati sul banco, dai siti ufficiali: WinRAR 7.01,
7-Zip 24.09, VLC 3.0 (riproduce un video) e mGBA (35-42 fotogrammi al secondo). Se un pacchetto ha le due versioni si apre quella a 64 bit.

**Non c'è, e il programma lo dice col nome della funzione:** libreria
C++ di Microsoft (`msvcp140`, se il programma non la porta con sé),
porte seriali, .NET, programmi a 16 bit (§0.5). **Scelte nostre:** il testo stretto è UTF-8, «\n» resta «\n» quando si
scrive, l'ora è UTC.

**App in un file solo (`.hwin`).** Un `.exe` aperto con doppio clic mostra la scheda di Installa: «Apri senza installare»
(gira in memoria, non resta niente) o «Installa». `desk/src/exe.rs` mette nel pacchetto il programma con tutta la sua cartella (se è dentro
`bin`, quella sopra) e la scheda lo dice; se invece sta fra le cose della persona (Download, Documenti, Scrivania…) prende lui e le `.dll` che importa. Nome, versione e icona scritti dentro; il resto è come per un'app Linux (`officina::Banco`): firma del computer,
casa e permessi suoi, comando nel Terminale (`jq.exe` diventa `jq`), Cestino per disinstallare. Il programma parte dalla sua cartella, e quello che ci scrive (molti tengono lì le impostazioni) sta coi suoi
file, sotto `.programma/`: la volta dopo è di nuovo al suo posto (`Root::{casa, app}`). Se manca una `.dll`, o è
.NET, la scheda lo dice e non installa. Un `.hwin` fatto su un altro computer si rifiuta: si passa l'`.exe`.

**Programmi di installazione.** Un `.msi` o un setup fatto con NSIS, Inno Setup o RAR **non si esegue**: `scarta/` lo legge e ne prende i file, il
nome, la versione e le voci del menu Start, poi è un `.hwin` come gli altri. Quello che il setup farebbe in più al computer (servizi, driver,
chiavi del registro, collegamenti) non succede. Si apre il primo programma del
menu Start; tutti si chiamano dal Terminale. Formati: file composto e tabelle di `.msi`, `.cab` (MSZIP, LZX); NSIS 2 e 3 (deflate, bzip2, LZMA,
interi o a pezzi); Inno Setup Unicode dalla 5.5 alla 6.5 (LZMA, LZMA2, deflate: le tabelle cambiano a ogni versione, quindi le voci dei file si
riconoscono dalla forma); RAR 5 (`scarta/src/rar.rs`), da solo o in coda al programma che lo apre; quelli fatti come Chrome
(`scarta/src/cromo.rs`), con un `.7z` fra le risorse dell'`.exe`, o in coda come il setup di 7-Zip (`sette.rs`: copie, LZMA, LZMA2, BCJ2): Edge lo chiude altre due volte, in un
programma che lo tiene aggiornato e in un `.msi`, e si apre lo stesso. Confrontati file per file con `msiextract`,
7-Zip, `innoextract` e `bsdtar`, o con le impronte scritte nel setup: 7-Zip 24.09,
Node 22.12 (LZX), NSIS 3.10, WinMerge 2.16.44, WinSCP 6.3.6, KeePass 2.58 e 2.60,
WinRAR 7.23, VLC 3.0.24, LibreOffice 26.8 (376 MB, 13 000 file: si leggono un pezzo per volta), Edge 159 (296 MB, 1 GB aperto: per prepararlo
servono 2,2 GB di memoria). Delle lingue di un `.msi` si tengono italiano e
inglese.

**App nuove di Windows** (`scarta/src/msix.rs`): `.msix`, `.appx` e i gruppi `.msixbundle`, `.appxbundle`, dove si prende il pacchetto a 64 bit (o a 32). Sono
uno ZIP: i file vanno dove il programma crede di averli (`VFS/ProgramFilesX64` è `C:\Program Files`), il registro già pronto (`Registry.dat`, `User.dat`) diventa il
suo, e i tipi di file del manifesto diventano quelli dell'app (`opens`). Un `.appinstaller` dice solo dove sta l'app: la scarica l'officina. Girano i programmi di sempre messi in
questa scatola («full trust»); la scheda dice chiaro quando non si può: le app cifrate dallo Store (`.eappx`, `.emsix`), che non si aprono e non si
aggirano, quelle del modello UWP e quelle fatte con WinUI. Provati: la lettura con i pacchetti veri di Windows App SDK; 7-Zip e WinMerge aperti da un `.msix`
fatto da noi. **Non ancora:** le librerie che un'app si aspetta dallo Store (`VCLibs`), l'identità del pacchetto, i pacchetti di sola lingua.

**Quelli che non sappiamo leggere girano** (fatti con InstallShield, Wise, o in casa; Inno Setup prima della 5.5; con una password; quelli che scaricano il
resto). Il doppio clic li apre nella sandbox come programmi qualunque, con un disco `C:` vuoto: si seguono le loro pagine, e quando hanno finito
quello che hanno lasciato lì (file, chiavi del registro, collegamenti del menu Start) diventa la scheda di Installa, e poi un `.hwin`
(`Run::lascia` in `desk/src/linux.rs`, `raccolto` in `scarta/src/setup.rs`). Al computer non tocca niente: chi si ferma a metà non lascia tracce. L'app tiene i
percorsi che il setup ha scritto nel registro. Un'app portatile, che si scompatta accanto al suo `.exe`, vale uguale. Servizi, driver e riavvii
rispondono come a chi non può o ha già finito. Se si ferma un programma chiamato dal setup, la finestra dice quale funzione mancava.
Provati facendoli girare apposta: 7-Zip 24.09 a 32 bit, WinRAR 7.01 a 32 bit, mGBA (Inno Setup, scritto in Delphi), VLC
Portable (NSIS). **Non ancora:** quelli a 16 bit, e un `.msi` chiamato dal setup.

**Programmi grandi e link.** Spacchettare in memoria va bene finché il programma è piccolo (il kernel ha 160 MB suoi). Oltre, lo prepara
l'**officina** (§0), che gira nel layer con la memoria delle app e scrive il pacchetto a pezzi sul disco: stesso lettore (`scarta/`), stesso
risultato (`scarta/src/app.rs`). È lei anche quando in Installa si incolla l'indirizzo `https` di un `.exe`, di un `.msi` o di uno `.zip`:
lo scarica, mostra nome e misura, e aspetta il sì. Provati: mGBA dal suo setup (51 MB) e Chrome (717 MB) ed Edge dai loro link.

**WhatsApp** (`apps/officina/src/sito.rs`). Su Windows è web.whatsapp.com dentro Edge, e qui è uguale: in Installa o con `apt install` si scrive
`whatsapp`, l'officina chiede al sito nome e icona, prende l'Edge di adesso da Microsoft (impronta controllata) e fa un `.hwin` con la chiave
`site` ([package-format.md](package-format.md) §3): parte da solo su quel sito, senza indirizzi né schede, con la sua casa e i suoi permessi. Chi ha
già Edge non occupa il posto due volte: i pezzi uguali Kintsugi li tiene una volta sola.

**Foto, film e file grandi.** Quello che non è in memoria il programma lo legge dal disco a tratti (`View::dal_disco`), con la sua misura vera; per
cambiarlo entra in memoria, quindi solo fino a 32 MB. Una foto di cui restano solo i pixel torna prima un file (`importa::rifai`); una foto che il
programma riscrive torna una foto quando ha smesso di scriverla, coi byte che ha scritto lui (`importa::torna_foto`).

**File scaricati e allegati.** «Scegli file» Edge lo chiede da un altro suo processo, senza finestre: la domanda compare su quella che si vede e la
risposta torna a lui (`Screen::asker`). Quello che Chrome, Edge, WhatsApp e le app Linux e Mac finiscono di scaricare va in Download della persona
(`Run::scarica`), con un nome libero; finché è a metà (`.part`, `.crdownload`, `.download`…) resta fra i file del programma. Oltre 32 MB passa dal disco
un MB per giro (`Tree::give`, `Fs::consegna`), anche se il programma intanto si chiude, e se non ci sta il programma lo viene a sapere. Un documento che un programma vuole aprire (`ShellExecute`) lo apre la scrivania con la sua
app, dopo un sì, e solo se è della persona (`Run::vero`). La rete ha solo TCP e i nomi: HTTP/3 e le chiamate (UDP) no, e chi li prova passa ad altro.

Di Wine e Proton si usa solo ciò che dice la documentazione pubblica: nessun codice, né loro né di Microsoft.
Prove: `cushion/tests/win.rs` (`apps/win/*.c`), `desk/tests/linux.rs` (`programma_windows`); una riga a scelta come per Linux
(`PROVA=`); programmi veri nel kernel con `x86/scripts/test-win.sh CARTELLA`, con le finestre e la rete `test-win-app.sh PROGRAMMA PASSI…`; un `.exe`
installato, ritrovato dopo il riavvio e lanciato: `x86/scripts/test-hpk.sh`.

## 0.2 Le finestre dei programmi Windows (22/12/2026)

Tre pezzi, e il sistema vede solo punti ed eventi:

1. **Nel programma**, `apps/huser`: una DLL in Rust che prende il posto di `user32` e `gdi32`. Finestre, messaggi, timer, disegno,
   testo (con i caratteri di HaikuOS, nella sua `C:\Windows\Fonts`), figure, immagini, cursori. Un suo difetto non tocca il sistema.
   **I controlli** sono scritti da noi con l'aspetto di HaikuOS: pulsanti, spunte e scritte (`ctl.rs`), caselle di testo (`edit.rs`),
   barre (`scroll.rs`), elenchi (`list.rs`), menu a tendina (`combo.rs`), finestre di dialogo e avvisi (`dlg.rs`), appunti (`clip.rs`).
   Quelli di `comctl32`: barra degli strumenti (`tools.rs`) con le figure di sempre disegnate da noi, cartellini (`tips.rs`), schede
   (`tabs.rs`), cursore, frecce, avanzamento e riga di stato (`bars.rs`), elenchi a colonne e a icone (`view.rs`, `header.rs`), alberi
   (`tree.rs`), elenchi di immagini e procedure messe una sull'altra (`common.rs`), impostazioni a schede (`PropertySheet`, `sheet.rs`),
   anche come procedura guidata (Indietro, Avanti, Fine), fasce e menu a tendina con le figure (`ReBar`, `ComboBoxEx`: `band.rs`), la
   casella ricca (`RichEdit`, `rich.rs`): un colore e un carattere per tutto il testo, niente RTF. Finestre dentro la finestra (`mdi.rs`), una alla volta e
   sempre grandi quanto il posto che c'è; chi vuole sapere le cose prima degli altri (`SetWindowsHookEx`, `hook.rs`), solo dentro il suo programma.
   Di `gdiplus` immagini e figure coi bordi sfumati (`plus.rs`; i file li legge Prisma). COM, tabelle e valori, versioni e impronte stanno in
   `apps/hcrt/src/{ole,ver,hash}.rs`.
   Di `shell32` le icone e i tipi dei file, e copiare, spostare o cancellare cartelle intere (`files.rs`): cancellare è per sempre, e lo dice.
   Chi si fa da sé l'albero delle cartelle chiede a `IShellFolder` (`folder.rs`): la cartella della persona, «Questo computer» e il disco.
2. **Nel cuscinetto**, `cushion/src/screen.rs`: per ogni finestra i punti da mostrare, e gli eventi di tastiera e mouse che il programma
   non ha ancora preso. Non sa niente di Windows: è lo stesso delle app Linux (§0.3).
3. **Nella scrivania**, `desk/src/apps/finestre.rs`: il programma è uno e ogni sua finestra è un foglio, con titolo, posto e misura di
   HaikuOS. La × chiede al programma, che può voler salvare; se non risponde la seconda la ferma. I menu e gli elenchi aperti stanno sopra
   a tutto, possono uscire dalla finestra (`App::sopra`) e un clic altrove li chiude. Un avviso ferma la finestra sotto: toccarla riporta
   davanti l'avviso. Chi ospita finestre parla al sistema con `App::chiede`.

**I menu** (`apps/huser/src/menu.rs`) li mostra la scrivania: la barra del programma sta nella barra in alto, il tasto destro apre il
nostro menu. Quelli dentro ad altri menu sono in fila («Esporta › PNG»); quello che il programma aggiunge al menu di sistema sta sotto
«Altro». Il programma manda solo le voci (`screen::Item`) e riceve il numero di quella scelta.

**Apri e Salva** (`apps/huser/src/comdlg.rs`): il file lo sceglie la persona in una finestra di File (`desk/src/apps/files/scelta.rs`),
che dice chi lo chiede. Il programma dalla sua sandbox vede solo i file scelti, al loro percorso, e per salvare può creare solo quel nome
(`Root::{mount, posto}` in `desk/src/linux.rs`); il resto della cartella per lui non c'è. Chi salva passando da un file provvisorio
funziona: rinominato, il contenuto arriva nella cartella vera. Un file che il programma scrive lì accanto con un altro nome, invece,
resta nella sandbox e si perde quando finisce. La richiesta (`screen::Pick`) non sa niente di Windows: può servire anche alle app Linux.

**Una cartella** (`SHBrowseForFolder`, `IFileDialog`; `apps/huser/src/shell.rs`) si sceglie nello stesso posto, e la finestra dice che il programma
vedrà e potrà cambiare tutto quello che c'è dentro. Se il programma vuole un file o una cartella (un «Apri» con un nome finto, come WinMerge), si
può scegliere l'uno o l'altra, e la fascia dice quale dei due (`Pick::any`).
**Gli appunti come oggetto** (`OleSetClipboard`, `board.rs`): il programma promette tutti i suoi formati e li dà quando servono; il testo arriva subito anche
alle altre app, e chi vuole sapere quando cambiano (`AddClipboardFormatListener`) lo sa quando torna davanti. **Il carattere e il colore** (`pick.rs`) sono finestre nostre dentro il programma.

**Scelte nostre:** la cornice è sempre quella di HaikuOS, quindi per il programma la finestra è tutta contenuto (chi si disegna un titolo suo lo dice rispondendo a `WM_NCHITTEST`: `heads` in `msg.rs` ne misura la riga, `screen::Head`, che sparisce coi suoi tasti; le schede che ha lì le mostra il sistema a destra, `App::schede`, e quello che non è un elenco di schede sale com'è con la barra unica. Regola di Ivan, 22/12/2026: le funzioni restano dove le mette il programma, l'aspetto è il nostro); i colori sono quelli di
giorno a ogni ora, perché molti programmi li danno per fissi; un punto del programma è un punto della scrivania (96 per pollice).
Gli appunti (testo) un programma li legge e li cambia solo mentre una sua finestra è davanti: da dietro non può spiare quello che si copia.
`./programma.exe` nel Terminale, se ha le finestre, si apre come il suo file. Niente DirectX e OpenGL.
Nel titolo c'è solo quello che scrive il programma: il nome dell'app non si aggiunge (`App::solo_titolo`).

**I giochi.** Il suono (`waveOut*` in `wave.rs`, DirectSound in `dsound.rs`) passa da un mescolatore solo per programma (`mix.rs`), che lo
manda al motore audio con `HaikuSound`; ne tiene pronti 60 millesimi. Senza una scheda scorre muto, al suo tempo. Un tasto tenuto resta
giù finché non lo si lascia (`Event::KeyUp`, `App::su`). Una finestra senza titolo grande come lo schermo lo prende tutto; **F11 la riporta
sempre in un foglio**, rimpicciolita se non ci sta (`Window::full`). A chi chiede OpenGL la finestra si apre e il contesto no: chi ha un
disegnatore suo usa quello (`play.rs`); quelli con SDL si avviano già così. Il 3D vero aspetta il Vulkan del motore grafico.
Un file aperto come memoria (`MapViewOfFile`) torna nel file quando lo si chiude, si chiama `FlushViewOfFile` o il programma finisce:
lì gli emulatori tengono i salvataggi.

**I controller di gioco** (`cushion/src/input.rs`). Per i programmi Linux `/dev/input/eventN`, che SDL cerca da sé perché `udev` non c'è; per quelli Windows
XInput (tutte le versioni, anche per numero) e `joyGetPosEx`. Il programma vede sempre un Xbox 360, qualunque sia quello vero. Li ha solo chi è davanti: gli
altri li vedono fermi, e la loro vibrazione smette. Prove: `cushion/tests/pad.rs`, `controller_windows` (`apps/win/controller.c`, `gioco.c`). **Manca** DirectInput.
**Trascinare** (`apps/huser/src/drag.rs`). La scrivania sa quali finestre prendono file (`Window::drops`); quando la persona ne lascia lì,
li dà al programma come se li avesse scelti in «Apri» (`App::molla`, `Event::Drop`), e niente altro. Il programma li riceve con
`WM_DROPFILES` o con `IDropTarget`: a questo si chiede per due secondi se li vuole, perché Chrome lo domanda a un altro processo. Si
possono copiare o usare dove sono, mai spostare. `DoDragDrop` porta quello che vuole il programma da una parte all'altra delle **sue**
finestre: fuori non esce niente. Mancano: trascinare da un programma alla scrivania, l'immagine sotto il puntatore.

**Stampare** (`apps/huser/src/print.rs`). Per i programmi c'è una stampante sola, «Stampa di HaikuOS»: ogni pagina è un'immagine a 300
punti per pollice, e tutte insieme un PDF (strisce di 256 righe al massimo, tagliate dove non passa una scritta: chi stampa non tiene
mai la pagina intera). Finito il lavoro il PDF va in Documenti e si apre in Anteprima con la domanda «Stampa» già pronta
(`HaikuWindow` 19, `Screen::print`, `Req::Stampa`): stampante, copie e pagine si scelgono lì, quindi `PrintDlg` non mostra niente.
LibreOffice sulla carta scrive con Direct2D (`d2d.rs`, solo `ID2D1DCRenderTarget`) e mette le foto con GDI+ (`plus.rs`, che ora sa girare
e tratteggiare). Il testo nel PDF è disegnato: non si seleziona. Massimo 16 MB per lavoro; manca «Imposta pagina» (`PageSetupDlg`).

**I programmi che si disegnano i controlli da sé** (LibreOffice, Qt, WinRAR in parte) chiedono a Windows l'aspetto di ogni pezzo con i
temi (`uxtheme`): `theme.rs` risponde col nostro, per 17 tipi di controllo (pulsanti, caselle, schede, barre, menu, cursori, elenchi).
Un tipo che non conosciamo non ha tema, e il programma fa come farebbe senza. Colori, carattere e forme delle lettere vengono sempre da
noi (`GetSysColor`, `SystemParametersInfo`, `glyph.rs`). Sulle immagini con la trasparenza i pezzi lasciano vuoti gli angoli (`Job::keep`).

**I menu dei programmi fatti con Qt**: sono finestre senza titolo né padrone, messe sopra a tutto: `screen()` in `wnd.rs` le mostra come menu della finestra davanti.

**Come si presenta ogni famiglia di programmi.** La barra del titolo è sempre la nostra; quello che sta sotto dipende da chi lo disegna:

| Famiglia | Esempi | Chi disegna | Che cosa facciamo |
|---|---|---|---|
| Controlli di Windows | 7-Zip, WinMerge, PuTTY, WinRAR | noi (`huser`) | tutto col nostro aspetto; le funzioni restano dove le mette il programma |
| Qt, GTK | mGBA, VLC | la libreria del programma | i pezzi li chiede ai temi (`theme.rs`) o prende colori e carattere nostri; menu nostri dove li chiede al sistema |
| Schede nel titolo | Chrome, Edge, WinMerge | il programma | i suoi tasti spariscono; le schede salgono nella barra nostra (`Head`) |
| Identità propria | DaVinci Resolve, Office | il programma | sotto la barra non si tocca niente |
| Schermo intero | giochi, emulatori | il programma | tutto lo schermo; F11 li riporta in un foglio |

**Programmi veri**, i puzzle e PuTTY compilati da noi dai sorgenti con MinGW, 7-Zip e WinMerge come li danno i loro autori, usati nella scrivania del banco di prova (mai su un PC vero). I puzzle, PuTTY, 7-Zip e WinMerge anche nel kernel in
QEMU: installati e aperti, e PuTTY collegato e usato con la rete del kernel:

| Programma | Che cosa si è provato |
|---|---|
| Puzzle di Simon Tatham (una quarantina di giochi in un file) | 8 giochi: menu, mouse, tastiera, soluzione, finestra delle impostazioni |
| 7-Zip 24.09 (quello ufficiale, dal suo `.msi`) | dalla finestra: cartelle, archivio creato, aperto, estrazione, impostazioni; in italiano, coi suoi testi. Dal terminale: `.7z`, `.zip`, `.tar.gz`, password, prova di velocità |
| WinMerge 2.16.44 (quello ufficiale, dal suo setup) | due file a confronto: differenze, dettaglio, copia da un lato all'altro, salva, annulla; due cartelle, anche della persona, scelte con «Sfoglia…»; finestra ingrandita e ridotta; in italiano |
| Google Chrome 160 (quello ufficiale «for Testing», 717 MB) | solo sul banco di prova: si apre in una ventina di secondi; pagina iniziale, indirizzo scritto a mano coi suggerimenti, una pagina con JavaScript, WebAssembly, disegno e un pulsante, e una voce di Wikipedia dalla rete vera. Non provati: video, suono, file scaricati, accesso a un account, il kernel |
| Microsoft Edge 159 in italiano (quello ufficiale, dal suo `.msi`, 296 MB) | pagina iniziale con immagine, preferiti, schede nella barra nostra, indirizzo scritto a mano, una voce di Wikipedia dalla rete vera. Nel kernel in QEMU, con 8 GB: installato dal link ufficiale con `apt install` in circa 18 minuti, la pagina iniziale e la stessa voce di Wikipedia, aperta con `msedge it.wikipedia.org/wiki/Haiku` (3-4 minuti: l'emulatore è lento, ed Edge ogni tanto avvisa che la pagina non risponde). Non provati: Copilot, accesso a un account, video, suono, file scaricati, le app fatte con WebView2 |
| WhatsApp (web.whatsapp.com dentro Edge 159) | solo sul banco di prova: installato scrivendo `whatsapp`, dalla rete vera, e aperto fino al codice da inquadrare; nessun telefono collegato, quindi le chat non le abbiamo viste. In una pagina di prova nostra: file scelti, trascinati e scaricati, copia e incolla di testo. Mancano microfono, telecamera e chiamate; le notifiche non sono provate |
| VLC 3.0.24 (quello ufficiale, dal suo `.msi`) | un video e una canzone, col suono a tempo; schermo intero, menu col tasto destro, scelta dei file, preferenze; in italiano. I video li disegna il processore. Nel kernel in QEMU: installato, aperto, un video scelto con «Apri file» (a scatti: l'emulatore è lento) |
| WinRAR 7.23 in italiano (quello ufficiale, dal suo setup) | archivio RAR e ZIP creati e riaperti, uno ZIP fatto altrove, «Estrai in» con l'albero delle cartelle, parola chiave (quella sbagliata è rifiutata), vedere un file e cercarci dentro, Assistente, configurazione; dal Terminale anche `Rar.exe`. L'avviso della versione di prova è una pagina web: per ora la sua finestra esce bianca, col solo «Ok». Nel kernel in QEMU: installato, aperto, un archivio creato |
| LibreOffice 26.8.3 in italiano (quello ufficiale, dal suo `.msi`, 376 MB) | Writer: un documento scritto, salvato in `.odt`, riaperto, copia e incolla, esportato in PDF; Calc: numeri e una somma; Impress: una presentazione nuova. I suoi 127 caratteri per i documenti, il correttore, l'aiuto. La prima volta si riavvia da sé, come su Windows, e chiede la rete per cercare aggiornamenti: si può dire di no. Nel kernel in QEMU, con 6 GB: installato dal link ufficiale con `apt install` in circa 9 minuti, una lettera scritta e salvata. Non provati: Base, Draw, stampa, macro, oggetti di altri programmi in un documento |
| LBreakoutHD 1.2 (gioco 2D, quello ufficiale) | menu, una partita coi tasti tenuti, suono, schermo intero e ritorno in un foglio |
| mGBA 0.10.5 completo (quello ufficiale, fatto con Qt 5, dal suo setup) | menu e Impostazioni in italiano, scorciatoie, «Carica ROM…» con la nostra finestra dei file, il nostro `haiku-gba.gba` a velocità piena. All'avvio dice che manca OpenGL: si chiude e disegna col processore. Installato e aperto anche nel kernel in QEMU |
| mGBA 0.10.5 (la versione senza menu, `mgba-sdl.exe`) | il nostro `gba/haiku-gba.gba`: scrivania, icone, terminale, coi tasti |
| PuTTYgen 0.83 | chiave Ed25519 creata muovendo il mouse, e salvata da Salva |
| PuTTY 0.83 | impostazioni, sessione salvata nel registro, carattere e colore; SSH con un server di prova sullo stesso computer: impronta, password, comandi, colori, `top` a schermo intero, uscita |

Gli altri sono programmi nostri: `apps/win/{finestra,controlli,menu,apri,barre,elenchi,cartella,scegli,chiama,portatile,schede,fasce,documenti,titolo,suono,dase,lettere,chiede,sito}.c`. **Manca** l'area di notifica.
Di `comctl32` mancano i gruppi negli elenchi, le colonne spostate col mouse, i calendari e le figure di un trascinamento;
di `RichEdit` i colori e i caratteri diversi nello stesso testo. Di GDI+ testo e sfumature. Elenchi (`LISTBOX`) a più colonne e trascinamento di file no. Prove: `finestra` e `controlli` in `cushion/tests/win.rs`,
`finestre`, `dialogo_windows`, `menu_windows`, `apri_e_salva_windows`, `barre_windows`, `elenchi_windows`, `cartella_windows`, `scegli_windows`, `schede_windows`, `fasce_windows`, `documenti_windows`, `titolo_windows`, `suono_windows` e `dase_windows` (chi si disegna tutto da sé) in `desk/tests/linux.rs` (con `FOTO=cartella` salvano le immagini; un `.exe` a scelta con `prova_exe`, `SUONO=file.wav` salva quello che si sente, `RETE=porta` manda le pagine `http` a un server di prova su questo computer), `x86/scripts/test-hpk.sh` nel kernel.

## 0.3 App Linux con le finestre (22/12/2026)

`apt install mousepad`, o il nome nella finestra Installa: l'app va in Applicazioni come le altre e si apre in fogli di HaikuOS,
in italiano, coi caratteri del sistema. Lo schermo è quello delle finestre Windows (`screen.rs`, `finestre.rs`); sopra c'è una parte per lato:

1. **Nel cuscinetto**, `cushion/src/wayland.rs`: il nostro lato di Wayland, scritto dalle specifiche. Il programma si collega a
   `/run/user/1000/wayland-0` (`unix.rs`: socket con un nome, descrittori che passano fra processi, `memfd`) e disegna in una memoria
   che leggiamo direttamente; copiamo solo il riquadro che dice di aver cambiato. Finestre, menu e sottomenu (girati o spostati se escono dallo schermo),
   dialoghi, misura, tastiera italiana (`keymap`), rotella, forma del puntatore, appunti di testo.
2. **Nell'officina**: chi usa GTK 3 e 4, Qt 5 e 6 o SDL porta con sé anche le icone, le impostazioni e il pezzo che parla Wayland.
   Restano fuori D-Bus e servizi (`SENZA`). L'app parte da `usr/lib/haiku/avvia`, che la prima volta prepara gli
   elenchi (schemi, immagini, tipi di file) che di solito prepara l'installazione, e dice alle librerie di disegnare col processore.
3. **Apri e Salva** (`cushion/src/dbus.rs`): l'app trova un D-Bus con un servizio solo, quello con cui le app Linux chiedono un file
   (`org.freedesktop.portal.FileChooser`). Diventa un `screen::Pick`, come per Windows: si apre la finestra File, e l'app vede solo il file
   scelto. GTK 4 e Qt lo usano da sé; le app GTK 3 con una finestra loro ci passano con `apps/hgtk` (18 KB, `LD_PRELOAD`).
4. **Nella scrivania**, `Run::app`: i caratteri del sistema (Inter, Source Serif, JetBrains Mono) e un tema di puntatori finto
   (`haiku_cushion::pointers`), dove la punta di ognuno dice che forma è: così anche GTK 3 e Qt 5 cambiano il nostro.

5. **Finestre di tipo vecchio** (`cushion/src/xwm.rs`): chi può volere X11 (anche solo ogni tanto, come Krita) si porta dietro `Xwayland`, che parte
   quando qualcuno lo cerca (`Session::wake_x11`), gira nella sua sandbox e fa di ogni
   finestra una superficie Wayland. Il gestore delle finestre è il nostro: misura, posto, menu, tastiera, titolo, chiudere, appunti.
6. **Suono** (`cushion/src/pulse.rs`): il protocollo di PulseAudio verso il motore audio del sistema (`World::audio`); chi usa ALSA ci passa
   con un pezzo di `libasound2-plugins`. Provato campione per campione.
7. **3D**: OpenGL e Vulkan li fa Mesa col processore (`TRE_D` e `MESA` nell'officina). Il nostro motore grafico, quando sarà pronto, prende il suo
   posto con una scheda in `usr/share/vulkan/icd.d`: sopra Vulkan, Mesa sa già fare OpenGL (Zink); il progetto è in
   [grafica-3d.md](grafica-3d.md).
8. **Comandi dei giochi**: tutto lo schermo (`Window::full`), tasti che restano giù finché li si tiene, puntatore fermo e nascosto mentre il
   mouse gira lo sguardo (`Window::lock`, `Event::Push`). Con Super o Alt+Tab il puntatore torna alla scrivania.

**Cosa parte** (installato da Ubuntu con la finestra Installa e aperto sul banco di prova, 22/12/2026):

| Tipo | Partono |
|---|---|
| Ufficio e testo | LibreOffice Writer (in italiano: scritto e salvato nei Documenti), AbiWord, Gnumeric, Mousepad, editor di testo di GNOME, FeatherPad, TeXstudio |
| PDF e appunti | Evince, Okular (senza le icone della barra), Xournal++ |
| Immagini e disegno | Inkscape, darktable, gThumb, Drawing, Blender (col suo 3D), Krita (il caricamento è lungo), Scribus |
| Video e musica | Kdenlive, Shotcut, OBS, HandBrake, Audacity, LMMS |
| Per chi programma | Godot 3, Kate, OpenSCAD, xterm, Konsole, Console di GNOME, tmux |
| Giochi | OpenTTD, Battle for Wesnoth, Blob Wars, scacchi e Mine di GNOME, solitari di KDE, Tux Paint, Frozen Bubble |
| Giochi 3D (col processore) | OpenArena (una partita a schermo intero, con mouse e tasti), 0 A.D., Neverball, SuperTuxKart, Extreme Tux Racer, Minetest, SuperTux, Teeworlds, Hedgewars, Warzone 2100: gli altri fino al menu, velocità non misurata |
| Catalogo di GNOME | 51 su 55, fra cui Musica, Mappe, Meteo, Lollypop, Secrets, Epiphany. No: Dischi (vuole i servizi), Geary (vuole un portachiavi), Amberol (si ferma) |
| X11 | Xfig, Xpdf, IDLE (Tk), X-Moto |
| Da Flathub vero (23/12/2026, solo sul banco) | GIMP 3.2, Blender 5.3 (un minuto prima di disegnare), FreeCAD, LibreOffice, Firefox, Thunderbird, Telegram, VLC, Obsidian, VSCodium, Godot 4, Komikku, Foliate, Wike, Fragments, Amberol, Secrets, Podcast; SuperTuxKart (una corsa vera), Luanti |
| Steam a 64 bit | la finestra, anche nella scrivania dopo Installa, fino alla pagina «Accedi» |
| Strumenti | Dolphin, Gwenview, Calibre, Galculator, calcolatrice di GNOME, KCalc, KeePassXC, qBittorrent, QDirStat, analizzatore del disco di GNOME |

Partire vuol dire finestra giusta, italiano, mouse e tastiera; non ogni funzione è stata provata. Usate più a fondo (scrivere, menu, salvare):
Galculator, Mousepad, calcolatrice di GNOME, KCalc, LibreOffice Writer. **Nel kernel**, in QEMU: Galculator, Mousepad e Drawing (Python). Mai su un PC vero.

**Steam** (`apps/officina/src/steam.rs`): `steam` in Installa prende l'elenco dei pezzi dal sito di Valve (circa 700 MB), controlla le
impronte e mette il client a 64 bit nell'app, che si apre senza il contenitore di Valve. Il login lo fa la persona. **Ancora no:** i giochi a
32 bit (il sistema li esegue, vanno ancora presi con le librerie di Steam) e Proton (i giochi Windows).

**Cosa non parte:** Firefox, Chromium e Thunderbird da Ubuntu, che lì sono solo `snap` (si prendono da Flathub).
Discord parte ma mostra la finestra solo dopo aver raggiunto il suo sito: da provare con la rete vera. **Mancano a tutte:** accelerazione video, trascinamento fra app, notifiche; un tipo di file detto a parole (`image/*`) mostra tutti i file.

Pezzi scritti per loro, che servono a tante altre:
- **Pagine gemelle** (`Mem::twin`): lo stesso file visto due volte, per scriverci e per eseguirlo, è la stessa memoria. Ci contano Python con le
  finestre (libffi) e LibreOffice. Una pagina resta o scrivibile o eseguibile, mai tutte e due insieme.
- **Processi come descrittori** (`pidfd`, `SO_PEERPIDFD`), **sigilli** dei file in memoria, `signalfd`, pipe con un nome, lucchetti che
  avvisano se chi li tiene muore: senza, si fermano Telegram, Firefox, GIMP e Steam. Una domanda a cui non si sa rispondere dà un errore,
  mai uno 0: GIMP lo prendeva per il descrittore 0 e lo chiudeva.
- **Chi avvia e se ne va** (VS Code): se il primo processo finisce bene senza aver mai aperto una finestra, l'app è il figlio che resta.
- **SDL 2 senza scheda video** (`apps/hgtk/src/sdl.rs`): SDL su Wayland mostra le immagini solo con OpenGL; qui passano dalla nostra memoria.
- **Consigliati col nome dell'app** (`openttd-opengfx`) e **impostazioni copiate da `ucf`**: senza, OpenTTD è senza grafica e LibreOffice non parte.
- Un'app può chiedere **una cartella intera** (portale versione 3): si apre la finestra File, e vede solo quella.

**Da un link GitHub:** un progetto in C, C++ o Vala con GTK o Qt si compila con la finestra Installa (`configure`, CMake, Meson, qmake). Fatto con i
sorgenti veri di Galculator (GTK, 5 minuti) e FeatherPad (Qt, 10 minuti), aperti e usati, e di Mine di GNOME (Vala, compilato). Chi c'è già in Ubuntu
si installa molto prima col suo nome.
**Peso:** 114 MB Galculator, 161 KCalc, 467 LibreOffice Writer, quasi tutto librerie che Kintsugi tiene una volta sola per tutte le app.

Prove: `cushion/tests/way.rs` (`finestra`, un programma che parla Wayland senza librerie; `prova` per un'app a scelta), `canali` in
`cushion/tests/linux.rs`, `finestra_installa` in `desk/tests/linux.rs` (`NOME=mousepad PASSI=testo:ciao FOTO=cartella`),
`POI="75 t:12+3 k:ret 3" ATTESA=170 RAM=2048 x86/scripts/test-app-linux.sh galculator 45` nel kernel.

## 0.4 Programmi del Mac (28/12/2026)

`./programma` nel Terminale, anche in catena con quelli Linux e Windows. Un programma del Mac (Mach-O a 64 bit, per Intel, per Apple Silicon o per
tutti e due) lo fa partire **un programma solo, nostro**, `apps/hmac` (Rust; nel kernel sta compresso a pezzi, 3 MB, e si scioglie solo quello che serve): il cuscinetto lo avvia al suo posto
(`is_mac`, `HMAC` in `cushion/src/lib.rs`), lui mette in memoria programma e librerie e gli dà un migliaio di funzioni di `libSystem` scritte
da noi. Gira **dentro la sandbox del programma**, quindi un suo difetto non tocca il sistema, e sotto usa le chiamate del
cuscinetto che servono già alle app Linux: al kernel non si aggiunge niente.

- **Caricatore** (`dyld.rs`): i due modi di collegare (tabelle vecchie e «chained fixups»), librerie accanto al programma (`@rpath`,
  `@loader_path`), variabili per thread, `dlopen`. Una pagina o si scrive o si esegue. Una funzione che manca non impedisce di partire:
  ferma il programma quando la chiama, e dice il suo nome.
- **Libreria di sistema:** testo, numeri, memoria, file, processi, thread, segnali, orologi, rete (`kqueue`), espressioni regolari,
  `sysctl`; e la risalita della pila (`unwind.rs`) per i panic di Rust e le eccezioni.
- **C++** (`cxx.rs`): eccezioni, tipi a programma avviato e `new` sono nostri, dalla specifica «Itanium C++ ABI». `libc++` è quella di LLVM,
  libera (Apache 2.0 con eccezione), portata dentro `hmac` senza modifiche, e così zlib: `apps/hmac/libere/LEGGIMI.md`.
- **Librerie di Apple, scritte da noi:** CoreFoundation (`cf.rs`: testi, numeri, elenchi, dizionari, date, indirizzi, lingua), impronte di CommonCrypto (`digest.rs`), `libffi` (`ffi.rs`: chiamare funzioni coi tipi decisi a programma avviato,
  senza generare codice).
- **Objective-C** (`objc.rs`, `runtime.rs`, `block.rs`), la lingua delle app del Mac: classi, messaggi (la strada già fatta si ricorda, in assembly),
  chi tiene cosa, riferimenti deboli, `autorelease`, blocchi, categorie, eccezioni in comune col C++. Le classi di Apple si scrivono in Rust con
  `class!` e un oggetto di CoreFoundation **è** anche quello di Foundation, senza copie.
- **Foundation:** testi, numeri, date, indirizzi (`found.rs`), elenchi e dizionari (`coll.rs`), property list e JSON (`plist.rs`), file, pacchetto
  dell'app e preferenze (`folder.rs`, salvate in `~/Library/Preferences`), eccezioni, avvisi, KVO, `NSInvocation`, thread e operazioni (`notes.rs`),
  il giro degli eventi (`runloop.rs`) e i lavori in fila di Grand Central Dispatch (`gcd.rs`). Una classe che manca c'è, vuota, e dice il suo
  nome quando le si chiede qualcosa. Date, numeri e calendario in sette lingue
  (`format.rs`). Manca ancora `NSURLSession`.
- **AppKit**, le finestre: parla Wayland col cuscinetto (`way.rs`), come le app Linux, e ogni finestra è un foglio della scrivania. Colori, percorsi e
  immagini (`quartz.rs`, `paint.rs`, `shots.rs`), caratteri del sistema (`text.rs`), viste e finestre (`view.rs`), eventi, programma e finestre che
  aspettano una risposta (`app.rs`), menu e scorciatoie (`menu.rs`: **i menu dell'app stanno nella barra di sistema**, come sul Mac: quello dell'app si apre dal suo nome, e gli altri
  prendono il posto dei nostri; il Command del Mac è il nostro Ctrl),
  appunti (`board.rs`), bottoni, caselle, tendine, scritte e avvisi coi colori di HaikuOS (`knobs.rs`), Apri e Salva (`panel.rs`: si apre la finestra
  dei file del sistema, e il programma vede solo il file, o la cartella, scelto).
- **Chi converte un file** lo scrive accanto a quello di partenza: a un'app (Linux o Mac) che ha avuto `nota.wav` si lascia creare lì `nota.flac`, cioè un
  file **nuovo** con lo stesso nome e un'altra estensione. Non può toccare quelli che ci sono già, né creare programmi o copie nascoste; al massimo
  256 per cartella (`View::accanto` in `desk/src/linux.rs`).
- **App scritte apposta per il Mac:** i file delle finestre (`.nib`: `nib.rs`, con `NSCoder`), le misure decise dalle regole dell'app (`fit.rs`, Auto Layout), i
  colori e le immagini di `Assets.car` (`assets.rs`; formato da chi l'ha studiato: [Timac](https://blog.timac.org/2018/1018-reverse-engineering-the-car-file-format/) e
  [carfile-go](https://pkg.go.dev/github.com/devcxm/carfile-go), MIT), barra degli strumenti coi **nostri** simboli al posto di quelli di Apple (`band.rs`), campi di testo
  (`write.rs`), tabelle (`table.rs`), schede, barre di scorrimento e bottoni a fette (`pages.rs`), XML e il resto (`tools.rs`), giro delle cartelle (`tree.rs`).
- **App più vecchie:** i `.nib` di prima (`nib.rs`), `NSMatrix`, `NSComboBox`, pannelli d'avviso di una volta (`old.rs`), viste divise, bindings
  e preferenze legate ai controlli (`split.rs`), `NSProgress` (`notes.rs`), le `stat` e `readdir` coi numeri a 32 bit (`file.rs`).
  **Mancano:** `NSStackView`, stampa, scelta di colori e caratteri, Quick Look, registrare il suono, Metal e OpenGL completo.
- **VLC** (3.0, video e musica): suono (`sound.rs`: CoreAudio in uscita, che parla col sistema come le app Linux, via PulseAudio), elenchi ad albero
  (`table/outline.rs`), icone in PDF (`pdf.rs`), schermo intero, aspetto scuro vista per vista (`view::night`: i vetri, e le immagini che sono solo una
  sagoma, che prendono il colore delle scritte). I pacchetti tengono la **data dei file** ([package-format.md](package-format.md)): VLC riconosce i
  suoi 339 pezzi senza ricontrollarli a ogni avvio. A fine film ferma i suoi thread con `pthread_cancel` (`thread::point`: ogni attesa si
  può interrompere, e le pulizie del programma girano).
- **OpenGL solo per copiare immagini** (`gl.rs`): Qt 5, se in una finestra c'è un riquadro 3D anche nascosto, carica la finestra intera come immagine e la copia sullo
  schermo con OpenGL. Quella copia si fa qui, col processore, riconosciuta dai suoi due programmini; lo stesso per VLC (il video coi colori YUV, i sottotitoli). Ogni altro disegno viene rifiutato con la ragione, e chi chiede
  OpenGL 3 o 4 non riceve il contesto. Il 3D vero è del nostro motore grafico (`docs/grafica-3d.md`).
- **Provarlo in un attimo:** `apps/hmac` è un programma Linux normale: `hmac PROGRAMMA ARGOMENTI` su un PC Linux.

### Apple Silicon su un PC Intel

Dal 1/9/2026 le app del Mac App Store che chiedono macOS 13 o dopo possono uscire solo per Apple Silicon ([9to5mac](https://9to5mac.com/2026/09/01/apple-tells-mac-app-store-developers-they-can-now-drop-intel-support/)): per queste il processore lo
traduciamo noi. È la sola eccezione a «niente emulazione della CPU» (Ivan, 22/12/2026). Un'app per tutti e due usa sempre la metà Intel.

- **Il traduttore** è un crate a parte, `apps/a64`, che non sa niente del Mac (lo può usare chiunque: [traduttori.md](traduttori.md)). `step` esegue
  un'istruzione alla volta ed è il riferimento; `jit` traduce a pezzi il codice in istruzioni Intel la prima volta che ci passa, e chiama `step`
  per quelle rare. I registri più usati stanno in quelli veri; `bl` e `ret` sono `call` e `ret` veri, su una pila nostra. I segni passano da
  una funzione all'altra quando il compilatore ne ha bisogno (le «OUTLINED_FUNCTION»).
- **Solo il codice dell'app è tradotto:** le librerie di sistema sono le nostre, già Intel. Il passaggio (`apps/hmac/src/arm.rs`) mette gli argomenti
  al loro posto secondo le regole pubblicate da [Apple](https://developer.apple.com/documentation/xcode/writing-arm64-code-for-apple-platforms) e da Arm; i
  tipi li ricava dalle firme Rust, quindi una funzione nuova vale per i due processori senza scrivere altro.
- **Codice scritto mentre gira** (Node, LuaJIT, Go): si traduce come il resto, e si ritraduce quando il programma dice di averlo cambiato. Le pagine
  dell'app non sono mai eseguibili davvero.
- **Verificato** contro `qemu-aarch64`: 5 milioni di istruzioni a caso per `step`, 7 milioni di sequenze per `jit` contro `step` (`apps/a64/confronto`).
- **Velocità** (banco, un programma intero): da 1,5 a 5 volte più lento della versione Linux fatta per Intel; Node 24 fa la nostra prova in 1,0 s contro 0,36. I video usano
  le istruzioni vettoriali, quasi tutte tradotte: 25 s di film a 1080p60 si decodificano in 6,2 s contro i 3,9 della VLC per Intel.

| Programma solo Apple Silicon, o la sua metà | Banco di prova | Nel kernel (QEMU) |
|---|---|---|
| ripgrep, jq, yq (Go), LuaJIT, aria2, Node 24.24 | funziona, stessi risultati della versione Linux | non provati |
| **VLC 3.0.24** (il suo `.dmg` solo per Apple Silicon): si installa, apre un film con la finestra File, lo mostra coi sottotitoli | funziona | funziona, con quattro core: installato, film visto fino in fondo tre volte. Nei primi secondi l'immagine ha dei blocchi sporchi: VLC salta fotogrammi quando non sta al passo (l'emulatore è lento); con un core solo resta quasi ferma |
| GrandPerspective, XLD, qBittorrent, DB Browser (la metà Apple Silicon) | si aprono | non provati |
| i nostri programmi di prova (C, C++, Objective-C, Foundation, finestre) | funziona, come per Intel | non provati |

Le app dei Mac più vecchi (Intel a 32 bit, PowerPC, Final Cut): solo studiate, in [mac-vecchi.md](mac-vecchi.md).

### Programmi provati per Intel

| Programma vero (conda-forge, per Mac Intel) | Banco di prova | Nel kernel (QEMU) |
|---|---|---|
| ripgrep 16, fd, bat, hexyl (Rust) | funziona | funziona |
| yq 4.55, esbuild 0.28 (Go) | funziona | funziona |
| jq 1.8.2, tree, Lua, SQLite 3.55, xz (C) | funziona | funziona |
| ninja, flatc, astyle, uncrustify (C++) | funziona | funziona (ninja: si apre; compilare vuole una shell, che nella prova non c'è) |
| DuckDB 2 (C++, 71 MB di libreria), doxygen, cppcheck, Cap'n Proto | funziona | non provati |
| riga di comando di AWS 2.44 (dal suo `.pkg`: Python 3.14, 60 librerie, HTTPS) | funziona | non provata |
| aria2 1.19 (dal suo `.dmg`) e 1.37, HTTPS con la libreria di Apple | funziona | funziona |
| Node 24.24 ufficiale (JavaScript compilato al volo, WebAssembly, thread, processi figli, HTTP) | funziona | non provato |
| LuaJIT 2.1 (compila al volo) | funziona | funziona |
| zstd, bzip2, file, less, nano (C) | funziona (nano: si apre e si scrive) | non provati |
| **LibreCAD 2.2.0 (rc4)** (dal suo `.dmg`: finestre, Qt 5): si installa, disegna, salva e riapre un disegno | funziona | funziona (riaprire: solo sul banco) |
| **GrandPerspective 3.4.2** (dal suo `.dmg`: app scritta per il Mac, in italiano): sceglie una cartella e ne disegna le grandezze | funziona; anche Zoom, informazioni e Preferenze | funziona (Preferenze: solo sul banco) |
| **GrandPerspective 3.8.3**, più recente | funziona | funziona |
| **XLD 20261212** (dal suo `.dmg`: app vera degli audiofili): da WAV a FLAC e AIFF (campioni identici), MP3, Ogg Vorbis; AAC e ALAC no (li fa CoreAudio) | funziona | funziona (WAV in FLAC) |
| **DB Browser for SQLite 3.13.1** (dal suo `.dmg`, 45 MB: Qt 5.15), in italiano: apre un database, mostra e cambia le tabelle, salva nel file della persona; il diario di SQLite (`-journal`) resta nella sandbox | funziona | funziona |
| **VLC 3.0.24** (dal suo `.dmg`, 63 MB: app scritta per il Mac), in italiano: suona, mostra i film con titolo e sottotitoli, schermo intero, elenco di riproduzione | funziona | funziona, anche con quattro core: installato dal suo `.dmg`, film visto fino in fondo in finestra e a schermo intero; a volte il suono ha piccoli vuoti (l'emulatore è lento) |
| **qBittorrent 4.6.3** (dal suo `.dmg`, 42 MB: Qt 6.4), in italiano: finestra, menu, Preferenze; scaricare un torrent non provato | funziona | funziona |
| programmi di prova nostri in C, C++, Objective-C, Rust e Go (thread, eccezioni, panic, segnali; rete solo sul banco) | funziona | funziona |

`file` dà le stesse risposte della sua versione Linux su 1200 file. In QEMU serve `CPU=max,avx2=off,vaes=off`: i programmi del Mac danno per scontato SSE4.1,
che ogni Mac Intel e quasi ogni PC dal 2008 hanno; AVX2 si spegne perché QEMU 8.2 senza KVM sbaglia `vpmaskmovd` (legge anche i numeri esclusi dalla
maschera, e Qt si ferma), e con lei VAES, che Qt 6 usa dando AVX2 per scontato: su un processore vero vanno. **Mai provato su un PC vero.**

**Connessioni sicure** (`apps/hmac/src/sec.rs`): Security e SecureTransport di Apple con sotto `rustls`, che nel sistema c'è già. Un certificato si
accetta se arriva a un'autorità di Mozilla (sono dentro) o di `/etc/ssl/cert.pem`; scaduto, di un altro nome o sconosciuto si rifiuta col numero di errore
di Apple; le revoche non si controllano. TLS 1.2 e 1.3. Il portachiavi c'è ed è vuoto; presentarsi con un certificato proprio, fare da server e le chiavi (`SecKey`) non ancora.

**I menu nella barra** passano da un'estensione nostra di Wayland, `haiku_menu_v1` (`Ob::Menus` in `cushion/src/wayland.rs`): il programma manda le voci
(una riga ciascuna, come `Item::all` in `screen.rs`), la scrivania le mostra e dice quale si sceglie. La può usare qualunque programma Wayland.
Su un altro compositore la barra resta in cima alla finestra. Un menu dentro il menu (Tools › Line) si apre di fianco
(`rami` in `desk/src/desk.rs`; sugli schermi stretti le sue voci stanno in fila), anche per i programmi Windows. **Una finestra che chiede più posto di quello che c'è** (`Window.least`) si vede tutta, un po'
più piccola, invece che tagliata (`vuole` in `desk/src/apps/finestre.rs`): vale anche per le app Linux.

**Installa:** un `.dmg`, un `.pkg`, uno `.zip` (da un link) o un programma da solo diventano **un file unico `.hmac`** in Applicazioni (`scarta/src/app.rs`,
`da_mac`), che si apre dal Terminale col suo nome e si toglie portandolo nel Cestino. I file restano ai percorsi del Mac (`/Applications`,
`/usr/local`), dentro la sua sandbox. Lo prepara la scrivania (`desk/src/exe.rs`) o, se la memoria non basta e per i link, l'officina
(`apps/officina/src/windows.rs`). Provato con aria2 vero anche nel kernel in QEMU: dal `.dmg` in Download al comando nel Terminale. Un'app con le finestre si apre dalla sua icona.

**Pacchetti** (`scarta/src/mac/`), letti **senza eseguirli**: gli script di installazione non girano.
- `.dmg` con tutti i modi di comprimere (zlib, bzip2, LZFSE, LZMA, ADC) e dentro HFS+, APFS o ISO 9660; `.pkg` (xar, `pbzx`, cpio); un `.pkg` dentro un `.dmg`.
- `app.rs` ne fa un'app: nome, versione e icona da `Info.plist`, il programma, i comandi. Dei programmi per più processori tiene solo la metà
  Intel, o quella Apple Silicon se il programma principale ha solo quella (mai un misto); firme, manuali e simboli di prova restano fuori. Un'app a 32 bit o PowerPC si riconosce e si dice.
- Provati su undici immagini vere (GrandPerspective, qBittorrent, DB Browser, LibreCAD, Avidemux…), tutte giuste col CRC-32 che portano
  scritto, tre confrontate file per file con 7-Zip, e sul `.pkg` di AWS (7795 file, 189 MB, 2 secondi). ADC, LZVN e i file compressi di APFS
  solo su immagini fatte da noi. Guardarci dentro: `cd scarta && cargo run --release --example dentro FILE [CARTELLA]`.

**Non c'è ancora:** porte in ascolto (come per gli altri layer), il resto delle librerie di
Apple (IOKit, Metal…), Homebrew. L'ora è quella della scrivania: ai programmi Linux e Mac il fuso arriva
in `TZ` con la sua regola (`ambiente` in `desk/src/apps/sh.rs`).
**Codice generato al volo:** come per le app Linux, una pagina o si scrive o si esegue e il cuscinetto la gira da sé (`mem.flip`).
**Non ci sarà:** estensioni del kernel, app protette da DRM o legate all'App
Store. **Non ancora realistiche:** le app in Swift e SwiftUI, che vogliono le librerie di Swift, e quelle che disegnano con Metal.

Niente di Apple nel repo, né codice né header (`apps/mac/mac.h` è nostro): solo formati e funzioni documentati. Darling (GPL) non si copia.
Prove, ognuna per i due processori: `cushion/tests/mac.rs` (`apps/mac/{sistema.c, apple.c, cpp.cpp}`, e `apps/win/{libc.c, cpp.cpp}`, le stesse di Windows), `desk/tests/linux.rs` (`programma_mac`, `pacchetto_del_mac`, `finestra_mac` e `finestra_mac_arm` con `apps/mac/comandi.m`); un comando a
scelta con `PROVA=` come per Linux; nel kernel `CPU=max,avx2=off,vaes=off x86/scripts/test-win.sh CARTELLA`, e con Installa `test-win-app.sh`; pacchetti `scarta/src/mac/prove.rs` (fatti da `scarta/tests/mac.py`).

## 0.5 DOS e i vecchi Windows (28/12/2026)

Un processore a 64 bit non esegue il modo reale del DOS, e su Arm non c'è niente di x86: per i programmi d'epoca il
processore lo facciamo noi (`apps/x86cpu`, Rust `no_std`, 16 e 32 bit, un'istruzione alla volta). Intorno, fuori dal
kernel e in una sandbox: BIOS, DOS, VGA, tastiera, Sound Blaster e AdLib; poi Windows 3.1 (caricatore NE e funzioni
Win16 nostre). Windows 95 e 98 non si emulano: i loro programmi a 32 bit vanno nel layer Windows (§0.1).

- **Fatto:** il PC col DOS (`apps/dos`): `.COM` e `.EXE`, memoria, file, BIOS video e tastiera, mouse, orologio, VGA
  (testo, 13h e «mode X», 16 colori), Sound Blaster col DMA, AdLib e altoparlante. Provato con programmi nostri (`cd apps/dos && cargo test --release`) e con
  giochi liberi di FreeDOS (`examples/gira.rs`): Space Invaders, Vitetris, Sudoku86, Floppy Bird, BlockDrop, Zmiy.
  DOS Defender vuole il joystick; i programmi DJGPP (FancyMines, Bolitaire) vogliono il DPMI.
- **Fatto:** il processore. Le istruzioni su registri sono confrontate a caso col processore vero
  (`cd apps/x86cpu && cargo test --release`); memoria, salti, interruzioni e segmenti con un programma di prova.
- **Fatto:** la memoria estesa (XMS e DPMI 0.9, `dpmi.rs`, 16 MB nella finestra), il coprocessore (64 bit) e il video
  VESA. FancyMines e Bolitaire ora partono ma restano a schermo nero mentre preparano le immagini: l'interprete è lento.
- **In finestra** (`apps/dos-finestra`, app isolata): un `.com` o un `.exe` del DOS si apre con un doppio clic; uno
  `.zip` con «Apri con → DOS». Provato in QEMU con Space Invaders. Quello che il programma scrive resta nella cartella dell'app. Non ancora: Maiusc/Ctrl/Alt
  premuti da soli, mouse del DOS, joystick.
- **Windows 3.1** (`apps/dos/src/win16/`): programmi NE in modo protetto con KERNEL, USER e GDI nostre: memoria globale
  e locale, risorse, finestre con menu, barre di scorrimento, dialoghi e comandi, immagini, disegno, timer e mouse.
  Schermo 640×480 a 256 colori, ogni finestra col suo disegno. Provati tre programmi veri (esempi Win16 di Open Watcom:
  `watzee`, `shootgal`, `life`, fuori dal repo), `watzee` anche in QEMU. Mancano DLL, caratteri veri, suono, stampa, file
  di Windows e molte funzioni: un programma si ferma alla prima che non c'è e la dice.
- **Non ancora:** paginazione, limiti dei segmenti; EMS, EXEC, eccezioni e richiami del DPMI.

## 1. Proposta raccomandata

Compatibilità **a strati, dal più realistico al meno**, sempre come **programmi utente** sopra la sandbox esistente
(ring 3/EL0, ELF64, quote dal monolite: [app-sandbox.md](app-sandbox.md), [monolith-resources.md](monolith-resources.md)).
Nessun isolamento nuovo, nessuna logica Linux/Windows/Mac nel monolite. Niente emulazione della CPU (decisione già presa; sola eccezione, le app Apple Silicon: §0.4).

| # | Strato | Cosa fa | Realismo |
|---|---|---|---|
| 1 | Pacchetti come contenitori | `.deb` (ar+tar) e `.rpm` (header + cpio) letti in sola lettura; i file vanno nella sandbox del pacchetto | Alto. **Fase 1 fatta** (`.deb` non compresso) |
| 2 | Decompressione | gz (deflate), poi xz/zstd: servono a quasi tutti i pacchetti reali | Alto, lavoro puro (`no_std`) |
| 3 | Sorgenti Linux | Ricompilatore C→Rust ([recompiler.md](recompiler.md)): nativo, niente ABI Linux | Medio: la traduzione reale non è mai girata (rete dell'ambiente cloud bloccata per `api.deepseek.com`) |
| 4 | ABI Linux (ELF) | Loader (`elfload`, già ELF64) + traduttore di syscall x86-64 in programma utente; sono `int 0x80`/`syscall` → `Call` della sandbox | **Fatto** su x86-64, statici e dinamici (sotto) |
| 5 | Windows `.exe` (PE) | Loader PE + Win32 scritto da noi | **Fatto** per la riga di comando a 64 bit (§0.1). Finestre, controlli, dialoghi, menu, Apri e Salva fatti (§0.2). DirectX: molto dopo |
| 6 | macOS `.dmg` / Mach-O | Mach-O + librerie di sistema scritte da noi; `.dmg` = disco (HFS+/APFS) compresso | **Fatto** per la riga di comando, Intel e Apple Silicon; le finestre (AppKit) sono cominciate, app per app: girano LibreCAD, GrandPerspective, qBittorrent, XLD, DB Browser for SQLite e VLC (§0.4) |

**Aggiornamento 21/12/2026:** lo strato 4 gira su x86-64 anche coi programmi dinamici (bash, python, gcc, cargo di Ubuntu): cosa c'è e cosa manca in [process-cushion.md](process-cushion.md) §6. Windows avrà un layer **nativo** (decisione di Ivan), non Wine sopra quello Linux.

**Aggiornamento 09/12/2026:** lo strato 4 è la personalità "Linux leggera" del [cuscinetto del processo](process-cushion.md) (fase 1 fatta: `cushion/`). Per la compatibilità completa si aggiunge una VM con un kernel Linux vero dove la CPU ha la virtualizzazione (non è emulazione). Windows: VM con licenza dell'utente; Android: AOSP nella VM; macOS intero in una VM: nessuna strada lecita con HaikuOS come host (i singoli programmi: §0.4).

Il `.dmg` non è un programma: va prima letto come immagine (zlib/lzfse + APFS/HFS+, già nel [piano file system](compatibility.md)).
I framework di Apple (AppKit, Metal) non si possono ridistribuire: le app con le finestre girano solo per quello che ne riscriviamo noi.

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
- Gli script `postinst`/`prerm` **non si eseguono** mai: l'officina ne legge solo le alternative (`update-alternatives`) e fa lei i collegamenti.

## 5. Fasi

1. **Fatta:** `debpkg` (ar + tar/ustar/GNU, nomi lunghi `L`, validazione dei percorsi, 6 test; verificato con un `.deb` vero creato con `dpkg-deb -Znone`).
2. **Fatta:** gz/xz/zstd e `control.tar` nell'officina, dipendenze da Ubuntu (§0).
3. `.rpm` (header + cpio), sempre sola lettura.
4. **Fatta:** layer Linux ([process-cushion.md](process-cushion.md) §6).
5. Esecuzione di una sorgente reale col ricompilatore, quando la rete di `api.deepseek.com` è raggiungibile.
6. **Fatta:** Windows da riga di comando (§0.1). `.hwin` ed eccezioni fatte. Finestre, controlli, dialoghi, menu, Apri e Salva fatti (§0.2), poi registro e `comctl32`.

## 6. Da verificare

- Quanti pacchetti reali da terminale partono: provati a mano una decina, serve un giro automatico.
- Dimensione reale dello slot di un'app Linux sulla sandbox.
