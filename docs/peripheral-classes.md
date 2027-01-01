# Classi di periferiche

> Stato: crate puri scritti e provati sull'host con dati costruiti a mano. **Nessuna periferica vera è stata provata.** Tutto ciò che è segnato **da verificare** è un'ipotesi non misurata.
> Legato a [hardware-vocabulary.md](hardware-vocabulary.md) (§2.2: standard di classe) e [machine-profile.md](machine-profile.md).

## 1. Idea

Una periferica funziona senza driver proprietario se parla uno standard pubblico. Il sistema conosce lo standard e compone i pezzi. Ogni famiglia ha un crate `no_std` che fa due cose sole:

1. **decodifica** ciò che il dispositivo dichiara (descrittori, capacità, risposte);
2. **genera** ciò che gli si manda (richieste, messaggi, flussi).

I crate non fanno I/O e non allocano. Il trasporto (xHCI, rete, seriale) lo fa il chiamante. Così lo stesso codice gira su x86 a 32 e 64 bit e su ARM a 32 e 64 bit.

## 2. Regola di scoperta

**La scoperta delle capacità usa solo richieste standard e di sola lettura.** Mai comandi vendor sconosciuti, mai scritture per "vedere cosa succede".

- Consentito: GET_DESCRIPTOR, GET_DEVICE_ID (stampanti), GET_CUR/GET_MIN/GET_MAX/GET_DEF (UVC), RANGE (UAC2), GetDeviceInfo e GetStorageIDs (PTP), Get-Printer-Attributes (IPP), `~HS` e `~HI` (ZPL).
- Non è scoperta, ed è fatto solo su richiesta esplicita: Print-Job, SET_CUR di Probe/Commit, imposta frequenza, OpenSession, SET_REPORT del modo di uno schermo a tocco (all'accensione, §10), AUTH di ADB.
- Un dispositivo che non risponde a una richiesta standard viene lasciato com'è.

## 3. Tabella

| Famiglia | Standard | Cosa funziona senza driver | Cosa richiede documentazione del produttore |
|---|---|---|---|
| Stampa | IPP Everywhere (PWG 5100.14), PWG Raster (PWG 5102.4), URF, IPP-over-USB (classe 7, protocollo 4) | Stampanti moderne con IPP Everywhere o AirPrint: capacità, scelta di risoluzione e colore, raster compresso | Stampanti "host-based" (GDI, raster proprietario); PCL e PostScript oltre al riconoscimento; livelli di inchiostro e manutenzione |
| Etichette | ZPL II, EPL | Riconoscimento dal Device ID; stato `~HS`, identificazione `~HI`, etichetta di solo testo | Font, grafica, codici a barre, calibrazione: manuale di programmazione del produttore. **Da verificare** con stampanti vere |
| Webcam | UVC 1.1 e 1.5 | YUY2 e MJPEG, scelta di formato e frame, Probe/Commit, controlli standard | Unità di estensione (XU) vendor, flussi H.264, camere a infrarossi |
| Fotocamere e telefoni | PTP (ISO 15740), MTP | DeviceInfo, elenco memorie e oggetti, info oggetto | Scatto remoto e live view (quasi tutti vendor), estensioni MTP; limiti dei telefoni **da verificare** |
| Audio USB | UAC 1.0 e 2.0 | Suonare e registrare ([audio.md](audio.md)): terminali, unità, clock, flussi PCM, frequenze, ritorno degli endpoint asincroni, muto e volume | UAC3, DSD, mixer interni |
| Touch | HID pagina 0x0D | Touchscreen e touchpad HID: dita, id, X, Y, palmo, modo ibrido; gesti del touchpad (`pad.rs`) e trasporto I2C (`i2chid/`) | Penne Wacom e simili con report vendor |
| Android | ADB (classe 0xFF, sottoclasse 0x42, protocollo 1) | Comandi, file presi e mandati, installazione di app (§11) | Consenso della persona sul telefono; inoltro delle porte, schermo e log continuo non fatti |
| Link cable Game Boy | Nessuno: seriale sincrona a 8 bit | Scambio di byte con un adattatore che parla HLINK | Un adattatore con firmware dedicato: non esiste uno standard **da verificare** |

## 4. Crate

| Crate | Cosa c'è | Prove |
|---|---|---|
| `print/` | `ipp` (richieste, risposte, `Caps`, `plan`), `raster` (PWG, URF, PackBits), `usb` (interfacce, Device ID), `http` (POST e risposta a pezzi), `lang` (riconoscimento, ZPL) | 25 |
| `ptp/` | container, `Session`, `DeviceInfo`, `ObjectInfo`, elenco oggetti, interfaccia USB, `client` completo in sola lettura | 9 |
| `uac/` | `Device::parse` (UAC1 e 2), terminali, unità, clock, flussi, MIDI, richieste di frequenza, volume e muto | 5 |
| `touch/` | `Layout` dai campi di `haiku-hid`, `Assembler` (modo ibrido), `Tracker` giù/muovi/su, `Pointer` assoluto, modo del dispositivo | 11 |
| `adb/` | messaggi, `Host` (CNXN, AUTH, flussi), `client` (comandi e file), `rsakey` (chiave del computer, col crate `rsa`), interfaccia USB | 18 |
| `gblink/` | modello SB/SC e tempi, protocollo HLINK, gioco "scambio di byte" | 9 |
| `uvc/` | **già su main** (PR #795, usato dall'app fotocamera). Non toccato qui | — |

Le prove usano descrittori e messaggi costruiti a mano seguendo le specifiche. Dicono che il codice fa ciò che intendevamo. Non dicono che le periferiche vere si comportino così.

## 5. Limiti e punti da verificare

- **Stampa.** Le posizioni dei campi dell'intestazione PWG (1796 byte) vengono dalla struttura `cups_page_header2_t` e dalla PWG 5102.4: non provate su una stampante. URF non ha una specifica pubblica ufficiale: l'intestazione di 32 byte e le parole chiave (`W8`, `SRGB24`, `RS300-600`) sono da codice noto. Il PackBits è provato solo contro il nostro decodificatore. IPP-over-USB: due interfacce (richieste e stati) e l'URI `ipp://localhost/ipp/print` sono convenzioni, da verificare.
- **PTP.** Il terzo parametro di GetObjectHandles ("radice") vale 0xFFFFFFFF per lo standard, ma alcuni telefoni MTP vogliono 0. Non letti: proprietà MTP, eventi, miniature. Oggetti oltre 4 GB rifiutati.
- **UAC.** Il driver è `haudio/src/usb.rs`; provato con schede finte e in QEMU, mai con una vera.
- **Touch.** `haiku-hid` dà un campo per usage, l'applicazione che lo contiene e la misura fisica in micrometri (solo centimetri e pollici). Un solo report di tocco per dispositivo.
- **ADB.** La chiave pubblica è confrontata con quella che calcola il vero `adb` (`adb pubkey`). La firma e il protocollo sono provati con un telefono finto che va bene anche al vero `adb`, mai con un telefono vero.
- **Game Boy.** Il cavo ha un clock di 8192 Hz (un byte ogni 976 µs): un PC su USB non può rispondere in tempo. La parte in tempo reale deve stare nel firmware dell'adattatore. HLINK è una nostra proposta: non abbiamo verificato un protocollo comune tra gli adattatori aperti esistenti. Il comportamento a vuoto (il master legge 0xFF) è da Pan Docs, non misurato.
- **Compilazione ARM a 32 bit.** `tools/check-archs.sh` usa `thumbv7em-none-eabi` (Cortex-M). Non copre ARMv7-A con istruzioni a 32 bit: **da verificare** se serve un quinto bersaglio.

## 6. Aggancio al crate `usb/`

I crate `print`, `uac`, `ptp` e `adb` usano `haiku-usb` ([atomic-protocols.md](atomic-protocols.md)):

- i descrittori si scorrono con `desc::iter`. Un descrittore rotto o troncato fa rifiutare tutto: niente liste a metà;
- le richieste di controllo sono `setup::Setup`, non più byte sciolti;
- la regola del §2 è codice: `Setup::discovery_safe` ammette anche le letture di stampanti (GET_DEVICE_ID, GET_PORT_STATUS), audio (CUR e RANGE in lettura, GET_* di UAC1), video (GET_*) e immagini (stato del dispositivo). Le stesse richieste in scrittura sono rifiutate, con test.

Il catalogo ha quattro atomi nuovi:

| Atomo | Terna classe/sottoclasse/protocollo | Richiede |
|---|---|---|
| `stampante` | 07/01/01, 07/01/02 | controllo, bulk OUT |
| `ipp-usb` | 07/01/04 | controllo, bulk IN, bulk OUT |
| `ptp` | 06/01/01 | controllo, bulk IN, bulk OUT |
| `adb` | FF/42/01 | controllo, bulk IN, bulk OUT |

Se la piattaforma non sa eseguire l'atomo, o manca un endpoint, resta il ripiego `grezzo`. **Il kernel oggi esegue `ptp`** (§8) **e `ipp-usb`** (§9). ADB sta al §11; una stampante senza IPP viene solo nominata.

Limiti:

- Il compositore guarda solo l'impostazione alternativa 0. IPP-over-USB sta spesso in un'altra: `print::usb::printer_ifaces` le legge tutte, il piano no.
- `touch/` e `gblink/` non hanno descrittori USB da leggere e non dipendono da `haiku-usb`.
- `uvc/` ha un suo parser e non è stato toccato.

## 7. Come provare

```
for c in usb hid print ptp uac touch adb gblink; do (cd $c && cargo test); done
tools/check-archs.sh usb hid print ptp uac touch adb gblink
```

## 8. Fotocamere e telefoni nel kernel x86-64

`x86/kernel/src/usbptp.rs`, sopra `haiku_ptp::client`. Le foto più recenti del dispositivo compaiono in Immagini, in una cartella col nome del modello. Va bene collegato prima dell'avvio o a macchina accesa, anche dietro un hub.

- **Sola lettura.** Il client non ha operazioni che creano, cancellano o modificano.
- **Si guarda solo `DCIM` e `Pictures`**, fino a tre livelli. Il resto del telefono non si legge.
- **Una foto per giro**, a scrivania sbloccata e senza input da un secondo. Al massimo 12 foto, 24 MB per file, 400 oggetti esaminati. Prima di ogni foto si controlla la memoria libera.
- **Le foto valgono per la sessione**: non si salvano nella casa dell'utente. Al cambio di persona spariscono. Se il dispositivo si ricollega, quelle già arrivate non si rileggono.
- **Telefono bloccato:** se non mostra memorie si riprova ogni 5 secondi.
- **Dopo un errore di trasporto** il client si ferma fino al prossimo collegamento. Un rifiuto su un file non blocca gli altri.
- **Rete prima:** un telefono che fa da modem USB resta alla rete.

Prova: `x86/scripts/test-ptp.sh` in QEMU con `usb-mtp`, collegato dopo l'accesso dietro un hub, staccato e ricollegato. Controlla tre foto (una da 12 Mpixel, una che chiude con un pacchetto vuoto), un file rotto, una foto fuori da `DCIM` che non deve comparire, che nessuna foto si legga due volte, e che i file sul dispositivo restino identici.

Limiti, tutti **da verificare** su dispositivi veri:

- Android va sbloccato e messo in "trasferimento file". Il nuovo tentativo a telefono bloccato non è provato: QEMU mostra sempre la memoria.
- iPhone: chiede di autorizzare il computer. Mai provato.
- Foto HEIC e oltre 16 Mpixel non si aprono.
- La lettura di una foto ferma la scrivania per la durata del trasferimento, fino a 8 secondi se il dispositivo non risponde.
- Una fotocamera che si presenta anche come webcam resta alla webcam.

## 9. Stampa nel kernel x86-64

Ctrl+P, o «Stampa…» nel ☰, stampa il documento o la foto del foglio davanti. È un comando del sistema, non delle app. Sotto il titolo compare una fascia con la stampante, le pagine e il colore: Invio stampa, Esc lascia perdere. L'avanzamento sta nell'isola delle attività; la × ferma. Il lavoro va avanti anche a foglio chiuso.

Tre pezzi:

- `desk/src/stampa.rs` disegna le pagine a fasce di 64 righe, le comprime e le consegna. Una pagina intera non sta mai in memoria.
- `desk/src/desk/stampa.rs` è ciò che si vede.
- `x86/kernel/src/usbprint.rs` parla con la stampante: IPP-over-USB, cercato in **tutte** le impostazioni alternative. Non aspetta mai: se la stampante smette di prendere dati, la scrivania va avanti.

Regole:

- **Scoperta in sola lettura.** All'arrivo si chiede solo Get-Printer-Attributes (o GET_DEVICE_ID, se manca IPP). Nessun comando vendor.
- **Formato scelto da ciò che la stampante dichiara**: PWG Raster, se no URF. Fino a 300 dpi; colore, se no grigio, se no bianco e nero a trama.
- **Si stampa** testo, codice, Markdown, Carta, Word, ODT, PDF e immagini. Le foto larghe si girano.
- **Il nome della persona non si manda**: chi stampa è sempre `haikuos`. Il nome del file sì, come nome del lavoro.
- **La × chiude il lavoro in ordine**: il resto della pagina esce bianco e le altre non partono. Se la stampante è ferma da 5 secondi, il lavoro si lascia a metà.

Limiti:

- Solo A4, una copia, una facciata, la prima stampante utilizzabile. Niente scelta di pagine.
- Di un PDF si stampa il **testo reimpaginato**, come lo mostra Anteprima: non le figure né l'impaginazione originale.
- Una stampante senza IPP-over-USB (solo PCL, PostScript o linguaggi del produttore) si nomina e basta.
- Niente stampanti di rete. Niente stato della carta o dell'inchiostro: se manca la carta si legge «aspetta la stampante».
- «Mandato alla stampante» vuol dire che ha accettato il lavoro, non che il foglio è uscito.

Prova: `x86/scripts/test-stampa.sh` in QEMU, con le stampanti finte di `usb-stampante-finta.py`. I lavori si rileggono con `leggi-raster.py`, scritto senza usare il codice del sistema. Le prove della scrivania sono in `desk/tests/stampa.rs`.

**Da verificare**: mai provata una stampante vera. In particolare i tempi di risposta, le stampanti che vogliono un URI diverso, i margini, e se tutte accettano l'A4 quando nel cassetto c'è altro.

## 10. Schermi a tocco nel kernel x86-64

Questa parte è per gli schermi USB. Quelli su I2C dei portatili (`x86/kernel/src/i2chid.rs`, `i2chid/`) mandano le stesse dita alla scrivania.

`x86/kernel/src/usbtouch.rs` trova gli schermi a tocco HID e i puntatori assoluti (le tavolette delle macchine virtuali). `desk/src/desk/dita.rs` traduce le dita in ciò che fa già il mouse:

| Gesto | Effetto |
|---|---|
| Un colpetto | Clic |
| Due colpetti, anche un po' storti | Doppio clic |
| Un dito che scorre | Trascina, da dove è sceso |
| Un dito fermo mezzo secondo | Tasto destro |
| Due o più dita | Scorrono, senza premere |

- Il clic arriva quando il dito si alza, non quando scende: prima non si sa se sarà un trascinamento.
- Uno schermo può dichiarare accanto un mouse o una penna: contano solo i report della raccolta "Touch Screen".
- Se il descrittore ha il campo "modo del dispositivo", all'accensione si imposta quello a più dita. Prima si legge il report, così gli altri campi restano com'erano.
- Se lo schermo si stacca con un dito giù, il trascinamento finisce lì.

**Tastiera sullo schermo** (`desk/src/desk/tasti.rs`, tasti di `desk/src/keyboard.rs`): compare quando un dito tocca un posto in cui si scrive, compresa la password per entrare e quella di un amministratore. Il foglio davanti sale sopra i tasti e poi torna com'era. Si chiude col suo tasto, quando non si scrive più, o appena arriva un tasto vero. Il mouse non la apre. Tutti i caratteri ASCII hanno un tasto.

Limiti:

- Le dita valgono solo nella scrivania: non nei giochi a tutto schermo né nell'installazione.
- Un solo schermo a tocco alla volta fa gesti sensati; vale per tutto lo schermo principale, senza scelta del monitor.
- Niente rotazione né penna.
- La tastiera sullo schermo non ha Ctrl, Alt, Tab, Esc né frecce. Un foglio a schermo intero non si sposta: i tasti ne coprono la parte bassa.
- L'interfaccia non si ingrandisce da sé per le dita.

Prove: `desk/tests/dita.rs` per i gesti, `desk/tests/tasti.rs` per la tastiera; `x86/scripts/test-tocco.sh` in QEMU con lo schermo finto `usb-tocco-finto.py` e con `usb-tablet`, che è di QEMU.

**Da verificare**: mai provato uno schermo vero.

## 11. Telefoni Android (ADB) nel kernel x86-64

Il comando `adb` del Terminale parla con un telefono che ha il «Debug USB» acceso:

| Comando | Effetto |
|---|---|
| `adb devices` | I telefoni attaccati |
| `adb shell comando` | Esegue sul telefono; errori e codice d'uscita compresi |
| `adb pull file [qui]` | Prende un file |
| `adb push file percorso` | Manda un file |
| `adb install app.apk` | Manda e installa un'app |

- **Collegare il cavo non dice niente al telefono.** Il sistema ci si presenta solo quando si scrive un comando che lo usa.
- **Il telefono chiede il permesso** la prima volta: bisogna toccare «Consenti». Il computer si presenta come `haikuos`, mai col nome della persona.
- **La chiave è della persona**, RSA a 2048 bit, in `~/Library/Adb` nella sua casa cifrata. Chi entra dopo non usa i telefoni autorizzati da un altro. Senza disco vale per la sessione.
- Foto (§8) e comandi stanno sullo stesso cavo.
- La riga aspetta il telefono e la scrivania va avanti. Ctrl+C lascia il comando.

Pezzi: `adb/` (protocollo), `x86/kernel/src/usbadb.rs` (cavo e chiave), `x86/kernel/src/usbflow.rs` (invii e letture senza attese, usato anche dalle stampanti), `desk/src/adb.rs` e `desk/src/apps/sh.rs` (il comando).

Limiti:

- Un telefono alla volta. Solo USB, niente rete.
- Niente shell interattiva: ogni comando per conto suo. Un comando che non finisce mostra il testo solo alla fine.
- Un file sta tutto in memoria. Niente cartelle intere.
- La chiave nasce una volta sola, su un altro core, da un seme della casualità del kernel: qualche secondo in QEMU senza accelerazione, **da misurare** su un computer vero. Con un core solo la scrivania aspetta. Su un processore senza RDRAND la qualità del seme è **da verificare** (`rng.rs`).
- Un telefono che fa da modem USB resta alla rete: lì `adb` non c'è.

Prove: `desk/tests/shell.rs` (`comando_adb`); `x86/scripts/test-adb.sh` in QEMU con `usb-telefono-finto.py`.

**Da verificare**: mai provato un telefono vero.

## 12. Controller di gioco nel kernel x86-64

`x86/kernel/src/usbpad.rs` li accende e li segue; i protocolli sono nel crate `gamepad/` ([driver-sources.md](driver-sources.md)). Molti non seguono la classe HID: si riconoscono da vendor e prodotto, o dalla classe dell'interfaccia per quelli Xbox. Solo a loro si mandano i comandi del loro protocollo. Uno sconosciuto conta solo se si descrive da sé, e non se è anche una tastiera o un mouse.

- Le uscite partono una per volta, dopo la risposta di quella prima; le vibrazioni non più di una ogni 50 ms.
- Un errore si riprova dieci volte, a un decimo di secondo l'una dall'altra.
- Un controller staccato con un tasto giù lo lascia.

Quelli Bluetooth li accende e li numera `btusb.rs`, e stanno nello stesso elenco (`usbpad::pads`).

Prove: `gamepad/tests/pads.rs`, `bt/tests/{ingressi,host}.rs`, `cushion/tests/pad.rs`, `controller_windows` in `desk/tests/linux.rs`; `x86/scripts/test-controller.sh` in QEMU coi controller finti `usb-pad-finto.py`.

**Da verificare**: mai provato un controller vero.
