# PCIe, Thunderbolt e USB4

> Stato: enumerazione PCIe, hotplug nativo e blocco del DMA esterno **provati in QEMU**. Il router Thunderbolt/USB4 (NHI) non ha ancora un driver. Nulla è stato provato su hardware reale.
> Legato a [hardware-vocabulary.md](hardware-vocabulary.md), [resource-microkernels.md](resource-microkernels.md), [memory-security.md](memory-security.md) e [firmware-sandbox.md](firmware-sandbox.md).

## 1. Idea

Thunderbolt e USB4 non sono un nuovo tipo di dispositivo. Sono **trasporti**: dentro un solo cavo incapsulano PCIe, DisplayPort e USB. Ogni protocollo viaggia in un **tunnel**.

- Un SSD o una GPU esterna, a tunnel aperto, è un normale dispositivo PCIe dietro una porta con hotplug.
- Quindi il lavoro ha due metà:
  1. **PCIe con hotplug e protezione del DMA.** Vale per tutto: slot dei server, ExpressCard, Thunderbolt, USB4. È fatta (§3 e §4).
  2. **Il router.** Va comandato per scoprire i dispositivi e aprire i tunnel. È il passo successivo (§5).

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
| Tabelle ACPI: MCFG (ECAM), DMAR (Intel), IVRS (AMD) | `discovery/src/acpi.rs` | 6 test sull'host |
| Accesso ECAM, interrupt MSI-X delle porte, inserimento e rimozione, piano `haiku-mk` | `x86/kernel/src/pcie.rs` | `test-pcie.sh` |
| SSD NVMe a caldo | `x86/kernel/src/hotdisk.rs`, `nvme.rs` (`hot`) | `test-pcie.sh`, scenario c |
| Blocco dei bus esterni, finestre DMA, revoca | `x86/kernel/src/iommu.rs` (feature `iommu`) | `test-pcie.sh`, scenario a |

**Inserimento:** interrupt della porta → bus negato nell'IOMMU → enumerazione → BAR assegnate nella finestra della porta → microkernel nel piano.

**Rimozione:** driver fermato → bus master spento → finestre tolte dall'IOMMU → pagine azzerate e liberate → slot spento. Vale anche per la rimozione a sorpresa. Un dispositivo scambiato tra due letture conta come rimozione più inserimento: il nuovo non eredita nulla.

## 4. Sicurezza del DMA

Un dispositivo PCIe legge e scrive la RAM da solo, senza passare dalla CPU. Collegato dall'esterno potrebbe copiare chiavi e password. Le regole:

1. **Con IOMMU:** chi arriva a caldo parte senza alcun accesso. Il monolite concede finestre di pagine nuove e azzerate, con una quota di 4 MB per dispositivo.
2. **Senza IOMMU: fail closed.** Bus master spento sul dispositivo e sulla porta, nessun driver, nessuna finestra.
3. **IOMMU presente ma non sicura per quella porta:** come se mancasse. Il kernel accende solo la prima unità VT-d; se la DMAR assegna la porta a un'altra unità, la porta resta bloccata.
4. **ACS** (se la porta lo ha): la porta scarta richieste con mittente falso. Senza ACS un dispositivo ostile potrebbe fingersi un dispositivo interno. Il log dice `ACS ASSENTE`.

### Misurato in QEMU 8.2.2 con il dispositivo `edu`

- Senza finestra, lettura e scrittura rifiutate, con i guasti registrati da VT-d.
- Con la finestra il DMA passa. Fuori dalla finestra la memoria resta illeggibile.
- Una finestra in sola lettura rifiuta la scrittura. In questo caso QEMU non registra il guasto: su hardware reale **da verificare**.
- Dopo la revoca il DMA è di nuovo rifiutato.
- Senza IOMMU, il bus master spento **sul dispositivo** ferma il DMA.
- Spegnerlo **solo sulla porta** non lo ferma in QEMU. La specifica PCIe lo prevede: **da verificare** su hardware reale. Fino ad allora, senza IOMMU un dispositivo che ignora il proprio bus master non è fermato con certezza.

### Limiti noti

- La feature `iommu` è spenta nell'immagine normale. Lì ogni dispositivo esterno resta bloccato.
- I dispositivi **già collegati all'avvio** sono trattati come interni: bloccarli potrebbe spegnere il disco di sistema su PC che dichiarano hotplug anche per gli slot interni. È un buco reale. Si chiude leggendo la proprietà ACPI `ExternalFacingPort` e il flag di opt-in della DMAR (il parser lo legge già, il kernel non lo usa).
- Nessuna rimappatura degli interrupt: un dispositivo con bus master acceso può scrivere nell'area `0xFEEx_xxxx` e generare interrupt falsi. **Da fare.**
- AMD-Vi: la tabella si legge, il driver manca. Su AMD gli esterni restano bloccati.
- Dopo una sospensione S3 lo stato di IOMMU e porte non viene ripristinato: **da fare** prima di accendere la feature su un portatile.
- Le zone RMRR del firmware si leggono ma non si mappano.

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

Limiti: durante una richiesta la scrivania aspetta il disco, come per i dischi interni. Serve la feature `iommu`: nell'immagine normale il disco resta bloccato.

## 5. Il router e l'NHI (da fare)

L'**NHI** (Native Host Interface) è il controller, a sua volta un dispositivo PCIe, con cui il sistema parla al router. Con anelli di messaggi si leggono e scrivono i registri dei router della catena.

Chi apre i tunnel è il **connection manager**:

- **nel firmware** (molti PC Thunderbolt 3): il sistema approva o rifiuta;
- **nel software** (USB4 e Apple): il sistema scopre i router e costruisce i percorsi.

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
| ECAM, bridge, capability | NHI, router, tunnel |
| Hotplug nativo (`pcie-root-port`, `device_add`, `device_del`) | Rimozione a sorpresa staccando il cavo |
| IOMMU VT-d, finestre, guasti | Più unità VT-d, coerenza delle cache, RMRR |
| MSI-X della porta | Tempi del collegamento, banda, dock con switch |

Comando: `x86/scripts/test-pcie.sh`. Su q35 lo script spegne l'hotplug ACPI, altrimenti QEMU non usa quello nativo.

## 7. Prossimi passi, in ordine

1. **Altri driver a caldo:** xHCI (dock e chiavette USB) e rete. Il modello è quello dell'NVMe: una finestra propria e copia.
2. **Numeri di bus per gli switch inseriti.** Un dock è uno switch: oggi viene riconosciuto e resta bloccato. Serve anche per le catene.
3. **IOMMU completa:** tutte le unità VT-d, rimappatura degli interrupt, dominio stretto per i dispositivi interni. Poi la feature può essere accesa di default.
4. **`ExternalFacingPort`** da ACPI, per i dispositivi presenti all'avvio.
5. **Driver NHI** su un PC reale: scoperta dei router, richiesta all'utente, tunnel PCIe.
6. **AMD-Vi**, poi SMMU su ARM64.
