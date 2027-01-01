# PCIe, Thunderbolt e USB4

> Stato: enumerazione PCIe, hotplug nativo e blocco del DMA esterno **provati in QEMU**, con IOMMU Intel e AMD. Il router Thunderbolt/USB4 (NHI) ha tre modi (§5): Mac del 2013, solo all'accensione ([thunderbolt.md](thunderbolt.md)); PC Intel fino a Meteor Lake, col firmware; USB4 comandato dal sistema, spento. Nulla è stato provato su hardware reale.
> Legato a [hardware-vocabulary.md](hardware-vocabulary.md), [resource-microkernels.md](resource-microkernels.md), [memory-security.md](memory-security.md) e [firmware-sandbox.md](firmware-sandbox.md).

## 1. Idea

Thunderbolt e USB4 non sono un nuovo tipo di dispositivo. Sono **trasporti**: dentro un solo cavo incapsulano PCIe, DisplayPort e USB. Ogni protocollo viaggia in un **tunnel**.

- Un SSD o una GPU esterna, a tunnel aperto, è un normale dispositivo PCIe dietro una porta con hotplug.
- Quindi il lavoro ha due metà:
  1. **PCIe con hotplug e protezione del DMA.** Vale per tutto: slot dei server, ExpressCard, Thunderbolt, USB4. È fatta (§3 e §4).
  2. **Il router.** Va comandato per scoprire i dispositivi e aprire i tunnel. È scritto, da provare su PC veri (§5).

## 2. Generazioni a confronto

Velocità per direzione. Vengono da materiale pubblico, non dalle specifiche: tutte **da verificare** sui documenti ufficiali.

| | Collegamento | Tunnel PCIe | Note |
|---|---|---|---|
| Thunderbolt 3 | 40 Gb/s | fino a 32 Gb/s (Gen 3 x4) | minimo garantito più basso |
| Thunderbolt 4 | 40 Gb/s | 32 Gb/s (Gen 3 x4) | stessa velocità, requisiti minimi più alti, protezione DMA richiesta |
| Thunderbolt 5 | 80 Gb/s, oppure 120 in uscita e 40 in entrata | 64 Gb/s (Gen 4 x4) | l'asimmetria serve agli schermi |
| USB4 v1 | 20 o 40 Gb/s | facoltativo per alcune classi | su base Thunderbolt 3 |
| USB4 v2 | 80 Gb/s, oppure 120 e 40 | facoltativo per alcune classi, fino a Gen 4 x4 | segnale PAM3 |

- Il sistema non deve conoscere questa tabella: legge velocità e larghezza dai registri del collegamento (`pcie/src/express.rs`, fino a Gen 6).
- Un collegamento PCIe dentro un tunnel può dichiarare una velocità che non corrisponde alla banda reale. **Da verificare**: serve una misura, come nel profilo macchina.

Fonti: [Intel, Thunderbolt 5 technology brief](https://intel.com/content/dam/www/central-libraries/us/en/documents/2023-09/thunderbolt-5-technology-brief.pdf), [Intel, performance index](https://intel.com/performance-wired), [USB-IF, annuncio USB 80 Gbps](https://www.usb.org/sites/default/files/2022-10/USB-IF%20USB%2080Gbps%20Announcement_FINAL.pdf), [USB4 su Wikipedia](https://www.wikipedia.org/wiki/USB4).

## 3. Cosa esiste

| Parte | Dove | Prova |
|---|---|---|
| Enumerazione di tutti i bus, capability classiche ed estese, collegamento fino a Gen 6, MSI/MSI-X, BAR, macchina a stati dello slot, politica DMA | crate `pcie/` | 25 test sull'host |
| Tabelle ACPI: MCFG (ECAM), DMAR (Intel), IVRS (AMD) | `discovery/src/acpi.rs` | test sull'host |
| Dock (switch): numeri di bus e indirizzi per tutto ciò che contiene | `tbolt/src/pci.rs`, `pcie.rs` | `test-pcie.sh`, scenario d |
| USB esterno: controller xHCI e ciò che ha attaccato | `xhci.rs` (`hot`), `usbhid.rs` (`hot`, `unplug`) | `test-pcie.sh`, scenario d |
| Accesso ECAM, interrupt MSI-X delle porte, inserimento e rimozione, piano `haiku-mk` | `x86/kernel/src/pcie.rs` | `test-pcie.sh` |
| SSD NVMe a caldo | `x86/kernel/src/hotdisk.rs`, `nvme.rs` (`hot`) | `test-pcie.sh`, scenario c |
| Dialogo col firmware Thunderbolt dei PC Intel, permesso della persona | `tbolt/src/icm.rs`, `x86/kernel/src/tbolt.rs` (`pc`), `desk/src/tbolt.rs` | 9 test sull'host; `test-thunderbolt.sh` |
| Blocco dei bus esterni, finestre DMA, revoca | `x86/kernel/src/iommu.rs` | `test-pcie.sh`, scenario a; `test-iommu.sh`; `test-iommu-s3.sh` |
| Lo stesso sui PC AMD (AMD-Vi) | `mk/src/amdvi.rs`, `x86/kernel/src/amdvi.rs` | `test-pcie.sh`, scenari e, f, g, i; `test-pcie-rete.sh`; `test-iommu.sh`; `test-iommu-s3.sh`; `test-driver.sh` |
| Dispositivi già collegati all'avvio | `aml/` (`external_ports`), `pcie/src/enumerate.rs` (`outside`), `pcie.rs` (`early`) | `test-pcie-avvio.sh` |
| Interrupt falsi scartati | `mk/src/vtd.rs`, `iommu.rs` (`msi`), `amdvi.rs` | `test-pcie.sh`, scenari a ed e |
| Porte con slot dentro un dock, scheda audio USB dietro un dock | `pcie.rs` (`inner`), `tbolt/src/pci.rs` (`assign_dock`), `usbsnd.rs` | `test-pcie.sh`, scenari d e g |
| Dock in fila a un altro dock | `tbolt/src/pci.rs`, `pcie.rs` (`inner`) | `test-pcie.sh`, scenari h e i; `tbolt/tests/pci.rs` |
| Schede di rete PCIe a caldo | `nicpci.rs` (`hot`), `hotnet.rs` | `test-pcie-rete.sh`; `test-pcie.sh`, scenari h e i |

**Inserimento:** interrupt della porta → bus negato nell'IOMMU → enumerazione → BAR assegnate nella finestra della porta → microkernel nel piano.

**Rimozione:** driver fermato → bus master spento → finestre tolte dall'IOMMU → pagine azzerate e liberate → slot spento. Vale anche per la rimozione a sorpresa. Un dispositivo scambiato tra due letture conta come rimozione più inserimento: il nuovo non eredita nulla.

## 4. Sicurezza del DMA

Un dispositivo PCIe legge e scrive la RAM da solo, senza passare dalla CPU. Collegato dall'esterno potrebbe copiare chiavi e password. Le regole:

1. **Con IOMMU:** chi arriva a caldo parte senza alcun accesso. Il monolite concede finestre di pagine nuove e azzerate, con una quota di 4 MB per dispositivo. Alla fine, se un driver ne tiene ancora un pezzo, quelle pagine non si riusano.
2. **Senza IOMMU: fail closed.** Bus master spento sul dispositivo e sulla porta, nessun driver, nessuna finestra.
3. **IOMMU presente ma non sicura per quella porta:** come se mancasse. Le unità VT-d si accendono tutte o nessuna; se la DMAR non dice quale copre la porta, la porta resta bloccata.
4. **ACS** (se la porta lo ha): la porta scarta richieste con mittente falso. Senza ACS un dispositivo ostile potrebbe fingersi un dispositivo interno. Il log dice `ACS ASSENTE`.
5. **Interrupt.** Un interrupt MSI è una scrittura in `0xFEEx_xxxx`: senza controllo, chi può scrivere può fingerne uno. Ora un esterno non ne manda nessuno.
   - **Intel:** la rimappatura è accesa. Un MSI vale solo se il kernel gli ha dato una voce (`iommu::msi`), e solo dal dispositivo giusto. La usano le porte hotplug e la rete virtio, le sole sorgenti di MSI del kernel.
   - **AMD:** la voce del dispositivo esterno li scarta tutti. Gli interni non cambiano.
   - Se un'unità Intel non sa rimappare, o il firmware lo vieta (DMAR), gli esterni restano **bloccati**.

### Misurato in QEMU 8.2.2 con il dispositivo `edu`

- Senza finestra, lettura e scrittura rifiutate, con i guasti registrati da VT-d.
- Con la finestra il DMA passa. Fuori dalla finestra la memoria resta illeggibile.
- Una finestra in sola lettura rifiuta la scrittura. In questo caso QEMU non registra il guasto: su hardware reale **da verificare**.
- Dopo la revoca il DMA è di nuovo rifiutato.
- **Interrupt falsi** (`edu` manda un MSI con l'indirizzo che vuole). Con VT-d: la voce di un altro dispositivo e una voce vuota sono rifiutate, con il guasto registrato; la voce propria passa. Con AMD-Vi: rifiutato. Senza IOMMU: arriva alla CPU.
- La forma vecchia degli MSI, senza voce, con VT-d **passa in QEMU 8.2**, che non emula quel divieto. La specifica la rifiuta: **da verificare** su hardware reale.
- L'unità AMD di QEMU 8.2 non registra mai i guasti. Il rifiuto si vede dalla memoria intatta; il registro dei guasti AMD è **da verificare**.
- Senza IOMMU, il bus master spento **sul dispositivo** ferma il DMA.
- Spegnerlo **solo sulla porta** non lo ferma in QEMU. La specifica PCIe lo prevede: **da verificare** su hardware reale. Fino ad allora, senza IOMMU un dispositivo che ignora il proprio bus master non è fermato con certezza.

### Dispositivi già collegati all'avvio

Con la protezione accesa, chi è attaccato a una presa esterna già all'accensione vale come appena inserito.

- **Chi è esterno:** le porte che il firmware dichiara (`ExternalFacingPort`, letto dall'AML) e le porte con slot dei controller Thunderbolt di Intel.
- **Quando:** prima di ogni driver PCI (`pcie::early`). La IOMMU nega il DMA a quei bus, e i driver di avvio non li vedono. Quando parte la scrivania, dischi, dock e USB ricevono la loro finestra.
- **Senza una IOMMU sicura** (PC che non ce l'ha, spenta nel BIOS, o voce «senza protezione DMA»): valgono come interni, e il log avvisa. Spegnerli toglierebbe tastiera e disco a chi usa un dock. Chi arriva **dopo** l'avvio resta bloccato.
- **Schermo su una scheda esterna:** la scheda resta accesa, perché è lì che si vede il sistema, ma non fa DMA. Il resto di quel dock non parte.
- **HaikuOS installato su un SSD esterno:** GRUB passa al kernel il GUID della partizione da cui è partito. Il disco che ce l'ha si monta come uno interno, ma sempre dalla sua finestra, e gli aggiornamenti lo trovano. Il GUID è casuale: un disco estraneo non può fingersi quello di sistema.
  - Dopo S3 il disco si ricollega prima che qualcuno lo usi. A una richiesta di rimozione (pulsante dello slot) resta acceso.
  - Se con la protezione accesa il disco non risponde, il kernel lo dice e non crea un sistema nuovo su un altro disco vuoto.
  - Staccare il cavo a sistema acceso equivale a togliere il disco di sistema: non provato.
- **Chiavetta live nel dock:** il sistema è già tutto in memoria. I file grandi (modelli dell'IA) si leggono dalla chiavetta quando arriva: non provato.

Prove: `test-avvio-esterno.sh` (installazione vera su un SSD esterno, UEFI e BIOS) e `test-pcie-avvio.sh`, con una tabella ACPI fatta come quella dei portatili (`porte-esterne.py`).

### Come si accende

È accesa di serie, con la voce **«HaikuOS»** (dal 31/12/2026). Nessun PC vero l'ha ancora provata: per questo ci sono due uscite.

- **Da sola:** GRUB conta gli avvii in `haiku_dma` (`grubenv`), e il kernel azzera il conto quando c'è la scrivania, o la richiesta della password dei dischi. Dopo due avvii di fila non riusciti, il terzo parte senza protezione e un avviso lo dice. Anche spegnere il PC due volte durante l'avvio conta. Non copre un blocco che arriva dopo la scrivania, né uno schermo nero con il sistema in piedi.
- **A mano:** «HaikuOS (senza protezione DMA)» vale per quell'avvio. Dopo lo spegnimento automatico compare «HaikuOS (riprova la protezione DMA)».

Dalla ISO e dalla chiavetta non si conta: c'è solo la voce a mano. **Chi ha già HaikuOS installato** non cambia: gli aggiornamenti non riscrivono GRUB, quindi resta spenta finché non si reinstalla.

- **Solo se serve:** la IOMMU si accende sui computer con almeno una porta PCIe dove si collega a sistema acceso, o se un driver isolato la chiede. Senza, non cambia nulla.
- **Intel e AMD:** la stessa voce accende VT-d o AMD-Vi, secondo la tabella ACPI che trova (DMAR o IVRS).
- **Interni:** passaggio diretto se tutte le unità lo sanno fare (su AMD sempre), altrimenti identità su tutta la RAM. Le zone del firmware (RMRR) sono comprese.
- **Firmware:** se ha lasciato accese le sue protezioni (code, interrupt rimappati, zone protette), si spengono prima di passare alle nostre.
- **Invalidazione:** a coda dove c'è, altrimenti con i registri. I PC recenti vogliono la coda.
- **Sospensione S3:** i dispositivi esterni si lasciano andare prima; al risveglio la IOMMU riparte prima di ogni driver, poi si ritrovano come appena inseriti. Provato in QEMU con un disco interno; il ritorno di un esterno dopo S3 è **da verificare**.

### Prova su un PC vero

1. Crea la ISO con `x86/scripts/mkiso.sh` e scrivila su una chiavetta (`install-usb.sh`). Dalla chiavetta i dischi interni non si montano e non si scrivono.
2. Nel BIOS accendi VT-d (Intel) o IOMMU (AMD: «Auto» può voler dire spenta). Su un portatile cerca anche «Kernel DMA Protection».
3. Avvia la voce «HaikuOS».
4. Nel registro di avvio cerca `[ok] IOMMU: N unità VT-d accese` (o `AMD-Vi`), e su Intel `interrupt rimappati`. Se c'è `[avviso] IOMMU: un'unità … non parte`, il sistema va avanti senza protezione.
5. Controlla schermo, tastiera, rete e audio: un problema che con «senza protezione DMA» non c'è viene dalla IOMMU.
6. Collega un SSD o un dock e guarda se compare in Dischi.

Se qualcosa non va, riavvia con «HaikuOS (senza protezione DMA)»: la scelta a mano non si salva.

### Dopo la sospensione

Il firmware dovrebbe riaccendere la finestra ECAM, da cui si leggono i registri PCIe. SeaBIOS non lo fa: il ripristino delle porte andava nel vuoto e nessun dispositivo inserito dopo il risveglio compariva. Ora il kernel salva il registro dell'host bridge Intel (0x60, solo se contiene proprio quell'indirizzo) e lo rimette. Se la finestra resta spenta usa le porte classiche e lo scrive nel log. Prova: `test-thunderbolt.sh` inserisce un SSD prima e dopo S3.

Il firmware può anche scrivere nella memoria bassa, dove il loader ha lasciato la mappa della RAM. Succedeva in QEMU: la mappa risultava rotta e il piano dei microkernel rifiutava ogni dispositivo esterno fino al riavvio. Ora il kernel la salva prima di dormire e la rimette subito dopo (`acpi::suspend`). Prova: `test-pcie-rete.sh`.

### Limiti noti

- **Già collegati all'avvio, casi rimasti aperti:**
  - se il firmware non dichiara la porta e i ponti non sono Thunderbolt di Intel, il dispositivo vale come interno. Succede con prese OCuLink o ExpressCard, e forse con USB4 su AMD: **da verificare**. Il log dice `trattata come interna`;
  - prima del kernel comandano firmware e GRUB: fino ad allora protegge solo il firmware («Kernel DMA Protection»);
  - su un PC con il controller Thunderbolt su scheda separata, il confine sono le porte del controller. Chi sostituisce la scheda stessa non è fermato.
- **Dentro un dock** le porte spesso non hanno ACS: due dispositivi dello stesso dock possono parlarsi senza passare dalla IOMMU. Uno ostile può toccare i registri del vicino, non la memoria del PC. Collega allo stesso dock solo cose di cui ti fidi.
- AMD con SEV-SNP acceso dal firmware (server): regole diverse per le voci, **da verificare**.
- L'IOMMU non difende da una tastiera falsa: un dispositivo USB può sempre fingersi una tastiera e scrivere comandi.

## 4-bis. SSD NVMe esterni

Primo driver che parte a caldo (`x86/kernel/src/hotdisk.rs`). Il disco compare in Dischi con un avviso. Il sistema **non lo monta e non ci scrive** da solo; pool e aggiornamenti non lo scelgono mai da soli.

- **Finestra unica da 1 MB:** code del driver e buffer di passaggio da 512 KB. I dati si copiano da lì, quindi nessun buffer del kernel o delle app è mai esposto. La copia costa: velocità **da verificare**.
- **Il disco non è creduto:**
  - il passo dei doorbell deve stare nella sua BAR, altrimenti scriveremmo nei registri di un altro dispositivo;
  - un giro di completamenti ha un limite;
  - l'accensione aspetta al massimo 5 s, qualunque valore dichiari (**da verificare** con SSD lenti).
- **Rimozione:** le richieste successive falliscono subito. Se Dischi è aperto, l'elenco si aggiorna e la finestra di conferma si chiude: così una formattazione in sospeso non cade su un altro disco.
- **Rimozione chiesta** con il disco nel pool: il pool scrive prima ciò che ha in sospeso.

Provato in QEMU: 576 KB scritti, svuotati e riletti, ritrovati nel file del disco; nessun altro byte cambiato; nessun guasto IOMMU; due giri di inserimento e rimozione.

Non provato: SSD veri, cavo staccato durante una scrittura, un disco davvero ostile, un disco esterno dentro il pool, l'uso da Dischi con il mouse.

Limiti: durante una richiesta la scrivania aspetta il disco, come per i dischi interni.

## 4-ter. Dock e USB esterni

Un dock è uno **switch PCIe** con dentro altri dispositivi. Il kernel aspetta mezzo secondo che i collegamenti interni siano pronti (**da verificare**), assegna bus e indirizzi dentro lo spazio che il firmware ha riservato alla porta, poi tratta ogni dispositivo per conto suo: ognuno ha la propria finestra.

- **Controller USB:** una finestra da 4 MB per lui e per tutto ciò che ha attaccato. Tastiere, mouse, hub, chiavette, stampanti, webcam, rete, Wi-Fi e Bluetooth usano i driver di sempre, con la memoria presa da lì. Provate: tastiera, chiavetta, stampante e scheda audio.
- **Il controller non è creduto:** i registri che dichiara devono stare nella sua BAR, e gli eventi hanno un limite per giro.
- **Staccato:** tutti i suoi dispositivi si fermano insieme. Se smette di rispondere non si aspetta ogni volta il tempo massimo.
- **Audio:** la scheda usa memoria della finestra. Quando il dock va via, il motore la lascia con i giri fermi, prima che la memoria torni libera. In un millesimo si leggono al massimo 512 eventi. Vale anche per il microfono di una webcam.
- **Porte con slot del dock:** ciò che vi si collega dopo si tratta come il dock stesso, anche se è un altro dock. Fino a sei in fila, il massimo di Thunderbolt. Il kernel divide fra loro i bus e la memoria che avanzano. Le guarda ogni 50 ms: da fuori non accetta interrupt.
- I bus dietro le porte hotplug sono invisibili ai driver di avvio, che darebbero loro memoria di sistema.

Provato in QEMU con uno switch che contiene un SSD, un controller USB, una tastiera, una chiavetta, una stampante e una scheda audio. A dock acceso si aggiunge un secondo SSD, si legge e si toglie; poi va via tutto mentre la scheda suona. QEMU non sa inserire a caldo uno switch pieno: il dock c'è dall'avvio e il kernel di prova gli toglie bus e indirizzi, come se arrivasse in quel momento. La rimozione è vera.

**Due dock in fila**, provati con Intel e AMD: una scheda di rete nel primo, un'altra e un SSD nel secondo. Il secondo si collega quando il primo è già acceso: riceve bus dentro quelli del primo, e chi c'era già non si sposta. Nella sua porta vuota si aggiunge e si toglie un altro SSD. Con AMD il secondo va via da solo e la rete del primo continua; con Intel se ne vanno insieme, perché la VT-d di QEMU 8.2 va in crash alla prima invalidazione dopo la rimozione di uno switch. Anche qui lo switch c'è dall'avvio, e il kernel di prova non lo vede finché non lo «collega». Sei dock in fila sono provati solo sull'host, con un albero finto.

Limiti:

- Più dock in fila: serve che il firmware abbia riservato abbastanza bus e memoria. Ogni porta vuota riceve una parte uguale di ciò che avanza, quindi a ogni dock in fila lo spazio si riduce. Quanto ne riservano i PC veri è **da verificare**.
- Il kernel segue al massimo 32 porte e 24 dispositivi esterni in tutto.
- Il microfono di una webcam dietro un dock usa lo stesso codice della scheda audio, ma non è provato. **Da verificare**, come la qualità del suono con dock veri.
- Se il firmware non ha riservato bus o memoria alla porta, il contenuto del dock resta spento e il log lo dice.
- L'uscita video del dock passa da DisplayPort, non da PCIe: serve il driver NHI o quello del firmware.

## 4-quater. Schede di rete PCIe esterne

Molti dock hanno la rete su PCIe invece che su USB. I driver sono quelli di sempre (`nicdrv/`), nella loro corazza di registri; cambia da dove prendono la memoria.

- **Finestra da 128 KB:** code e buffer stanno lì. Ogni frame si copia, quindi la scheda non vede altra memoria.
- **Modelli:** Intel I210, I211 e I350 (igb), I225 e I226 (igc), e1000e, Realtek a 1 e 2,5 Gb/s. Provati in QEMU: 82576 (igb) e 82574 (e1000e). Gli altri sono **da verificare**. Le schede a 10 Gb/s di Aquantia non hanno ancora un driver: il log e Impostazioni le elencano come sconosciute.
- **Arrivo:** la scheda entra nella rete e chiede un indirizzo da sola. Se torna la stessa, riprende il suo posto.
- **Rimozione:** prima esce dalla rete, poi si spegne, poi perde la finestra. Le connessioni aperte cadono.
- **Non è creduta:** i suoi registri devono stare nella sua BAR; lunghezze e frame rotti si scartano; consegna al massimo 512 frame al millesimo, così non tiene il core per sé.
- **Nessun interrupt:** la guarda il timer, ogni millesimo. Risponde un po' più tardi di una scheda interna. Velocità e latenza **da verificare**.

Provato in QEMU con IOMMU Intel e AMD: 2 MB scaricati, di nuovo dopo la sospensione S3, scheda tolta, rimessa allo stesso posto, tolta appena accesa, scambiata con un altro modello. Senza IOMMU resta spenta.

Non provato: schede e dock veri, cavo staccato durante un trasferimento. Le schede Wi-Fi PCIe esterne restano spente.

## 5. Il router e l'NHI

L'**NHI** (Native Host Interface) è il controller, a sua volta un dispositivo PCIe, con cui il sistema parla al router. Con anelli di messaggi si leggono e scrivono i registri dei router della catena.

Chi apre i tunnel è il **connection manager**:

| Dove sta | Computer | In HaikuOS |
|---|---|---|
| nel firmware | PC Intel: Alpine Ridge, Titan Ridge, Maple Ridge, integrati da Ice Lake a Meteor Lake | sì, mai provato su un PC vero |
| nel sistema | AMD con USB4, Intel da Lunar Lake, Barlow Ridge (Thunderbolt 5) | scritto ma **spento** (feature `usb4` del kernel) finché non è provato su un PC vero; senza, il comando `thunderbolt` lo dice |
| nel sistema | Mac con Thunderbolt 2 | solo all'accensione ([thunderbolt.md](thunderbolt.md)) |

### PC Intel: il firmware apre, la persona decide

`tbolt/src/icm.rs` (protocollo) e `x86/kernel/src/tbolt.rs`, modulo `pc`:

1. All'avvio si accende il controller e gli si dice che il sistema c'è. Il firmware risponde col livello scelto nel BIOS.
2. Attacchi un dispositivo: arriva un avviso col suo nome. Il nome lo dice lui, quindi non prova chi è.
3. Nel Terminale, `thunderbolt` elenca i dispositivi e `thunderbolt consenti` dà il permesso.
4. Il firmware apre il collegamento, e il dispositivo compare come un PCIe inserito a caldo (§4-bis e §4-ter).

Regole:

- **Senza IOMMU il permesso non parte.** Il comando dice di accendere VT-d o IOMMU nel BIOS. Schermi e USB del dock non passano da qui.
- Con livello `none` il BIOS lascia aprire tutto al firmware. Resta il blocco del DMA: senza IOMMU il dispositivo è spento.
- Il permesso vale finché il dispositivo resta attaccato. Un altro nella stessa presa deve chiederlo di nuovo.
- Dopo S3 si riparte da capo: il firmware ridice che cosa è attaccato.
- Il livello `secure` si comporta come `user`: la chiave sul dispositivo non è ancora usata.
- Non si aspetta mai: un giro ogni 50 ms. Un firmware che non risponde a tre tentativi si lascia stare.

**Prova:** QEMU non ha un controller Thunderbolt. `x86/scripts/test-thunderbolt.sh` ne mette uno finto in memoria condivisa, col firmware in uno script: avviso, permesso, SSD letto, staccato, S3, di nuovo tutto; e senza IOMMU nessun permesso. `cargo test` in `tbolt/` prova rifiuti, scadenze, catene, messaggi rotti e firmware muto. I numeri dei registri vengono dalla lettura del driver di Linux, non da un controller vero.

### USB4: apre tutto il sistema

`tbolt/src/usb4.rs`, comandato dallo stesso modulo `pc`. Si accende compilando il kernel con `KERNEL_FEATURES="iommu usb4"`.

1. **Prima guarda.** Se uno schermo acceso dal firmware passa dal controller, non tocca niente: nessun driver video del sistema saprebbe riaccenderlo.
2. **Poi chiede.** Il firmware cede il comando con `_OSC` di `\_SB` (`Aml::usb4_control`). Se vieta il PCIe o l'USB 3, quelli non si aprono. Senza `_OSC` non c'è nessuno a cui chiedere.
3. **Azzera.** I collegamenti lasciati dal firmware si chiudono: anche un disco già attaccato ha bisogno del permesso.
4. **Accende i router** uno a uno, fino a sei in catena, e unisce le due corsie del cavo.
5. **USB 3 da solo**, come una presa USB. **PCIe solo col permesso**, con le regole di sopra; in una catena, prima quello più vicino al computer.

Va anche coi dispositivi Thunderbolt 3 attaccati a una presa USB4: per loro si apre solo il PCIe.

Limiti:

- **Schermi**: quelli attaccati attraverso USB4 o Thunderbolt dopo l'avvio non si accendono. Servono prima driver video che li riconoscano. Quelli collegati direttamente, anche da USB-C, non passano da qui.
- Il dispositivo si chiama col suo numero (`USB4 8086:0b26`): il nome scritto dentro di lui non si legge ancora.
- Niente risparmio energetico del cavo, niente rete fra due computer.
- Il collegamento PCIe esteso di Thunderbolt 5 non si usa: va alla velocità di prima.
- Il numero di posti in memoria di ogni percorso viene da ciò che il router chiede; coi Thunderbolt 3 è fisso.

**Prova:** `cargo test` in `tbolt/` usa una rete di router finti che rifiuta i passi fuori ordine: catene, scambi, avvisi falsi, firmware che nega. `x86/scripts/test-usb4.sh` mette la stessa rete davanti al kernel vero in QEMU: USB 3, permesso, SSD letto, staccato, S3, di nuovo tutto; e senza IOMMU niente PCIe.

### Livelli di sicurezza

| Livello | Comportamento |
|---|---|
| `none` | tunnel aperti senza chiedere |
| `user` | l'utente autorizza prima che si apra il tunnel PCIe |
| `secure` | come `user`, più una chiave salvata sul dispositivo e verificata con una sfida |
| `dponly` | solo DisplayPort e USB, niente PCIe |
| `usbonly` | solo USB del dock, dettagli **da verificare** |
| `nopcie` | tunnel PCIe vietati dal BIOS (alcuni sistemi USB4) |

Fonte: [kernel Linux, USB4 and Thunderbolt](https://docs.kernel.org/admin-guide/thunderbolt.html).

L'autorizzazione dice **chi** si collega. L'IOMMU limita **cosa può fare** dopo. HaikuOS le vuole entrambe: l'identità di un dispositivo si può imitare, il blocco del DMA no.

## 6. Dove si prova

| In QEMU | Solo su hardware reale |
|---|---|
| ECAM, bridge, capability; dialogo col firmware Thunderbolt, con un controller finto (`test-thunderbolt.sh`), router USB4 finti (`test-usb4.sh`) | NHI, router, tunnel |
| Hotplug nativo (`pcie-root-port`, `device_add`, `device_del`) | Rimozione a sorpresa staccando il cavo |
| IOMMU VT-d e AMD-Vi, finestre, interrupt falsi, S3 | Più unità VT-d, coerenza delle cache, RMRR |
| MSI-X della porta | Tempi del collegamento, banda, dock con switch |

Comandi: `test-pcie.sh`, `test-pcie-rete.sh`, `test-iommu.sh`, `test-iommu-s3.sh`, `test-iso-iommu.sh` (con la ISO vera). Su q35 lo script spegne l'hotplug ACPI, altrimenti QEMU non usa quello nativo.

## 7. Prossimi passi, in ordine

1. **Prova su PC veri**, Intel e AMD, della protezione accesa di serie (§4).
2. **Prova del gestore USB4** (§5) su un PC AMD o Intel recente: se regge, si accende da sé. Poi gli schermi, quando un driver video li riconosce.
3. **SMMU** su ARM64, poi un driver per la rete a 10 Gb/s di Aquantia, comune nei dock grandi.
