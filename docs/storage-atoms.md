# Storage a componenti atomici

> Stato: v1 su x86-64, verificata **solo in QEMU 8.2** (IDE, AHCI con NCQ, NVMe). Nessun supporto dichiarato per hardware reale: tutto ciò che non è misurato è **da verificare**.
> Legato a [resource-microkernels.md](resource-microkernels.md) (contratto dei driver), [machine-profile.md](machine-profile.md) (manopole e calibrazione) e [hardware-compatibility.md](hardware-compatibility.md).

## 1. Idea

Un disco non è un driver monolitico. È una composizione di **atomi**: pezzi piccoli, puri e testati sull'host.
Ogni controller (IDE, AHCI, NVMe) usa gli stessi atomi. Cambia solo il trasporto: registri, porte, memoria DMA.

Regola: **la logica nel crate, il kernel solo I/O.**

## 2. Atomi (crate `blk/`, `haiku-blk`)

`no_std`, senza heap, solo interi. 53 test sull'host: `cd blk && cargo test`.

| Atomo | File | Cosa fa | Chi lo usa |
|---|---|---|---|
| Tag a profondità fissa | `tags.rs` | Fino a 64 richieste in volo, ognuna con un tag. Un tag torna libero solo al suo completamento. | NVMe (CID), AHCI (slot) |
| Coppia SQ/CQ | `ring.rs` | Coda di invio (piena se tail+1 = head) e di completamento (bit di fase). Offset dei doorbell. | NVMe; AHCI usa lo stesso schema con PxSACT/PxCI (`tags::ahci_done`) |
| Motore delle richieste | `pump.rs` | Spezza un trasferimento in richieste da N byte e ne tiene D in volo. Dopo un errore non invia più nulla e aspetta quelle in volo. | tutti |
| DMA | `dma.rs` | Liste PRP (NVMe, una pagina di lista per richiesta) e tabelle PRDT (AHCI, voci fino a 4 MB). | NVMe, AHCI |
| IDENTIFY ATA | `ata.rs` | Modello, serie, LBA28/48, settore logico, NCQ, rotazione (parola 217), TRIM (parola 169), zeri dopo TRIM (parola 69), blocchi per TRIM (parola 105). FIS H2D, NCQ, TRIM, intestazioni AHCI. Intervalli TRIM (8 byte, fino a 65535 settori). | IDE, AHCI |
| NVMe | `nvme.rs` | Registri CAP/CC/CSTS, comandi admin e I/O (64 byte), completamenti, IDENTIFY controller e namespace, MDTS. Dataset Management con Deallocate (fino a 256 intervalli), ONCS, DLFEAT. | NVMe |
| Area di prova | `area.rs` | Marcatore nell'ultimo settore, schema di dati per settore e seme, verifica. | prova e calibrazione |
| Salute | `health.rs` | Log SMART NVMe, attributi ed esito SMART ATA, avvisi con nome, codifica fissa per il canale mk. | NVMe, AHCI |
| Ripresa | `recover.rs` | Regola dopo un errore: riportare, azzerare, riprovare una volta, spegnere. | NVMe, AHCI |
| Manopole | `tune.rs` | Varianti di profondità (1, 4, 16, 32) e di dimensione (4, 16, 64, 128 KB), entro i limiti del disco. | profilo macchina |
| Interfaccia | `lib.rs` | Trait `Block`: `info`, `read`, `write`, `flush`, `discard`, `health`, `tuning`/`set_tuning`. Errori comuni (`Error`). | tutti |

## 3. Kernel x86-64

| File | Ruolo |
|---|---|
| `nvme.rs` | Nuovo. Coda admin, IDENTIFY, una coppia di code I/O (64 voci), lettura, scrittura, flush. Polling, senza interrupt. |
| `ahci.rs` | Riscritto. Avvio delle porte, IDENTIFY, NCQ (READ/WRITE FPDMA QUEUED) con più comandi in volo; senza NCQ un comando alla volta (DMA EXT). Riavvio della porta dopo un errore. |
| `ata.rs` | IDE PIO invariato. Aggiunto solo `identify()` grezzo; `sectors()` lo usa. |
| `blkdev.rs` | Nuovo. MMIO, memoria DMA, IDE dietro `Block`, registro dei dischi, prova all'avvio, manopole del profilo, `take_for_fs()` per il file system di sistema. |
| `drivers.rs` | Un manifest in più (`storage-nvme`); l'IDE si registra in `blkdev`. |
| `profile.rs` | Manopole dello storage registrate prima del caricamento; identità dei dischi nell'impronta. |
| `main.rs` | Due moduli e una chiamata (`blkdev::selftest()`). |

Memoria: il kernel ha la mappa identità su 0–1 GB e 3–4 GB. Indirizzo fisico = virtuale. Un BAR fuori da questa mappa viene rifiutato. Con paging per processo servirà una traduzione: **da fare**.

## 4. Sicurezza dei dati

- Le prove scrivono **solo** nell'area di prova. L'area esiste solo se l'ultimo settore contiene il marcatore `HAIKU-PROVA-BLK1` con somma FNV-1a valida.
- L'area non può comprendere il settore 0 né il marcatore.
- Senza marcatore: si legge il settore 0 e basta.
- Il marcatore si mette con `x86/scripts/blk-area.py immagine START [COUNT]`.
- `test-storage.sh` controlla con sha256 che fuori dalle aree non cambi un byte, e che un disco senza marcatore resti identico.

## 4b. TRIM (`Block::discard`)

| Controller | Comando | Quando si invia | Zeri garantiti (`Info::trim_zeroes`) |
|---|---|---|---|
| NVMe | Dataset Management (0x09) con Deallocate, fino a 256 intervalli per comando | ONCS bit 2 | DLFEAT = 001b nel namespace |
| AHCI | DATA SET MANAGEMENT (0x06) con TRIM, intervalli in DMA, `parola 105` blocchi per comando (al massimo 8) | IDENTIFY parola 169 bit 0 | parola 69 bit 14 e bit 5 |
| IDE | nessuno | mai | no |

`Info::trim` vale vero solo se il driver invia davvero il comando. Senza supporto `discard` torna `Ok` e non fa nulla: è un consiglio al disco, non un obbligo. Lo scarto è sincrono, con nessun'altra richiesta in volo.

Prova: dopo la verifica dell'area si scarta 1 MB e si fa flush. Se il disco garantisce gli zeri, si rilegge e si controlla. In `test-storage.sh` (con `discard=unmap`) si controlla anche dal lato dell'ospite: il MB scartato è a zeri nel file, il settore dopo ha ancora i dati.

```text
[blk] ahci0: TRIM di 1024 KB riuscito in 5024 us (zeri non garantiti: nessuna verifica)
[blk] nvme0: TRIM di 1024 KB riuscito in 3627 us, rilettura a zeri ok
```

## 4c. Salute (`Block::health`)

`fn health(&mut self) -> Result<Option<health::Health>, Error>`. `Ok(None)` = il disco o il driver non danno dati.

| Campo di `Health` | NVMe (Get Log Page 02h) | AHCI (SMART, solo se IDENTIFY 82 e 85 bit 0) | IDE |
|---|---|---|---|
| `ok`, `warnings` | Critical Warning = 0; bit 0..5 | RETURN STATUS (B0h/DAh); `W_FAILING` se soglia superata | nessun dato |
| `temperature_c` | temperatura composita | attributo 194, altrimenti 190 (aria) | |
| `power_on_hours` | sì | attributo 9 | |
| `percent_used` | sì (può superare 100) | `None` | |
| `media_errors` | sì | attributo 187, se c'è | |

- Solo comandi di lettura. Se SMART è spento il driver non lo accende: torna `None`.
- `health::warning_names(h.warnings)` dà i nomi degli avvisi.
- I dischi registrati passano dal canale mk: la salute viaggia codificata in 32 byte.
- I valori grezzi ATA dipendono dal produttore (ore in altre unità, temperatura): su dischi reali **da verificare**.
- In QEMU i valori sono finti. Il caso "guasto previsto" è provato solo nei test sull'host.

```text
[blk] nvme0: salute ok, 50 C, usura 0%, 0 ore di accensione, errori del supporto 0
[blk] ahci0: salute ok, 31 C, 1 ore di accensione
[blk] ide0: salute: nessun dato
```

## 4d. Disco che non risponde o sbaglia (`recover.rs`)

Regola: **non si torna mai al chiamante con richieste in volo.** Il controller potrebbe scrivere in memoria già liberata, e un completamento in ritardo potrebbe sembrare quello di una richiesta nuova con lo stesso tag (dati sbagliati senza errore).

| Caso | Azione |
|---|---|
| Errore del disco, niente in volo | si riporta |
| Errore con richieste in volo | si azzera, poi si riporta |
| Nessuna risposta per 5 s, o controller guasto o sparito | si azzera e si riprova **una** volta |
| Di nuovo muto, o azzeramento fallito | fuori servizio: ogni chiamata torna subito `Controller` |

- **NVMe**: azzerare = CC.EN a 0, RDY a 0, code vuote, code I/O ricreate. Senza novità si guarda CSTS ogni 10 ms: guasto fatale o registri a tutti 1 (tolto dal bus) si vedono subito.
- **AHCI**: azzerare = porta ferma, COMRESET, porta riavviata. Si fa anche dopo un errore NCQ: secondo lo standard il disco rifiuta i comandi finché non lo si azzera (o non si legge il log 10h). Collegamento caduto: visto entro 10 ms.
- **AHCI fuori servizio**: motori fermi, COMRESET, collegamento spento (PxSCTL.DET = 4). Fermare i motori da solo non basta: in QEMU una lettura già partita scriveva ancora, e una volta è finita nel codice del kernel.
- Se un controller non si ferma, si toglie il bus master PCI. Su AHCI questo spegne tutti i dischi di quel controller: memoria integra prima di tutto.
- Attesa peggiore prima del fuori servizio: circa 10 s più gli azzeramenti. In quel tempo chi chiama è fermo.
- Un disco fuori servizio torna solo al riavvio.

Prova: `x86/scripts/test-disk-recovery.sh` (circa 45 s), per NVMe e AHCI: disco che tace e torna, disco morto, settore con errore di I/O.

## 4e. Sospensione e spegnimento

In S3 i dischi perdono corrente: indirizzi, code e stato. Un comando mandato senza riaccenderli può perfino sembrare riuscito e restituire dati sbagliati (visto in QEMU su AHCI).

- **Prima** (S3, S5, riavvio), `blkdev::sleep()`:
  - NVMe: notifica di spegnimento (CC.SHN) a tutti i controller insieme, poi si aspetta CSTS.SHST. Il disco svuota la cache da sé.
  - AHCI: FLUSH CACHE EXT, poi STANDBY IMMEDIATE (testine a riposo).
  - Al massimo 5 s per passo. Un disco che non conferma dà un avviso, non blocca lo spegnimento.
- **Dopo**, al primo uso: il driver vede di aver perso corrente (`Recover::stale`), rimette comando e BAR e azzera il controller. Se non riparte va fuori servizio. Nessuna chiamata al risveglio: vale anche se la sospensione fallisce.
- IDE: ogni scrittura svuota già la cache.

Prova: `test-s3.sh` sospende con un disco NVMe e uno SATA, poi scrive, rilegge e verifica. Bridge PCI e dischi reali dopo S3: **da verificare**.

## 5. Manopole nel profilo

Due manopole per famiglia: `nvme.coda`, `nvme.blocco`, `ahci.coda`, `ahci.blocco`. L'IDE resta sempre sulla base (PIO, un settore alla volta).

Calibrazione (solo al primo avvio o con hardware cambiato):
1. Si scrive lo schema in 4 MB dell'area di prova del primo disco della famiglia.
2. `blocco`: si leggono i 4 MB con una richiesta alla volta, per ogni dimensione. Migliore di 3 misure, dati verificati.
3. `coda`: stessa prova con la dimensione scelta, per ogni profondità.
4. Budget: 1 s per manopola. Una variante che sbaglia la verifica viene scartata (regola del `Tuner`).

Senza area di prova (quasi tutti i PC) si usa `Tuning::USUAL`: 8 richieste in volo da 128 KB, entro ciò che il disco dichiara. Prima si restava alla base, 4 KB una alla volta. Se il disco non risponde e va azzerato, torna alla base fino al riavvio.

**Gruppi** (`Block::read_many`, `write_many`): più tratti sparsi in un buffer solo, i dati e poi la tabella dei tratti (`haiku_blk::batch`), così passano interi dal canale del driver; `pump::run_many` li tiene in volo insieme.

La scelta vale per tutti i dischi della famiglia. Il profilo salva anche l'identità dei dischi: disco diverso, si ricalibra.

## 6. Verifica in QEMU

`x86/scripts/test-storage.sh`: IDE master (immagine di avvio allungata a 70 MB), AHCI porta 0 e NVMe (64 MB con area), AHCI porta 1 senza area. Due avvii: il primo calibra, il secondo carica il profilo.

Esempio misurato (QEMU 8.2, TCG, contenitore senza KVM, 8 MB per disco, 256 KB per l'IDE):

```text
[profilo] calibrazione nvme.blocco: 4 varianti provate, scelta 128 KB, scartate 0
[profilo] calibrazione nvme.coda: 4 varianti provate, scelta 16, scartate 0 (su nvme0, 4096 KB letti per prova)
[blk] ide0: area di prova 256 KB a LBA 16384 (prima di dicembre: 8192): scrittura 6.0 MB/s, lettura 6.6 MB/s, verifica ok (coda 1, richieste 64 KB)
[blk] ahci0: area di prova 8192 KB a LBA 2048: scrittura 421.3 MB/s, lettura 4914.0 MB/s, verifica ok (coda 32, richieste 128 KB)
[blk] nvme0: area di prova 8192 KB a LBA 2048: scrittura 481.1 MB/s, lettura 3816.7 MB/s, verifica ok (coda 16, richieste 128 KB)
```

Come leggere i numeri: sono velocità **dell'emulatore**, non di un disco. QEMU legge dalla cache del sistema ospite, quindi le letture superano qualsiasi SSD reale. Tra un avvio e l'altro variano anche del 3×. Servono a confrontare le varianti sulla stessa macchina, non a promettere prestazioni. Su hardware reale: **da verificare**.

Anche i test esistenti passano: `test-qemu.sh` (dischi senza area: solo letture), `test-profile.sh` (nessun disco NVMe/AHCI: 2 manopole come prima).

## 7. Limiti noti

- Solo QEMU. Nessun disco reale provato: NVMe, AHCI e tempi di attesa **da verificare**.
- Polling, senza interrupt né MSI/MSI-X.
- NVMe: un solo namespace (il primo attivo), una coppia di code I/O, pagine da 4 KB (MPSMIN deve essere 0), niente metadati per blocco.
- AHCI: solo LBA48; nessuna gestione di moltiplicatori di porta, hot-plug, ATAPI.
- IDE: canale primario, LBA28, PIO (invariato).
- IDE: `discard` non invia nulla (`Info::trim = false`): `ata.rs` resta PIO e invariato.
- AHCI: TRIM provato solo con QEMU, che non dichiara gli zeri dopo lo scarto (parola 69): lì il contenuto riletto non si verifica. Dischi reali: **da verificare**.
- Le manopole si calibrano su letture; per le scritture la stessa scelta è un'ipotesi **da verificare**.
- Nessun adattamento durante l'uso (solo calibrazione): non c'è ancora I/O continuo su cui misurare.
- Al massimo 4 controller NVMe e 4 AHCI.
- Ripresa dopo un errore provata solo in QEMU: tempi e comportamento dei dischi reali **da verificare**.
