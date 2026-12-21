# Protocolli atomici

> Stato: crate `usb/` e `serial/` con test sull'host. Nel kernel x86-64: scoperta, piano, tastiera e mouse boot, disco USB e porte COM provati **solo in QEMU** (§9). Tutto ciò che è segnato **da verificare** non è stato misurato.
> Legato a [hardware-vocabulary.md](hardware-vocabulary.md) (§2, §5), [machine-profile.md](machine-profile.md) e [resource-microkernels.md](resource-microkernels.md).

## 1. Idea

Un dispositivo non ha un driver monolitico. Ha un **piano**: una catena di componenti piccoli, gli **atomi di protocollo**.

Il sistema sceglie gli atomi in base a ciò che il dispositivo dichiara di sé. È lo stesso schema del profilo macchina, che sceglie le varianti in base alla CPU.

Tre passi:

1. **Scoperta**, in sola lettura: si legge cosa il dispositivo dice di essere (§5).
2. **Composizione**: si scelgono gli atomi e si verifica che il piano sia completo.
3. **Attivazione**: si eseguono solo i piani completi. Gli altri restano spenti, con il motivo (fail closed).

Tutta la logica è nei crate puri. Il kernel fa solo I/O: registri, DMA, anelli xHCI.

## 2. Atomi

Ogni atomo fa una cosa sola. Dichiara cosa **richiede** e cosa **fornisce** (`usb/src/atom.rs`).

| Livello | Atomo | Richiede | Fornisce |
|---|---|---|---|
| trasporto | controllo | — | tubo di controllo |
| trasporto | bulk-in, bulk-out | controllo | bulk IN / OUT |
| trasporto | interrupt-in, interrupt-out | controllo | interrupt IN / OUT |
| trasporto | isocrono-in, isocrono-out | controllo | isocrono IN / OUT |
| descrittore | descrittore-hid | — | descrittore HID |
| descrittore | sottoclasse-boot | — | protocollo boot |
| descrittore | unione-cdc | — | unione CDC |
| classe | hid-tastiera-boot | controllo, interrupt IN, protocollo boot | tasti |
| classe | hid-mouse-boot | controllo, interrupt IN, protocollo boot | puntatore |
| classe | hid-report | controllo, interrupt IN, descrittore HID | report HID |
| classe | msc-bulk-only | controllo, bulk IN, bulk OUT | trasporto Bulk-Only |
| protocollo | scsi | trasporto Bulk-Only | blocchi |
| classe | cdc-acm | controllo, unione CDC, bulk IN, bulk OUT | seriale |
| classe | hub | controllo, interrupt IN | porte di hub |
| classe | audio (solo riconosciuto) | controllo | flusso audio |
| classe | video-uvc | controllo, isocrono IN | flusso video |
| classe | stampante | controllo, bulk OUT | stampa |
| classe | ipp-usb | controllo, bulk IN, bulk OUT | IPP su HTTP |
| classe | ptp | controllo, bulk IN, bulk OUT | immagini e oggetti |
| classe | adb | controllo, bulk IN, bulk OUT | collegamento ADB |
| grezzo | grezzo | controllo | tubi grezzi |

Gli atomi stampante, ipp-usb, ptp e adb sono riconosciuti qui; i formati stanno nei crate `print`, `ptp` e `adb` ([peripheral-classes.md](peripheral-classes.md), §6).

I "descrittori" sono atomi senza codice attivo: portano nel piano un fatto letto nei descrittori. Per esempio, senza il descrittore union un CDC-ACM non si attiva.

Gli atomi di classe parlano solo con il trait `Pipes` (`usb/src/pipe.rs`): controllo, bulk in, bulk out, ripresa dell'endpoint. Niente registri.

## 3. Il compositore

`compose(dispositivo, configurazione, disponibili)` restituisce un piano per funzione (`usb/src/compose.rs`).

- **Disponibili** è l'elenco degli atomi che la piattaforma sa eseguire. Il kernel x86 lo dichiara in `x86/kernel/src/usbatom.rs`.
- Per ogni funzione il compositore prova le combinazioni **in ordine di preferenza**. Una tastiera boot prova prima `hid-tastiera-boot`, poi `hid-report`.
- Tiene la prima combinazione che usa solo atomi disponibili **e** che è completa: ogni richiesta è fornita da un atomo precedente (`verify`).
- Se nessuna va bene, la funzione resta spenta con il motivo della preferita: `manca <capacità>`, `atomo <nome> non disponibile` oppure una variante senza atomo (es. mass storage UAS).
- Una funzione con più interfacce è una sola unità: CDC (controllo + dati, con il descrittore union), audio e video (IAD, o interfacce contigue della stessa classe).

## 4. Cosa si riconosce da solo e cosa no

**Si riconosce da solo** (classi standard, codice uguale per migliaia di modelli):

- HID: tastiere e mouse (boot, e report con il report descriptor, crate `hid`).
- Mass storage: SCSI su Bulk-Only.
- CDC-ACM: adattatori seriali "standard", molte schede di sviluppo.
- Hub USB 2 (descrittore, stato delle porte).
- Audio e video: si riconoscono e si descrivono. Il video lo attiva `uvc.rs`; l'audio non si attiva.

**Non si riconosce da solo:**

- **Dispositivi vendor (classe 0xFF)** senza documentazione. Esempio misurato: l'adattatore FTDI di QEMU. I descrittori dicono "due endpoint bulk" e nient'altro. Nessun registro dice "questo è il baud rate". L'atomo grezzo espone endpoint e descrittori **senza inventare significati**.
- Varianti di classe senza atomo: mass storage UAS e CBI, CDC rete (ECM, NCM), RNDIS. Si dichiarano e restano spente.
- Per usare un dispositivo vendor serve la sua documentazione, o un atomo scritto apposta come tabella di dati (vocabolario hardware, §5).

## 5. Regola della scoperta: sola lettura

Durante la scoperta passano **solo richieste standard e di sola lettura**, o letture di classe che la specifica della classe prevede:

- standard: `GET_DESCRIPTOR` (device, tutte le configurazioni con le impostazioni alternative, stringhe, BOS), `GET_STATUS`, `GET_CONFIGURATION`, `GET_INTERFACE`;
- HID: `GET_REPORT` (anche di feature), `GET_IDLE`, `GET_PROTOCOL`;
- mass storage: `GET_MAX_LUN`; SCSI `INQUIRY` (anche pagine VPD), `TEST UNIT READY`, `REQUEST SENSE`, `READ CAPACITY`, `MODE SENSE`, `READ`;
- CDC: `GET_LINE_CODING`; hub: `GET_STATUS`, `GET_DESCRIPTOR` di classe;
- stampanti: `GET_DEVICE_ID`, `GET_PORT_STATUS`; audio: `CUR` e `RANGE` in lettura (UAC2), `GET_*` (UAC1); video: `GET_*`; immagini: `GET_DEVICE_STATUS`.

**Mai** richieste vendor sconosciute. **Mai** `SET_*` non standard. Un comando vendor o di scrittura può avviare l'aggiornamento del firmware o muovere parti meccaniche (motori, testine, carrelli).

Come è fatta rispettare:

- `Setup::discovery_safe(classe)` decide richiesta per richiesta (`usb/src/setup.rs`, con test).
- `discover()` passa per `ReadOnly`: una richiesta fuori regola non parte e si conta in `refused`. Il kernel stampa il conteggio. In QEMU vale 0 per tutti e sei i dispositivi.
- L'atomo Bulk-Only parte in sola lettura: un comando SCSI di scrittura è rifiutato (`Error::Refused`, con test).
- I `SET_*` standard (`SET_CONFIGURATION`, `SET_PROTOCOL`, `SET_LINE_CODING`) arrivano solo all'**attivazione** di un piano completo.

## 6. Seriale: un'interfaccia, due atomi

Il trait `Serial` (`serial/src/lib.rs`) ha nome, impostazione della linea, lettura e scrittura non bloccanti.

- **UART 16550** (`serial/src/uart.rs`), con l'I/O dietro `PortIo`:
  - presenza: registro scratch (una porta assente legge 0xFF);
  - **loopback**: il byte torna dentro il chip, non esce sul cavo; si controllano anche le linee di modem;
  - **FIFO**: si accende e si legge IIR, così si distinguono 16450, 16550 guasto, 16550A (16 byte) e 16750 (64 byte);
  - MCR e LCR tornano com'erano. Senza loopback la porta non si apre (fail closed).
- **CDC-ACM** (`usb/src/cdc.rs`): `SET_LINE_CODING`, DTR/RTS, bulk. Stessa `Line`, codificata in formato CDC.

Un test sull'host scrive sulla porta CDC attraverso `&mut dyn Serial`, come per la UART.

## 7. Registro

Il risultato della scoperta si scrive in testo leggibile, come il profilo macchina (`usb/src/registry.rs`). Un blocco per dispositivo, legato all'identità VID, PID e numero di serie:

```text
haiku-usb-registro 1
usb 46f4:0001 serie=1-0000:00:04.0-3
nome "QEMU" "QEMU USB HARDDRIVE"
usb 3.00 classe 00/00/00 ep0 9 configurazioni 1 stato 0001
bos lpm=1 superspeed=1 ssp=0 capacita 02 03
if 0 08/06/50 mass storage pronto: controllo bulk-in@81 bulk-out@02 msc-bulk-only scsi
cap blocchi 2048x512 vpd 5
fine
```

`registry::find` ritrova il blocco di un dispositivo per identità. Righe sconosciute si ignorano.

Nel kernel il registro va **solo sulla seriale** (righe `[usb-reg]`). La scrittura su disco non c'è ancora.

## 8. Kernel x86-64

- `xhci.rs` e `usbhid.rs` esistevano già (controller, indirizzo, tastiera e mouse boot, webcam). Non sono stati riscritti.
- `usbatom.rs` (nuovo): i tubi xHCI di un dispositivo (`Port`, implementa `Pipes`), scoperta e piano per ogni dispositivo, attivazione di mass storage e grezzo, registro.
- Il disco USB resta acceso ed entra nel registro dei dischi come `usb0` (`UsbBlock`, interfaccia `haiku_blk::Block`), con letture da 64 KB per comando. La scrittura torna `Error::ReadOnly`. Non va mai a Kintsugi, che formatta i dischi vuoti, e non entra nell'impronta del profilo macchina.
- `usbhid::attach` chiama il piano. Tastiera e mouse boot partono **solo** se il piano li dà completi. Mass storage e grezzo li attiva `usbatom`. Video resta a `uvc.rs`.
- `xhci.rs`: aggiunti solo `Ring::enqueue` e `Hc::reset_endpoint` (ripresa dopo uno stallo bulk).
- `uart.rs` (nuovo): scoperta di COM1-4. COM1 è la console: la prova avviene con il lucchetto della console. Con la feature `usb-test` scrive una riga di prova su COM2-4. Senza la feature non scrive mai su porte sconosciute.
- `main.rs`: due righe `mod`. `drivers.rs`: una riga (`uart::boot()`). `console.rs`: `exclusive`.

Atomi disponibili nel kernel: controllo, bulk-in, bulk-out, interrupt-in, isocrono-in, descrittori HID e boot, tastiera e mouse boot, msc-bulk-only, scsi, video, grezzo.

Non disponibili, quindi spenti anche se il piano li chiede: hid-report, cdc-acm, hub, audio, interrupt-out, isocrono-out. Anche stampante, ipp-usb e adb non sono disponibili, ma hanno il ripiego grezzo. `ptp` è disponibile (`usbptp.rs`, [peripheral-classes.md](peripheral-classes.md) §8). Il codice di hid-report, cdc-acm e hub è nel crate, provato solo sull'host.

## 9. Prova

- Crate: `cargo test` in `usb/` (19 test, con un dispositivo finto: descrittori, disco Bulk-Only con "unit attention" e stallo, CDC-ACM), `serial/` (7 test, UART simulata dei quattro tipi), `hid/` (4 test).
- Architetture: `tools/check-archs.sh usb serial hid xhci` compila per x86-64, i686, aarch64 e thumbv7em. Tutti OK.
- QEMU: `x86/scripts/test-usb.sh`. Dispositivi: qemu-xhci, usb-kbd, usb-mouse, usb-storage (immagine da 1 MB), usb-serial (FTDI), usb-audio; seriali: COM1-3 collegate, COM4 no.

Righe attese, tutte viste in QEMU 8.2.2:

```text
[seriale] COM1 (0x3f8): 16550A (FIFO 16 byte), loopback ok, linee modem ok
[seriale] COM4 (0x2e8): assente
[seriale] COM2: riga di prova scritta          (e la riga arriva nel file di COM2)
[usb] piano if 0 tastiera: pronto - controllo interrupt-in descrittore-hid sottoclasse-boot hid-tastiera-boot
[usb] piano if 0 mouse: pronto - controllo interrupt-in descrittore-hid sottoclasse-boot hid-mouse-boot
[usb] piano if 0 mass storage: pronto - controllo bulk-in bulk-out msc-bulk-only scsi
[usb] disco USB: settore 0 letto, firma 0x55AA presente, etichetta HAIKUUSB
[blk] usb0: QEMU     QEMU HARDDISK ...
[usb] prova: 256 settori letti in 2 comandi, contenuto ok
[errore] usb0: prova nell'area: ReadOnly          (voluto: il disco ha un'area di prova marcata, la scrittura è rifiutata)
[usb] piano if 0 vendor: pronto - controllo bulk-in bulk-out grezzo
[usb] piano if 0 audio: riconosciuto, non attivo - controllo isocrono-out audio
[usb-hid] tastiera: rapporto 00 00 04 00 00 00 00 00   (tasto «a» da QMP)
[usb-hid] mouse: rapporto 00 0a fb 00                  (x +10, y -5 da QMP)
```

Il disco USB di QEMU si presenta SuperSpeed (USB 3.00, BOS con LPM e SuperSpeed): anche il percorso BOS è stato eseguito.

Lo stesso script avvia una seconda volta con disco e rete USB sullo stesso controller: il disco si spegne e la rete ottiene l'indirizzo DHCP.

`test-virtio-net.sh` resta verde: la rete USB (RNDIS) risulta "CDC senza atomo", si spegne e il controller resta a `usbnet`.

## 10. Limiti e da verificare

- **Hardware reale: niente è provato.** Né xHCI vero, né chiavette, né UART su scheda madre. **Da verificare.**
- Il disco USB (`usb0`) è **in sola lettura**. Nessun programma lo usa ancora: oggi lo legge solo la prova d'avvio. Serve un file system leggibile sopra, e un'attivazione esplicita per scrivere.
- Le letture del disco partono solo dal core 0, come l'ingresso: non c'è un lucchetto sul controller.
- Disco USB e rete (o altro dispositivo non preso da `usbhid`) sullo stesso controller, senza tastiera né webcam: il disco si spegne e il controller va all'altro. Con tastiera USB, invece, la rete su quel controller resta esclusa: limite che c'era già.
- `Hc::control` non distingue stallo da silenzio: per gli atomi entrambi sono "stallo".
- `Hc::wait` ora mette da parte i trasferimenti degli altri dispositivi (al massimo 256) e `event` li consegna dopo. Prima li scartava, e un tasto premuto in quel momento poteva fermare la tastiera. Il caso (tasto premuto durante una lettura) non è stato provato: **da verificare**.
- Niente hub: solo dispositivi sulle porte del controller.
- CDC-ACM e hub: piano e codice nel crate, mai eseguiti su un dispositivo (QEMU non ha un CDC-ACM).
- Registro: solo sulla seriale; su disco non ancora.
- FIFO del 16750: riconosciuta solo nel simulatore (QEMU emula un 16550A).

## 11. Prossimi passi

1. Un uso vero di `usb0`: lettura dei file (FAT32, exFAT), poi scrittura dietro un'attivazione esplicita.
2. Atomo hub nel kernel (route string, reset di porta a valle).
3. `hid-report` nel kernel: tastiere e mouse senza protocollo boot.
4. Registro su disco, accanto al profilo macchina.
5. Prove su un PC vero (xHCI Intel o AMD), con chiavetta, tastiera e una UART su scheda madre.
