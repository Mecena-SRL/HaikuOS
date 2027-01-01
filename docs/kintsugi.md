# Kintsugi: il file system di HaikuOS

Stato: implementato in `kintsugi/` (crate `no_std` + `alloc`), testato sull'host e avviato nel kernel x86-64 in QEMU. Formato su disco versione 2. Data: 2026-12-01.
Il nome viene dall'arte giapponese di riparare la ceramica con l'oro: il file system trova i propri danni e li ripara.

## 1. Obiettivo

Prendere le idee migliori dei file system moderni e metterle in un progetto nuovo, scritto da zero in Rust, senza i compromessi storici che quei sistemi si portano dietro:

- **Integrità totale.** Nessun dato sbagliato restituito come buono, mai.
- **Atomicità.** Dopo una caduta di corrente il file system si monta sempre, senza fsck, in uno stato coerente.
- **Auto-riparazione.** Una copia sana ripara quella danneggiata, anche durante una lettura normale.
- **Versatilità.** Snapshot, cloni, reflink, deduplica, compressione, cifratura, più dischi di taglie diverse, crescita a caldo.
- **Portabilità.** Lo stesso codice gira nel kernel e sull'host: x86-64, i686 e ARM bare-metal compilano.

## 2. Stato dell'arte (ricerca)

### File system di riferimento

| Sistema | Idea migliore | Limite noto | Fonte |
|---|---|---|---|
| OpenZFS 2.3 | Albero di Merkle (checksum nel puntatore padre), birth time per snapshot e liberazione, copie "ditto" dei metadati, RAIDZ expansion, fast dedup, Direct IO | Dedup ancora costosa in RAM; licenza; pool difficili da restringere | [The Register](https://www.theregister.com/2025/01/23/openzfs_23_raid_expansion/), [TrueNAS](https://truenas.com/blog/fangtooth-openzfs-23) |
| Btrfs | Un solo spazio di chiavi nel B-tree, reflink, RAID1 su dischi di taglie diverse | RAID5/6 ancora non maturo; checksum nel blocco stesso, non nel genitore | `docs/filesystem-roadmap.md` §2 |
| bcachefs 1.38 | Snapshot a versioni sulle chiavi, tiering SSD/HDD, erasure coding senza write hole, 255 dispositivi | Uscito dal kernel Linux nel 2025, oggi è un modulo esterno | [Phoronix](https://phoronix.com/news/bcachefs-1.37-released), [linuxiac](https://linuxiac.com/bcachefs-is-no-l), [botmonster](https://botmonster.com/self-hosting/bcachefs-mainline-kernel-vs-btrfs-zfs/) |
| APFS | Cloni di file e cifratura multi-chiave | Nessun checksum dei dati utente | [Apple](https://developer.apple.com/library/prerelease/content/documentation/FileManagement/Conceptual/APFS_Guide/Features/Features.html), [Eclectic Light](https://eclecticlight.co/2024/04/11/apfs-encryption-and-sealing/) |
| ReFS | Integrity streams; block cloning con contatori di riferimento solo per le regioni copiate | Checksum dei dati opzionali | [Microsoft](https://learn.microsoft.com/windows-server/storage/refs/refs-overview), [block cloning](https://learn.microsoft.com/windows-server/storage/refs/block-cloning) |
| F2FS / ZNS / FDP | Scrittura sequenziale "in avanti", adatta a flash, SD e dispositivi a zone | — | [SilentZNS](https://arxiv.org/abs/2511.04687v1), [SNIA FDP](https://www.snia.org/sites/default/files/technical-work/whitepapers/IntroductiontoStorageDataPlacementwithFDP.pdf) |
| Synology Btrfs + SHR | Dischi di taglie diverse usati per intero; lo scrub del file system ripara dalla ridondanza RAID | Due livelli separati (md + Btrfs): la parità RAID non conosce i checksum | [Synology KB](https://kb.synology.com/en-my/DSM/help/DSM/StorageManager/storage_pool_data_scrubbing?version=6) |

### Ricerca accademica

| Lavoro | Idea | Fonte |
|---|---|---|
| BetrFS (FAST 2015-2018) | Bε-tree: piccole scritture accorpate in grandi I/O sequenziali | [FAST '18](https://www.cs.unc.edu/~porter/pubs/fast18-final129.pdf) |
| SquirrelFS (OSDI 2024, TOCS 2025) | Il compilatore Rust controlla l'ordine delle scritture (typestate) | [arXiv](https://arxiv.org/pdf/2406.09649) |
| OSDI 2025 | Verifica della crash consistency indipendente dallo strumento | [OSDI '25](https://www.usenix.org/system/files/osdi25-leblanc.pdf) |
| Test di crash a scatola nera | CrashMonkey/ACE: si simulano cadute in ogni punto | [arXiv](https://arxiv.org/pdf/1810.02904) |

FAST '26 ([lista](https://www.usenix.org/conference/fast26/spring-accepted-papers)) conferma due direzioni: i dischi disaggregati e il posizionamento dei dati su FDP.

Molte fonti sono state lette solo dai risultati di ricerca: le cifre di terzi vanno **verificate** prima di citarle altrove.

## 3. Le scelte di Kintsugi

### Le idee che abbiamo preso

| Idea | Da chi | Perché |
|---|---|---|
| Checksum nel puntatore padre (albero di Merkle) fino al superblocco | ZFS | Rileva bit rot, scritture perse, fantasma o mal indirizzate. Un checksum dentro il blocco (Btrfs) non vede un blocco valido finito nel posto sbagliato |
| BLAKE3 a 256 bit | Ricerca crittografica 2020+ | Impronta crittografica e veloce. Serve anche come MAC e come derivazione delle chiavi: un solo primitivo |
| Copy-on-write con commit a superblocco singolo, anello di 8 superblocchi alle due estremità del disco | ZFS (uberblock), WAFL | Atomicità senza journal. Riavvolgimento automatico se l'ultima transazione è rotta |
| Quarantena dei blocchi liberati per 2 transazioni | ZFS | Il riavvolgimento resta sicuro: i blocchi di una transazione precedente non sono ancora stati riusati |
| Un solo B+albero per dataset, chiavi (oggetto, tipo, offset), nodi da 16 KiB compressi | Btrfs, bcachefs | Struttura unica per inode, cartelle, estensioni e attributi; località |
| Birth time + "prev snapshot" per decidere se un blocco si libera | ZFS | Snapshot gratis, senza contatori globali né aggiornamenti a cascata |
| Contatori solo per i blocchi condivisi esplicitamente | ReFS | Reflink e deduplica senza pagare i contatori per ogni blocco |
| Puntatori delle foglie in chiaro anche nei dataset cifrati | ZFS | Scrub, GC e ricostruzione funzionano senza la chiave |
| Cifratura SIV deterministica (BLAKE3-keyed + XChaCha20), chiave del dataset avvolta dalla passphrase | Nostra combinazione (SIV: Rogaway-Shrimpton) | Resiste al riuso del nonce dopo un crash; permette la deduplica dei dati cifrati; cambiare passphrase non riscrive i dati |
| Nomi delle cartelle indicizzati da hash con chiave casuale per dataset | — | Ricerca in O(log n) e protezione dagli attacchi di collisione |
| Copie 1-3 su dispositivi diversi, scelti per spazio libero | Btrfs RAID1, bcachefs replicas, Synology SHR | Dischi di taglie diverse usati per intero, senza livello RAID separato |
| Metadati con una copia in più dei dati, anche su un solo disco | ZFS ditto blocks | Un settore rotto non fa perdere una cartella intera |
| Space map derivabile, con una sola copia | — | Se è danneggiata si ricostruisce dalla raggiungibilità: è una cache, non una fonte di verità |
| Allocazione che scrive "in avanti" (next-fit) | F2FS, LFS | Scritture sequenziali: meglio per SD, flash, SMR e, in futuro, ZNS |
| Invio incrementale che salta i sottoalberi con impronta uguale | ZFS send | Costo proporzionale alle modifiche |
| Record da 64 KiB, buchi per i record di zeri, file piccoli inline nella foglia | ZFS, Btrfs | Meno spazio e meno I/O |
| Test di crash a ogni scrittura con cache volatile simulata (scritture perse, riordinate, strappate) | CrashMonkey | Prova empirica dell'atomicità |
| Stripe a larghezza variabile per blocco, sempre nuove | ZFS RAIDZ, bcachefs erasure coding | Nessun write hole, nessun read-modify-write, dischi di taglie diverse |
| Reed-Solomon con matrice di Cauchy su GF(2^8) | Codici MDS classici | Parità da 1 a 3 con lo stesso codice |
| Ricostruzione combinatoria guidata dall'impronta | ZFS RAIDZ | Trova la colonna che mente anche senza errori di I/O |
| Tabella di rilocazione (indirizzo + nascita → posizione nuova) | ZFS device removal (indirect vdev) | Spostare blocchi condivisi con snapshot senza riscriverli; la nascita nella chiave permette di riusare lo spazio liberato |
| Tabella di rimodellamento (indirizzo + nascita → puntatore con un'altra disposizione) | Nessuno (ZFS rifiuta la rimozione da un RAIDZ) | Togliere un disco da un RAID largo quanto il pool: la stripe si restringe con la stessa parità, anche nei blocchi delle snapshot |
| Classi di disco, cache di scrittura veloce, mover in background | bcachefs (foreground/background/promote target) | SSD e HDD insieme in un solo pool |
| Lettura preferita dalla copia veloce | md RAID "write-mostly" | Il mirror HDD + SSD va alla velocità dell'SSD |
| Argon2id | RFC 9106, vincitore della Password Hashing Competition | Attacchi a dizionario costosi in memoria |
| Cassaforte: chiave per file (madre + nonce), nomi cifrati, regola dei 'rename' tra chiavi diverse | fscrypt v2 (Linux), APFS (chiavi per file) | Cartelle e singoli file con passphrase propria, anche in un volume non cifrato |
| BLAKE3, XChaCha20 e parità con AVX2 (o SSE2), lavoro dei record su più thread | Progetto BLAKE3 | Throughput che scala con i core |

### Cosa abbiamo scartato e perché

- **Journal (ext4, XFS):** il copy-on-write dà l'atomicità senza scrivere due volte.
- **RAID5/6 in v1:** il write hole e la maturità (Btrfs) richiedono la tecnica di bcachefs (stripe nuove, mai aggiornate in posto). È in roadmap, non improvvisata.
- **Dedup globale con tabella in RAM (ZFS classica):** troppo costosa. Qui è per dataset, nell'albero, verificata byte per byte.

## 4. Architettura

```
 POSIX: percorsi, cartelle, file, link, symlink, xattr, permessi       fs.rs
 Dataset: file system, snapshot, cloni, rollback, chiavi, GC, scrub     fs.rs, send.rs
 B+albero copy-on-write (Merkle), caricamento pigro                     btree.rs
 Puntatori di blocco: DVA x3, birth, BLAKE3, SIV, compressione          ptr.rs
 Pool: allocatore, space map, superblocchi, copie, auto-riparazione     io.rs
 Dispositivi a blocchi da 4 KiB (ATA, RAM, futuri NVMe/SD)              dev.rs
```

### Formato su disco (versione 1)

- **Etichette.** I primi e gli ultimi 16 blocchi di ogni dispositivo sono riservati (quattro sono dell'intestazione della cifratura, §10). Contengono un anello di 8 superblocchi in testa e 8 in coda. Ogni superblocco porta:
  - txg e GUID del pool;
  - l'indice del dispositivo nel pool;
  - il puntatore all'albero meta;
  - per ogni dispositivo: la taglia, la radice della space map e lo stato (tolto, di scorta, in ricostruzione, mappa incompleta, in uscita);
  - un BLAKE3 di sé stesso.
- **Puntatore di blocco (da 95 a 158 byte).**
  - Indirizzi: da 1 a 8 DVA (dispositivo, blocco): le copie di un mirror o le colonne di una stripe; numero di colonne di parità.
  - Dimensioni: blocchi fisici, byte logici, byte memorizzati, prefisso in chiaro.
  - Txg di nascita.
  - Tipo, livello, compressione, cifratura.
  - BLAKE3 dei byte memorizzati e SIV di 24 byte.
- **Nodo foglia.** Il prefisso in chiaro contiene i puntatori ai dati. Segue la parte compressa e cifrata con le chiavi e i valori.
- **Nodo interno.** Contiene chiavi e puntatori ai figli: è tutto in chiaro, ma autenticato dal SIV.
- **Albero meta.** Contiene il record del pool e un record per ogni dataset: radice, origine, txg, proprietà, chiave avvolta.
- **Chiavi del dataset.**

| Tipo | Chiave |
|---|---|
| contatore degli inode | `(0, 1, 0)` |
| inode | `(ino, 10, 0)` |
| voce di cartella | `(dir, 11, hash nome)` |
| estensione | `(ino, 12, record)` |
| attributo esteso | `(ino, 13, hash nome)` |
| cassaforte | `(ino, 14, 0)`: cassaforte, nonce; la radice anche la chiave avvolta. `(0, 14, 0)`: il dataset ne ha |
| contatore di riferimenti | `(0, 20, blocco)` |
| deduplica | `(0, 21, impronta)` |

- **Albero meta, rilocazione.** Chiave `(2^63 | nascita, 3, DVA)`, valore: posizione attuale. Serve a spostare blocchi condivisi con snapshot immutabili senza riscriverli: rimozione e riduzione dei dischi, tiering.
- **Albero meta, rimodellamento.** Chiave `(2^63 | nascita, 4, DVA)`, valore: puntatore completo con indirizzi fisici (stessi byte e stessa impronta, altra disposizione). Ha la precedenza sulla rilocazione. Un kernel più vecchio non lo conosce: legge i vecchi indirizzi e trova `Corrupt`, mai dati sbagliati.
- **Superblocco v2.** Per ogni disco: taglia usata, GUID, radice della space map, classe (veloce/lento), stato (rimosso).

### Transazione

1. Per ogni dataset: i record sporchi vanno nell'albero. Un record diventa un buco, un dato inline, un blocco deduplicato o un blocco nuovo.
2. Si decide la sorte dei blocchi abbandonati:
   - con contatore: si decrementa;
   - nati dopo l'ultimo snapshot: si liberano;
   - altrimenti: restano allo snapshot.
3. Gli alberi si scrivono dal basso verso l'alto. Le radici entrano nell'albero meta, che si scrive a sua volta.
4. La space map si aggiorna in copy-on-write fino al punto fisso.
5. Barriera, superblocco su ogni dispositivo, barriera. Il commit vale solo se almeno un superblocco è persistente.

### Registro dei salvataggi (`src/log.rs`)

Chiudere una transazione per ogni file piccolo costa una decina di scritture e due barriere. `Pool::save` rende sicure le stesse modifiche con **una scrittura in fila e una barriera** per copia (idea del ZIL di ZFS e del log tree di Btrfs).

- **Che cosa ci va.** Ogni albero ricorda le chiavi cambiate dall'ultimo salvataggio. La voce porta il loro valore di adesso (o che non ci sono più), i record non ancora scritti e i blocchi abbandonati. Quindi vale per qualunque operazione sui file, senza un caso per ognuna.
- **Quando non basta.** Volumi, snapshot, dischi, volumi cifrati (al montaggio la chiave non c'è), oltre 2.048 chiavi o 128 KB, registro pieno: `save` chiude una transazione, e chi salva non se ne accorge. Le cassaforti ci passano: la voce contiene i dati già cifrati.
- **Dove sta.** Un tratto da 64 KB a 4 MB per disco, su tanti dischi quante sono le copie del volume meglio protetto (al massimo 3), prima gli SSD. Lo indica la coda del superblocco; sulla mappa dello spazio risulta libero, e lo si tiene da parte in memoria. Un kernel più vecchio non lo vede: perde solo i salvataggi dopo l'ultima transazione.
- **Al montaggio.** Ogni voce porta transazione, numero e impronta concatenata alla voce prima: una a metà o di un altro giro ferma la lettura. Si riapplica e si chiude una transazione; se la corrente manca anche lì, si ricomincia da capo. Se il registro non si riapplica si torna alla transazione da cui parte e il sistema avvisa.
- **`Pool::peek`** apre un disco solo per guardarlo: le scritture, anche quelle per riapplicare il registro, restano in memoria. La usa Dischi per ciò che si collega.
- Il kernel lo vuota dopo 10 secondi di riposo.

### Snapshot: cancellarli, bloccarli, farli da soli

- **Cancellarne uno** libera ciò che teneva solo lui: i blocchi nati dopo lo snapshot prima e assenti da quello dopo. Si leggono solo i nodi cambiati fra i due (20 blocchi invece di 1.522 su 30.000 file, `tests/snapshot.rs`). Il giro completo (`gc`) resta per i volumi tornati indietro a uno snapshot, quelli nati prima di questa funzione e quando i cambiamenti superano 60.000 blocchi.
- **Bloccarli (`Pool::hold`).** Fino alla data scelta uno snapshot non si cancella, e con lui il volume: un programma che cifra o cancella i file non arriva alle copie. La data si può solo allungare. **Limite:** vale l'orologio del computer, e chi ha il disco in mano può sempre cancellarlo intero.
- **Farli da soli (`src/plan.rs`, `Pool::set_plan`).** Quanti tenerne per ora, giorno, settimana e mese: man mano che invecchiano si diradano. Se niente è cambiato non se ne fa un altro uguale. Sotto un ottavo di spazio libero se ne va il più vecchio; quelli bloccati, fatti a mano o con cloni restano. Il kernel li accende da solo sul volume di sistema dei pool da 8 GB in su (24 ore, 7 giorni, 4 settimane); per gli altri volumi, e per il blocco, c'è «Copie automatiche» in Dischi. «Versioni…» di un documento mostra anche quelle rimaste nelle copie (`Pool::versions`), pure nella casa cifrata se è aperta, e le riporta. **Manca:** cercare nelle copie un file cancellato.
- **Ritrovare un file cancellato (`Pool::deleted`, `bring_back`).** Si cerca per nome in tutte le copie, dalla più recente. Si confrontano gli alberi di due copie vicine leggendo solo i nodi diversi: su 20.000 file, meno di 600 blocchi. Un file spostato, o salvato con un file nuovo, non risulta cancellato. Torna al suo posto con data e permessi, coi blocchi che la copia ha già: anche un file di molti GB torna subito e non occupa altro spazio (si riscrive solo se qualche suo blocco è anche di un altro file). I nomi in una cassaforte chiusa non si vedono, e una cassaforte cancellata non torna in chiaro. Si usa dal Cestino della scrivania («File cancellati», `desk/src/apps/files/copie.rs`) e dall'app Server, nella condivisione (solo chi amministra). La scrivania cerca una copia per volta (`Pool::hunt`, `hunt_step`) e intanto non si ferma. **Limiti:** fra due copie con più di 60.000 nodi diversi quella coppia si salta.
- **Dopo un ritorno a uno snapshot** qualche blocco può restare occupato senza motivo (`Pool::may_leak`): lo ritrova la verifica periodica.

### Recupero d'emergenza (`src/rescue.rs`)

- **Quando.** Il montaggio torna già da solo indietro di qualche transazione. Se non basta, `Rescue` tira fuori i file.
- **Come.** Legge soltanto: ciò che si scrive resta in memoria. I rami dell'albero che non si leggono si tolgono, e il loro tratto si riempie dalle ultime 8 transazioni o dagli snapshot. Le impronte dicono sempre che cosa è buono.
- **Ciò che perde il nome** finisce in «Ritrovati». Un file con un pezzo perso esce con zeri al suo posto, e si sa quanti.
- **Anche cifrato.** Dischi, volumi e cassaforti, con le loro password.
- **Da un altro computer:** `cargo run --release -p kintsugi --example recupera -- <cartella> <disco>...` (dischi interi, partizioni o immagini).
- **Misura:** 24 pool con dal 5 al 40% dei blocchi distrutti, senza copie dei dati: 2.522 file interi su 3.600, nessuno falso.
- **Dentro HaikuOS** (`apps/disks/src/relitto.rs`, `kfs::recupera`, `usbvol`). Se il pool di sistema non si monta, i suoi file compaiono in File come il volume «Da recuperare», in sola lettura: si copiano su un altro disco come da una chiavetta. All'avvio si chiede la password di ogni casa chiusa (quella dei dischi si prova da sola). Alla fine della copia si dice quali file hanno perso dei pezzi. Prova: `x86/scripts/test-recupero.sh`.
- **Dalla chiavetta live** (`kfs::recupera_dalla_chiavetta`), quando il sistema non parte proprio o si è rotto il computer: se c'è un pool, «Installa HaikuOS» offre «Recupera i file» (tasto R). Chiede la password dei dischi, se sono cifrati, e quella di ogni casa che non si apre con la stessa. Vale anche per un pool sano e per i dischi esterni Thunderbolt. Finché si copia quei dischi risultano in uso: non ci si può installare sopra per sbaglio (dopo aver copiato si riavvia). Prova: `x86/scripts/test-recupero-live.sh`.
- **Limiti.** Serve almeno un'etichetta, in testa o in coda a un disco; con i dischi cifrati, anche una copia della loro intestazione. L'albero si legge tutto prima di mostrare i file: con milioni di file ci vuole tempo. In File al massimo 100.000 voci (2.000 con poca RAM). Non col sistema a 32 bit.

### Memoria veloce su SSD (`src/scia.rs`)

Per un pool di dischi rotanti: un SSD tiene una **copia in più** di ciò che si legge spesso. Nel tiering l'SSD ha l'unica copia dei dati che ci stanno sopra; qui il pool non ci conta mai, quindi se l'SSD si rompe o si stacca non si perde niente.

- **Dove sta.** È un disco di scorta con un segno in più nel superblocco: etichette, cifratura dei dischi e assenza funzionano già. Un sistema più vecchio lo vede come una scorta vuota.
- **Sul disco.** Un anello di tratti da 1 MB scritti in fila, che consuma poco l'SSD: una testa con le impronte, poi i blocchi compressi e cifrati come nel pool.
- **Niente di vecchio o rovinato.** La chiave è l'impronta del blocco, ricontrollata a ogni lettura: riscrivere un file ne fa un'altra. Nessuna barriera, niente da chiudere bene: dopo un riavvio si rileggono le teste, un po' per volta.
- **Che cosa entra.** Ciò che si chiede due volte; i nodi degli alberi alla prima. Un file lungo letto in fila no: un disco rotante lo dà già in fretta. Quando l'anello ripassa su un tratto, ciò che è servito resta.
- **Se il disco lento perde un blocco** e la memoria veloce ne ha ancora la copia, la verifica lo ripara da lì.
- **Memoria:** 8 byte per blocco, al massimo 64 MB; con poca RAM è spenta.
- **Misura** con dischi simulati, 60 file da 100 KB: 1.500 blocchi letti dal disco lento le prime due volte, 0 dalla terza. Con 4 MB usati sempre, un film da 60 MB e altri 70 MB di file letti in mezzo: ancora 0.
- **Limiti.** Solo in lettura, un SSD per pool, un indice fino a circa 400 GB di SSD (oltre, i posti si dividono). Non ancora provata su un SSD vero.

### Memoria dei dati letti (`src/cache.rs`)

- **Record.** I record letti restano in memoria, aperti e verificati, fino a un tetto (`Pool::set_cache`; nel kernel 24 MB, niente con poca RAM). La politica è S3-FIFO: chi si legge una volta sola esce presto, quindi copiare un file enorme non butta via ciò che si usa spesso. La chiave è l'impronta del blocco: riscriverlo ne dà un'altra, non c'è niente da invalidare. Chiudere un volume cifrato svuota tutto; i record di una cassaforte restano cifrati anche in memoria.
- **Lettura anticipata.** Chi legge un file in fila fa crescere la finestra da 2 a 32 record (2 MB). I blocchi vicini sullo stesso disco si leggono con un comando solo, fino a 1 MB. Un file di 16 MB letto a pezzi di 4 KB: da 65.542 blocchi in 4.096 comandi a 4.102 in 26 (`tests/cache.rs`).
- **Tutto insieme (`BlockDevice::read_many`, `write_many`).** I tratti da leggere partono in un gruppo per disco. Le scritture di una transazione aspettano in memoria (`Io::settle`, 4 MB al massimo, 128 KB con poca RAM), si uniscono quando sono in fila e partono insieme, sempre prima della barriera; NVMe e SATA le tengono in volo fino alla loro profondità di coda.
  - Un disco che muore a metà del gruppo: ciò che stava solo lì si scrive su un altro (`Io::rescue`). I blocchi con copie o parità restano senza il pezzo di quel disco fino alla ricostruzione, come tutti quelli già scritti. Se il disco è l'unico, il salvataggio fallisce e i dati restano in memoria. `tests/insieme.rs` lo prova in ogni punto.
  - L'albero del pool, con più dischi, si scrive ancora un nodo alla volta: è lui a dire dove sono i blocchi spostati.
- **Nodi degli alberi.** Restavano tutti in memoria. Ora hanno un tetto (24 MB nel kernel): escono quelli puliti e non usati di recente; quelli modificati aspettano la transazione.

## 5. Funzioni e stato

| Funzione | Stato | Test |
|---|---|---|
| Cartelle, file, hard link, symlink, rename atomico (anche sostituendo la destinazione), xattr, chmod, file sparsi, troncamento | Fatto | `tests/fs.rs` |
| Persistenza e rimontaggio | Fatto | tutti |
| Snapshot istantanei, cloni scrivibili, rollback, distruzione con GC | Fatto | `snapshots_clones_rollback_gc`, `tests/model.rs` |
| Reflink (`clone_file`) | Fatto | `reflink_and_dedup` |
| Deduplica in linea verificata byte per byte | Fatto | `reflink_and_dedup` |
| Compressione LZ (record e nodi) | Fatto | `compression_saves_space` |
| Cifratura per dataset (nomi, attributi e contenuti), cambio passphrase senza riscrivere i dati | Fatto | `encryption`: nessun testo in chiaro sul disco |
| Mirror 1-3 copie su dischi di taglie diverse, montaggio degradato | Fatto | `mixed_sizes_failed_disk_degraded_and_resilver` |
| Auto-riparazione in lettura e scrub | Fatto | `bitrot_on_mirror_is_healed` |
| Sostituzione del disco con ricostruzione (resilver) | Fatto | come sopra |
| Disco di scorta che entra al posto di quello rotto | Fatto | `a_spare_takes_the_place_of_a_dead_disk`, `power_loss_while_a_spare_goes_in` |
| Togliere un disco che manca senza metterne uno nuovo (`remove_missing`) | Fatto | `a_missing_disk_can_go_without_a_new_one`, `a_missing_disk_with_the_only_copy_stays` |
| Uscita di un disco a passi (`start_remove`), ripresa dopo un riavvio, con ripensamento (`cancel_remove`) | Fatto | `a_disk_leaves_in_steps_while_the_pool_is_used`, `a_leaving_disk_can_stay`, `power_loss_while_a_disk_leaves` |
| Verifica e ricostruzione a passi (`start_pass`, `pass_step`), alberi compresi, con il pool in uso; la ricostruzione riparte dopo un riavvio | Fatto | `random_ops_raid_tiering_resize`, `trees_are_read_in_steps_while_files_change`, `a_map_is_rebuilt_in_steps` |
| Sostituzione di un disco che manca: ricostruzione, copie finite sullo stesso disco separate di nuovo, spazio in più del disco nuovo usato subito | Fatto | `replacing_a_missing_disk_restores_full_redundancy`, `x86/scripts/test-kfs-sostituisci.sh` |
| Cambio di protezione di un volume esistente (copie o parità), file e snapshot già scritti compresi | Fatto | `protection_of_an_existing_volume_can_change`, `changing_protection_without_space_keeps_the_data` |
| Cambio di protezione a passi (`start_protection`), ripresa dopo un riavvio, con ripensamento; il volume dichiara sempre e solo ciò che regge davvero | Fatto | `protection_changes_in_steps_and_never_lies`, `protection_can_change_its_mind`, `power_loss_while_protection_changes` |
| Recupero da un disco che cede: dopo la sostituzione il vecchio si legge ancora, solo per i blocchi che non stanno altrove, anche dopo un riavvio | Fatto | `a_replaced_disk_still_gives_what_it_can`, `a_dead_replaced_disk_is_dropped` |
| Disco che si rompe a sistema acceso: il pool continua a leggere e salvare senza di lui | Fatto | `a_disk_that_dies_while_running_does_not_stop_the_pool`, `a_disk_can_die_at_any_write` (il disco muore a ogni scrittura possibile) |
| Disco che torna dopo un guasto passeggero (cavo): mappa rifatta, blocchi e copie rimessi in pari | Fatto | `a_disk_that_comes_back_is_caught_up` |
| Limite e spazio garantito per volume (`set_limits`), uso contato blocco per blocco | Fatto | `a_volume_stops_at_its_limit`, `a_volume_keeps_its_guaranteed_space` |
| Pool pieno: ciò che non ci sta si rifiuta prima di accettarlo, e cancellare funziona sempre | Fatto | `a_full_pool_still_deletes`, `random_ops_on_a_full_pool` |
| Nomi che non distinguono maiuscole né accenti composti o staccati, per volume, anche su uno già pieno (`set_nocase`, in Dischi «Ignora le maiuscole») | Fatto | `names_that_ignore_case`, `a_volume_starts_and_stops_ignoring_case`, `random_names_that_ignore_case`, `tests/fold.rs` |
| Volume di sistema sigillato: impronta di tutto il contenuto uguale su ogni computer, firmata una volta nella release; si legge soltanto, e solo se la firma è buona (`seal_volume`, `check_seal`) | Fatto | `kintsugi/tests/seal.rs` (1500 volumi contraffatti), `volume_sigillato_dallo_slot`, `x86/scripts/test-sigillo.sh` |
| Deframmentazione dei dischi rigidi in sottofondo, senza duplicare i dati degli snapshot (`defrag_step`) | Fatto | `kintsugi/tests/defrag.rs`, stress casuale in `storage.rs` |
| Regole di accesso (ACL, diritti di NFSv4) su file e cartelle, ereditate da ciò che c'è, che nasce e che arriva | Fatto | `access_rules_inherit_and_persist`, `random_access_rules_follow_the_folders`, in rete `x86/scripts/test-nas.sh` |
| Aggiunta di un disco a caldo | Fatto | `add_device_online` |
| Atomicità dopo un crash in qualunque punto | Fatto | `crash_anywhere_is_atomic`: 1800 immagini di crash in release, tutte coerenti |
| Riavvolgimento automatico alla transazione precedente | Fatto | `rewind_to_previous_transaction` |
| Recupero d'emergenza da un pool che non si monta più, senza scrivere sui dischi | Fatto | `tests/recupero.rs`, `examples/recupera.rs` |
| Rilevamento delle scritture mal indirizzate | Fatto | `misdirected_write_detected` |
| Verifica completa in linea (fsck) | Fatto | dopo ogni test |
| Invio e ricezione, completo e incrementale, autenticato | Fatto | `send_receive_incremental` |
| Primitive (BLAKE3 portabile e SSE2, XChaCha20, BLAKE2b, Argon2id) | Fatto | vettori dell'implementazione ufficiale BLAKE3, di libsodium, di phc-winner-argon2 e di RFC 9106 |
| RAID a stripe Reed-Solomon (parità 1, 2, 3) senza write hole, su dischi di taglie diverse | Fatto | `raid5_raid6_survive_failures_and_bitrot`, `raid_replace_failed_disk`, `reed_solomon_math` |
| Ricostruzione combinatoria: la colonna che mente si trova con l'impronta e si ripara | Fatto | come sopra |
| Rimozione di un disco a caldo (anche con snapshot) | Fatto | `remove_device_online_with_snapshots` |
| Rimozione da un RAID largo quanto il pool (stripe ristrette) | Fatto | `remove_device_from_a_raid_as_wide_as_the_pool`, `raid5_on_three_disks_shrinks_to_two` |
| Riduzione e ingrandimento di un disco a caldo | Fatto | `shrink_and_grow_device_online`, `failed_shrink_then_grow_keeps_data` |
| Con tre SSD o più uno si consuma prima degli altri, apposta: sta un quarto più pieno (`Io::worn`); lo spazio utile non cambia | Fatto | `ssds_do_not_wear_out_together` |
| Compattazione dello spazio libero a passi, con il pool in uso: le zone da 1 MB che costano meno si vuotano, e i loro blocchi vanno nei buchi più stretti che bastano; snapshot e copie istantanee restano condivisi | Fatto | `kintsugi/tests/compact.rs` |
| Tiering SSD/HDD: metadati e file piccoli sul veloce, cache di scrittura, discesa dei dati freddi e salita di quelli caldi | Fatto | `tiering_ssd_hdd` |
| Memoria veloce su SSD: una copia in più di ciò che si legge spesso, che si può perdere (`add_scia`) | Fatto | `tests/scia.rs` |
| Mirror HDD + SSD con letture dall'SSD | Fatto | `mirror_hdd_with_two_ssds_reads_from_ssd` |
| TRIM automatico (dopo la quarantena) e manuale | Fatto | `trim_frees_blocks_on_ssd` |
| Passphrase con Argon2id (parametri salvati per dataset) | Fatto | `encryption` |
| Cassaforti: cartelle e file cifrati con passphrase propria, contenuti e nomi, chiave per file, backup cifrato | Fatto | `tests/vault.rs` |
| Lavoro parallelo: trasformazione dei record al commit, verifica e decodifica in lettura | Fatto | `tests/model.rs` con 4 thread |
| Crash durante RAID, tiering e resize su più dischi | Fatto | `crash_during_raid_tiering_and_resize` |
| Avvio nel kernel x86-64 (ATA slave, QEMU) | Fatto | `x86/scripts/test-qemu.sh`: contatore di avvii persistente |

Test a modello:

- `tests/model.rs`: 30.000 operazioni casuali (scrittura, sovrascrittura parziale, troncamento, cancellazione, rename tra cartelle, reflink, snapshot, distruzione, rimontaggio) con 4 thread, confrontate con una mappa in memoria.
- `random_ops_raid_tiering_resize`: 2 SSD e 3 HDD di taglie diverse, un dataset RAID6 e uno mirror; scritture e cancellazioni miste a tiering, resize, rimozione di un disco, scrub, TRIM e rimontaggi. Provato con 8 semi fino a 15.000 passi; alla fine muoiono un SSD e un HDD insieme e tutto resta leggibile.

La verifica completa riporta sempre 0 blocchi persi e 0 errori.

### Bug trovati dai test (e corretti)

- **L'ultima transazione poteva non leggersi dopo la copia di un file.** La copia scrive l'albero prima che la transazione si chiuda. Se poi la radice nuova cadeva sullo stesso posto di quella appena scritta, il pool confrontava solo indirizzo e nascita e teneva l'impronta vecchia: al montaggio si tornava alla transazione prima. Ora si confronta tutto il puntatore. Test: `a_root_rewritten_in_place_is_the_new_one`.
- **Scrivere zero byte oltre la fine allungava il file.** Ora non fa niente, come vuole POSIX.
- **Chiave di rilocazione.** Era solo l'indirizzo originale: un blocco nuovo nello stesso posto veniva rediretto. Ora è indirizzo + nascita. L'albero di Merkle l'aveva rilevato (`Corrupt`), mai restituendo dati sbagliati.
- **TRIM dopo la ricostruzione della space map.** Poteva cancellare un blocco riallocato. Ora il TRIM tocca solo blocchi ancora liberi e la ricostruzione svuota la quarantena del disco.
- **Montaggio multi-disco dopo un crash.** Un disco senza il superblocco dell'ultima transazione era trattato come mancante. Ora un disco si riconosce dal suo superblocco più recente.
- **Perdita di dati con blocchi condivisi e spostati.** I contatori dei blocchi condivisi (deduplica, reflink) usavano solo l'indirizzo. Un blocco condiviso spostato (rimozione, riduzione, tiering) libera il suo vecchio posto; se lì nasceva un file nuovo, cancellarlo poteva distruggere il blocco dell'altro, e verifica e rimozione saltavano uno dei due. Ora un blocco si riconosce da **indirizzo + nascita** ovunque (`BlockPtr::key`, test `shared_blocks_survive_reuse_of_their_old_address`). I contatori scritti dalle versioni precedenti si leggono ancora.
- **Copie sullo stesso disco dopo una sostituzione.** Con un disco mancante, un volume a due copie le scriveva entrambe su quello rimasto e nessuno le separava più: sembrava protetto e non lo era. Ora la sostituzione e l'aggiunta di un disco le separano (`respread`).
- **Un disco rotto a sistema acceso bloccava tutti i salvataggi.** La sua mappa dello spazio non si scriveva e la transazione falliva per tutto il pool, anche con uno specchio. Ora due scritture fallite di fila, o una barriera fallita, mettono il disco fuori e gli altri vanno avanti; l'ultimo disco non si butta mai fuori. Se nella transazione c'erano blocchi solo su quel disco (volumi senza protezione), `sync` lo dice con un errore: mai un salvataggio perso dato per buono.
- **Verifica che contava riparazioni mai fatte.** I blocchi di un disco assente risultavano «riparati». Ora il rapporto distingue `repaired` da `weak` (copie che mancano finché non si sostituisce il disco).
- **Blocchi riusati con una mappa incompleta.** Con un disco assente per un po' e una space map rovinata, i blocchi dei volumi non leggibili in quel momento risultavano liberi e si potevano sovrascrivere. Ora il disco resta segnato e lì non si alloca finché tutto non torna leggibile (`an_incomplete_map_never_reuses_blocks_that_may_come_back`).
- **Ricostruzione interrotta e dimenticata.** Dopo uno spegnimento a metà sostituzione, le copie mancanti non si rifacevano. Ora lo stato è nel superblocco e il lavoro ricomincia al montaggio.
- **Posti finiti.** Ogni disco tolto occupava per sempre uno dei 16 posti del pool. Ora il posto si riusa (`slots_of_removed_disks_are_reused`).
- **Commit senza superblocco persistente.** Prima era considerato riuscito.
- **Parità mai ricontrollata nello scrub.** Ora la stripe si ricostruisce in forma canonica e ogni colonna diversa si riscrive.
- **Un dataset senza ridondanza bloccava tutto il pool.** Il montaggio pretendeva leggibile la radice di ogni dataset. Così, con due dischi mancanti su quattro, il dataset "root" a copia singola rendeva illeggibile anche un dataset RAID6 intatto; peggio, il pool tornava a una transazione vecchia in cui quella radice si leggeva ancora, perdendo le scritture successive. Ora, se mancano dischi, si monta l'ultima transazione e i dataset illeggibili finiscono in `Pool::damaged()` (rispondono `Corrupt`; il kernel li elenca nel registro). Senza dischi mancanti resta il ritorno indietro per le transazioni interrotte. Le space map ricostruite in questo stato possono non conoscere i blocchi dei dataset danneggiati: su quei dischi non si scrive per tutto il montaggio. Gc e rimozione dei dischi si rifiutano finché ci sono dataset danneggiati. Test: `raid6_survives_two_missing_disks_even_if_another_dataset_does_not`.

## 6. Prestazioni misurate

Host Xeon a 2,3 GHz con 4 core, disco in RAM, sei dischi da 512 MB (`cargo run --release -p kintsugi --features std --example bench`):

| Configurazione | 1 thread: scrittura / lettura | 4 thread: scrittura / lettura | File piccoli creati |
|---|---|---|---|
| Semplice | 585 / 811 MB/s | 1071 / 1145 MB/s | 217.000/s |
| Compresso | 384 / 746 MB/s | 907 / 1031 MB/s | 210.000/s |
| Cifrato + compresso | 347 / 493 MB/s | 767 / 896 MB/s | 179.000/s |
| Mirror 2 copie | 412 / 773 MB/s | 540 / 1109 MB/s | 205.000/s |
| RAID6 (4+2) | 546 / 856 MB/s | 645 / 999 MB/s | 211.000/s |

Migliore di due esecuzioni; tra l'una e l'altra i valori ballano anche del 20-30% (macchina virtuale condivisa).

Le primitive da sole, su un core (stesso esempio, record da 64 KB):

| | Via di base (SSE2 o portabile) | AVX2 |
|---|---|---|
| BLAKE3 | 1,0-1,4 GB/s | 2,5-3,0 GB/s |
| BLAKE3 a pezzi di 4 KB | 0,5-0,6 GB/s | 1,1-1,5 GB/s |
| XChaCha20 | 0,4 GB/s | 2,3-2,6 GB/s |
| Doppia parità (4+2) | 1,1-1,3 GB/s | 10-15 GB/s |

- **Scelta all'avvio** (`kintsugi/src/simd.rs`): AVX2 si usa se la CPU l'ha e il sistema l'ha acceso; altrimenti resta la via di base. I byte sono identici, quindi un disco passa da un PC all'altro. La riga del pool nel registro d'avvio dice quale è in uso.
- **LZ**: dopo molte ricerche a vuoto il passo si allunga e le copie si confrontano otto byte alla volta. Formato invariato; su sorgenti, documenti e programmi comprime un po' meglio di prima (0,4-1,2 punti) ed è più veloce del 10-35%. Lo scioglimento copia i pezzi corti a blocchi di 8 e 16 byte (`hop`): stessi byte, circa metà del tempo.
- Argon2id predefinito (19 MiB, 2 passate): 30-40 ms per tentativo.
- Sono costi della CPU, non del disco. Restano sequenziali: allocazione, parità, inserimento nell'albero, copia nel disco in RAM.

Margini noti:

- copie in memoria: un record che non si comprime si scrive e si legge senza copie in più (su un core la lettura non compressa guadagna circa un terzo, la scrittura un po' meno); ne resta una verso chi legge e una da chi scrive;
- AVX-512, che il kernel oggi non accende.

Nel kernel in QEMU (ATA PIO, un settore per comando): montaggio, scrittura, commit e scrub in circa 100 ms. Il kernel usa l'esecutore sequenziale finché non avvia gli altri core. Con AHCI o NVMe a DMA il tempo dipenderà dal disco: **da misurare** su hardware reale.

## 6b. Confronto con Synology (DSM, Btrfs + SHR)

Dati di Synology dalle pagine [Btrfs](https://www.synology.com/en-us/dsm/Btrfs), [specifiche di DSM 7.4](https://www.synology.com/en-us/dsm/7.4/software_spec/storage_management) e [tecnologie](https://www.synology.com/en-us/dsm/feature/storage_technology), lette il 23/12/2026. «?»: le pagine non lo dicono.

| | Synology | Kintsugi |
|---|---|---|
| Dati guasti riparati da soli | con l'opzione dei checksum accesa e un RAID ridondante | sempre controllati; riparati se c'è una seconda copia o la parità |
| Dischi di taglie diverse | sì (SHR), protezione uguale per tutto il gruppo | sì, protezione scelta per volume e cambiabile dopo |
| Tre dischi rotti insieme | no (SHR-2: due) | sì, con la tripla parità |
| Snapshot programmati e diradati | sì, ogni 5 minuti al minimo | sì, ogni ora al minimo |
| Snapshot bloccati a tempo | ? | sì |
| Deduplica | sui volumi di soli SSD; sui dischi rigidi per cartella | per volume, su qualunque disco |
| Cache SSD | sì, circa 400 KB di RAM per GB di cache; in scrittura vuole due SSD | in lettura: circa 170 KB di RAM per GB, dura fra un riavvio e l'altro, con un SSD solo che si può perdere; oppure tiering, con metadati, file piccoli e scritture sull'SSD |
| Cifratura | per volume e per cartella | di tutti i dischi, sul posto e reversibile; per volume, cartella e file |
| Limiti | per cartella condivisa | per volume (con spazio garantito), per cartella, anche annidate, e per utente |
| Usura diversa fra SSD (RAID F1) | sì | sì, da tre SSD in su: il più consumato (lo dice lui, SMART) riceve più scritture; con parità larga quanto il pool la differenza è solo sui record piccoli |
| Provato per anni su macchine vere | sì | **no**: solo prove automatiche e macchine virtuali |

## 7. Supporti diversi

- **SD, eMMC, chiavette:**
  - non si sovrascrive mai in posto;
  - si scrive in avanti;
  - la space map tocca pochi blocchi per commit.

  Non c'è un FTL nostro: lo fa il controller della scheda.
- **SSD NVMe/SATA:** stesse proprietà, più il TRIM automatico dei blocchi liberati appena escono dalla quarantena (`set_autotrim`), e `trim()` manuale come `fstrim`.
  - Da fare: indicazioni di posizionamento FDP o "stream" per separare metadati e dati.
- **HDD:** il copy-on-write frammenta i file riscritti a caso. Rimedi:
  - record da 64 KiB;
  - allocazione in avanti;
  - deframmentazione in sottofondo (`src/defrag.rs`), solo sui dischi rigidi:
    - guarda 4 MB di file per volta e, dove su un disco i pezzi sono più di due, li mette in fila;
    - i blocchi si spostano, non si riscrivono: snapshot e copie istantanee restano condivisi (btrfs li duplica);
    - il kernel la fa dopo 30 s di riposo, un passo ogni mezzo secondo, un giro a ogni avvio e poi ogni 7 giorni;
    - si ferma con meno del 10% libero, salta i volumi con deduplica (un blocco starebbe in più file) e quelli chiusi;
    - **limite:** la tabella degli spostamenti sta in memoria, quindi al massimo 200.000 blocchi spostati per pool (circa 12 GB di file). Le voci si liberano quando i file cambiano o si cancellano;
    - misura con disco simulato, file da 16 MB riscritto a caso: da 257 a 3 salti su un disco, da 258 a 6 con due copie, da 442 a 5 con RAID5 su tre.
- **HDD e SSD insieme (tiering, come bcachefs):**
  - La classe di un disco si deduce da sola (rotazionale = lento) o si imposta con `set_tier`.
  - Metadati e file fino a 32 KiB vanno sempre sull'SSD.
  - I dati grandi usano l'SSD come cache di scrittura finché è sotto l'85%.
  - `maintain()`, da chiamare in background, porta i dati freddi sull'HDD fino al 70% e riporta sull'SSD quelli letti spesso.
  - Con le copie, le letture usano prima la copia sull'SSD: l'HDD fa da ridondanza ("write-mostly").
  - Il "pareggio": un HDD e due SSD che insieme lo pareggiano, con 2 copie. Si usa tutto lo spazio, si legge dagli SSD e si sopravvive alla morte dell'HDD (`mirror_hdd_with_two_ssds_reads_from_ssd`).
- **RAID su dischi diversi:**
  - Ogni stripe ha `k` colonne di dati e `m` di parità (1, 2 o 3), ognuna allocata sul disco con più spazio.
  - Le taglie non devono essere uguali.
  - I blocchi piccoli usano stripe più strette (`k` = blocchi del record), senza spreco.
- **Ridimensionare e togliere dischi a caldo:**
  - `resize_device` riduce o ingrandisce l'area usata di un disco: dopo un cambio di partizione si chiama e basta.
  - `remove_device` svuota un disco e lo restituisce.
  - Gli snapshot non vengono riscritti: i blocchi passano dalla tabella di rilocazione.

## 8. Roadmap

Fatti in questa fase:

- tiering SSD/HDD;
- TRIM;
- RAID Reed-Solomon senza write hole;
- rimozione e ridimensionamento dei dischi;
- Argon2id;
- parallelismo con BLAKE3 SIMD.

Prossimi, ordinati per beneficio diviso costo:

1. **Integrazione nel sistema** (in corso):
   - fatto: Kintsugi è il file system di sistema del kernel x86-64 (`x86/kernel/src/kfs.rs`). Monta tutti i dischi registrati come un pool unico e lo crea solo su dischi vuoti: un disco con dati sconosciuti non viene mai formattato (provato in QEMU con un disco casuale, rimasto identico). Impostazioni in `/sistema/impostazioni`, documenti della scrivania in `/documenti` (importati da HAIKUFS1 al primo avvio);
   - fatto: dischi NVMe e AHCI (registro `blkdev`, #402) collegati tramite l'adattatore `BlkDisk` (`haiku_blk::Block` → `kintsugi::BlockDevice`, TRIM se dichiarato, classe SSD/HDD da IDENTIFY). Il pool di sistema si trova anche **dentro una partizione GPT** di tipo Kintsugi (`kintsugi::part`, lettore GPT `no_std` con CRC e copia di riserva). Regole all'avvio: si montano i pool trovati; se non ce ne sono, se ne crea uno su **un solo** dispositivo vuoto (partizione Kintsugi vuota o disco intero vuoto); dischi con dati sconosciuti non si toccano mai. Provato in QEMU con NVMe, AHCI con GPT creata da `sgdisk` (tabella intatta dopo) e disco SATA casuale (md5 invariato);
   - tabella GPT con partizioni Kintsugi;
   - fatto: dall'app Dischi (vista Pool) si aggiungono e tolgono dischi al pool di sistema montato, a caldo, e si fa verifica più TRIM (`kfs::add_disk`, `kfs::remove_disk`, `kfs::check`); `part::slot` dà il posto di un disco nel pool dal suo superblocco. Provato in QEMU, anche col riavvio;
   - fatto: un disco che manca all'avvio si segnala nel registro e si sostituisce da Dischi (`kfs::replace_disk`); da lì si cambia anche la protezione di un volume (`kfs::protect`). Provato in QEMU con `x86/scripts/test-kfs-sostituisci.sh`: specchio con un disco solo, sostituzione col mouse, riavvio col solo disco nuovo senza blocchi persi;
   - fatto: un disco che si rompe a sistema acceso esce dal pool, si segnala con un avviso sulla scrivania e si sostituisce da Dischi senza riavviare (stesso script, avvii 3 e 4). Salute SMART letta ogni ora, con avviso quando peggiora (`kfs::watch_health`);
   - fatto: disco di scorta (`kfs::add_spare`): se un disco si rompe, all'avvio o a sistema acceso, la scorta prende il suo posto da sola e i dati si ricostruiscono (stesso script, avvii 5 e 6);
   - fatto: verifica e ricostruzione vanno avanti in sottofondo, dal ciclo della scrivania: circa 4 ms per volta mentre si lavora, 40 ms a sistema fermo. Dopo l'avvio si controllano solo gli alberi dei metadati, anche loro in sottofondo: il tempo di avvio non cresce con i file (`Pool::start_trees`);
   - fatto: un vecchio disco del pool che ricompare si riconosce dal GUID e non si scambia più per un membro;
   - fatto: un disco che manca si toglie anche senza metterne uno nuovo (`kfs::remove_disk`): i dati si ricostruiscono sui dischi rimasti. Se qualche file era solo lì si rifiuta (stesso script, avvii 6 e 7);
   - fatto: un disco sostituito resta riservato e si legge finché la ricostruzione non finisce, poi torna libero (`Pool::retired`; stesso script, avvii 13 e 14: volume senza copie, disco che non scrive più, nessun blocco perso);
   - fatto: la protezione di un volume cambia in sottofondo, riprende dopo un riavvio e finché dura se ne può scegliere un'altra (`kfs::protect`; stesso script, avvii 10-12);
   - fatto: un disco, sano o mancante, esce dal pool in sottofondo e l'uscita riprende dopo un riavvio; finché dura si può tenere (`kfs::keep_disk`). Stesso script, avvii 8 e 9;
   - VFS della scrivania, con file manager, terminale e impostazioni sul file system vero;
   - fatto: manutenzione periodica (`kfs::housekeeping`, dal ciclo della scrivania, solo a sistema fermo): tiering (`start_maintain`) ogni minuto dopo 10 s senza input, al massimo 64 MB per giro e a passi; compattazione dello spazio libero (`start_compact`), se serve, ogni 10 minuti; verifica completa più TRIM ogni 7 giorni dopo 2 minuti di riposo, data in `/sistema/ultima-verifica` (scritta solo se nessun blocco è perso). Provato in QEMU: verifica in 29 ms al primo avvio, non ripetuta al successivo;
   - spostare la manutenzione in un servizio sui core secondari (vedi punto 2).
2. **Parallelismo nel kernel**:
   - fatto: esecutore sui core secondari liberi (`smp::FsExec`), per compressione, cifratura, impronte e verifica dei record. I core con un lavoro fisso (rete, app) si saltano; il numero di core è limitato dall'heap libero. Misura in QEMU senza KVM, 4 MB su disco IDE, da 1 a 4 core: scrittura da 999 a 718 ms, lettura da 838 a 613 ms. Il resto è I/O del disco, ancora sequenziale. Si ripete con `x86/scripts/test-kfs-par.sh`;
   - fatto: AVX2 per impronte, cifratura e parità, se la CPU lo ha (paragrafo 6);
   - fatto: chiusura della transazione in parallelo (`btree::commit_all`). I nodi modificati di tutti i volumi si comprimono, cifrano e firmano insieme, un livello per volta; i posti sul disco si assegnano in fila. 16.000 file piccoli su 4 core: da circa 57 a 35-45 ms, disco in RAM (`cargo run --release -p kintsugi --example commit`). Nel kernel in QEMU il guadagno non si misura (`test-kfs-par.sh`: 400 file piccoli, 55-88 ms in ogni caso): lì il tempo è del disco emulato. Quanti nodi preparare insieme dipende dall'heap libero (`Executor::batch`), perché con meno di 288 MB di RAM il kernel ne ha solo 2 MB. In quel caso anche i record si comprimono con LZ (128 KB di appoggio) invece che con Zstd (circa 1,3 MB): `kfs::set_zstd`, `tests/poca_memoria.rs`.
3. fatto: **stripe ristrette** alla rimozione di un disco. Se una colonna non trova un disco libero (stripe larga quanto il pool), il blocco si riscrive con la disposizione che i dischi rimasti permettono: RAID6 2 + 2 su 4 dischi diventa 1 + 2, RAID5 2 + 1 diventa 1 + 1; con troppo pochi dischi diventa un mirror con la stessa tolleranza. Il nuovo puntatore va nella tabella di rimodellamento, così i genitori (e le snapshot) restano intatti. Lo stress test ora pretende che la rimozione riesca sempre.
4. fatto: quote e spazio garantito per volume; regole di accesso (ACL); nomi senza maiuscole per volume; volume di sistema sigillato.
5. **FDP/stream e ZNS** (allocazione per zone con append).
6. **Bε-tree** (buffer nei nodi interni, BetrFS) per carichi con milioni di piccole scritture casuali.
7. fatto: **deframmentazione in sottofondo** per i dischi rigidi (paragrafo 7).

## 9. Limiti attuali, dichiarati

- **Dischi ostili (`tests/ostile.rs`):**
  - le impronte fermano i danni a caso, non un disco preparato apposta con le impronte rifatte. La prova altera nodi, superblocchi e flussi di replica prima che si firmino (`src/guasti.rs`, compilato solo per le prove), poi monta e usa il disco: niente panico, giri senza fine o richieste di memoria oltre un limite;
  - parte da sola su GitHub a ogni modifica di `kintsugi/`, e di notte con 20.000 dischi per prova e un seme nuovo (`.github/workflows/kintsugi.yml`);
  - **limite:** il contenuto di un disco così resta falso. Un volume firmato (`seal`) o cifrato è l'unico di cui fidarsi.
- **Volumi sigillati (`src/seal.rs`):**
  - la radice Merkle del pool non si può firmare una volta per tutti: contiene le posizioni dei blocchi, diverse su ogni disco. Il sigillo è quindi un elenco a parte: nome, tipo, permessi, regole, attributi e taglia di ogni voce, e un'impronta BLAKE3 per ogni record da 64 KB. Dipende solo dal contenuto. Le date non sono coperte;
  - all'apertura si controllano la firma e l'elenco contro l'albero. I contenuti si controllano a ogni lettura (come fs-verity e l'SSV di APFS), quindi l'avvio non rilegge tutto. Finché il controllo non riesce il volume non si legge;
  - chi ha il disco in mano può rifare tutte le impronte del pool ma non la firma: può solo far sparire il volume o renderlo illeggibile;
  - il kernel copia nel volume `System` i file dello slot avviato (`/Kernel`, `/Firmware`), a pezzi e a sistema fermo, dopo un avvio sano. La copia nuova prende il posto della vecchia in una sola transazione (`replace_fs`). Se il sigillo non torna avvisa e la rifà;
  - la firma (`boot/system.sig`) la fa `x86/scripts/mkseal.sh` con la chiave degli aggiornamenti. Un sistema compilato in casa, senza chiave, non ha il volume;
  - volumi cifrati e cartelle protette non si sigillano;
  - **limite:** il sistema si avvia ancora dallo slot FAT, che controlla GRUB (docs/secure-boot.md). Il volume è una copia verificata, non ancora ciò che si esegue.
- **Nomi senza maiuscole (`src/fold.rs`):**
  - la chiave di un nome nella cartella viene dalla sua forma ripiegata (confronto canonico senza maiuscole di Unicode), quindi una ricerca costa quanto prima. Il nome resta scritto come l'ha dato chi l'ha creato, e rinominare «foto» in «Foto» funziona;
  - le tabelle sono quelle di Unicode 15.1 e fanno parte del formato su disco: non si rigenerano con un'altra versione. Un carattere nato dopo vale solo sé stesso;
  - il cambio su un volume già pieno riscrive le cartelle in una sola transazione. Se due nomi si scontrano dice quali e non cambia niente. Le cartelle protette devono essere aperte. Gli snapshot tengono la regola che avevano;
  - un kernel nato prima di questa funzione non la riconosce: su quel volume non troverebbe i file coi nomi giusti. L'invio (`send`) da un volume così usa un'altra firma, che un ricevente vecchio rifiuta.
- **Regole di accesso (`src/acl.rs`):** una lista ordinata di «consenti» e «nega» per utente, gruppo o tutti; per ogni diritto vale la prima regola che corrisponde, e le proprie vengono prima delle ereditate. Stanno in una voce a parte dell'albero, e un bit nell'inode dice se ci sono: chi non le usa non paga letture in più.
  - Oggi le applica solo l'accesso in rete (`Gate`: WebDAV e SFTP), dove possono solo restringere ciò che la condivisione concede. Sulla scrivania le app girano senza un utente finché manca ring 3 (docs/users.md).
  - Cambiare le regole di una cartella riscrive quelle di tutto ciò che contiene. Si parte dall'alto: se ci si ferma a metà la cartella è già protetta, ma sotto restano regole vecchie finché non si ripete.
  - Non ci sono le voci «proprietario» e «gruppo del file» di NFSv4, né i segni «solo file» o «un livello solo». Un file con più nomi (hard link) in cartelle diverse tiene le regole dell'ultima che le ha cambiate.
  - Le regole restringono chi passa dal sistema: non cifrano. Chi porta via il disco legge tutto ciò che non sta in un volume o in una cassaforte cifrati, se il pool è in chiaro.
- **Limiti di cartelle e utenti (`Pool::set_dir_limit`, `set_user_limit`):**
  - contano i byte dei file come li vede chi li usa: compressione, copie condivise (`clone_file`) e buchi non fanno sconti;
  - ogni file sa sotto quale cartella col limite sta (`Stat::zone`), quindi scrivere costa uguale in fondo a mille cartelle. Una cartella col limite può stare dentro un'altra: valgono tutti e due;
  - spostare un file dentro è come scriverlo: se non ci sta, resta dov'era. Un file con più nomi non può averne uno dentro e uno fuori (`Invalid`, come i project quota di XFS);
  - i conti stanno nell'albero del volume: registro, snapshot e replica li portano con sé. Tornare a uno snapshot riporta anche i limiti di allora;
  - `verify` li rifà da zero e li confronta (`tests/limiti.rs`). Un sistema di prima di questa funzione non li tiene: `Pool::recount_limits` li rifà, ogni settimana con la verifica;
  - l'utente è chi ha creato il file dalla rete (WebDAV, SFTP). Chi scrive dal computer non dice chi è: il file è di chi è la cartella (`Pool::give` dà la casa al suo utente quando entra), quindi il limite vale anche lì. Si scelgono dall'app Server; chi li supera riceve 507.
- **Limiti dei volumi:** contano i file e l'albero di adesso, compressi; copie, parità e ciò che tengono solo gli snapshot restano fuori (come `refquota` di ZFS). Gli snapshot di un volume quindi possono occupare il pool oltre il suo limite. Un volume nato prima di questa funzione si conta quando riceve il primo limite, in un colpo solo. Lo spazio garantito si controlla quando lo si chiede e a ogni scrittura degli altri volumi, non quando si toglie o si riduce un disco. Un flusso ricevuto (`receive`) non si ferma al limite.
- **Pool quasi pieno:** ogni record vuole un posto contiguo (fino a 68 KB). Se lo spazio libero è a pezzetti ci pensa la compattazione (`src/compact.rs`), a sistema fermo; con meno di 64 GB occupati anche sul momento, mentre chi scrive aspetta. Con più dati, chi scrive prima che sia finita riceve ancora «spazio finito». Un sessantaquattresimo del pool (al massimo 64 MB) resta sempre libero per poter chiudere le transazioni.
- **Errori di I/O durante il commit:** lo stato in memoria non è più affidabile. Si rimonta, e il disco è sempre coerente.
- **Rename:** controlla i cicli risalendo i genitori.
- **Symlink:** `lookup` non li segue (`readlink` sì).
- **Concorrenza:** le operazioni sul pool sono di un thread alla volta (il pool non è `Sync`). Al loro interno il lavoro pesante si divide sull'esecutore.
- **Rimozione di un disco da un RAID largo quanto il pool:** si fa; i blocchi toccati diventano più stretti e restano così anche se poi si aggiunge un disco. Si riallargano solo con una riscrittura dei file. Rifiutata solo se lo spazio non basta (`NoSpace`).
- **Tabella di rilocazione:** sta in memoria (circa 24 byte per blocco spostato). Si svuota da sola quando i blocchi spostati vengono riscritti o liberati.
- **Cambio di protezione:** i blocchi già scritti non cambiano indirizzo logico (così le snapshot restano intatte): la nuova disposizione sta in una tabella tenuta in memoria, che cresce con i blocchi convertiti e cala quando i file si riscrivono. Va avanti in sottofondo. Un volume per volta, e non mentre un disco esce o si ricostruisce. Se lo spazio finisce a metà (si tiene da parte 1/64 del pool, al massimo 64 MB) i dati restano leggibili e il volume dichiara ancora la protezione di prima; i blocchi già convertiti restano convertiti. Con un disco mancante Dischi lo rifiuta.
- **Discesa dei dati freddi, compattazione e riduzione dei dischi:** visitano tutti i puntatori (costo proporzionale ai metadati). Le prime due a passi, la riduzione in un colpo solo. I dati caldi salgono senza visite.
- **Snapshot:** non si distrugge uno snapshot con cloni (`Busy`), né un file system con snapshot.
- **Verifica e ricostruzione:** la memoria non dipende dalla taglia dei dischi, salvo un bit per blocco visitato (32 MB per TB). Si visitano gli alberi, si mettono in coda 16.000 blocchi (3 MB), si controllano in ordine di posto e si riprende. Con un disco appena sostituito e più di 16.000 blocchi gli alberi si leggono due volte: la prima per la mappa del disco nuovo. Dopo un riavvio la ricostruzione ricomincia da capo, ma riscrive solo ciò che manca. Anche i metadati si leggono a passi: ciò che cambia nel frattempo si riguarda alla fine. Restano in un colpo solo la riscrittura dell'albero del pool alla fine di una ricostruzione e la lettura della mappa di ogni disco (32 MB per TB).
- **Disco nuovo o tornato:** la sua mappa la fa la visita degli alberi. Fino ad allora i blocchi nuovi vanno solo sugli altri dischi (come quando il disco mancava) e si separano subito dopo; se dei metadati sono persi il disco aspetta il giro dopo. La mappa si fa ancora tutta in una volta quando non c'è un altro disco su cui scrivere, quando un volume è illeggibile e quando si ridimensiona un disco.
- **Togliere un disco (sano o mancante):** va avanti in sottofondo; prima di uscire gli alberi si riguardano, sempre a passi, finché sul disco non resta niente. Uno per volta. Con meno dischi delle copie, le copie in più finiscono sullo stesso disco: tornano separate aggiungendone uno.
- **Disco di scorta:** entra solo se è grande almeno quanto il disco rotto; con nessuna copia o parità si salva solo ciò che il disco rotto fa ancora leggere.
- **Recupero da un disco che cede:** il disco vecchio va lasciato collegato fino alla fine della ricostruzione. Dopo 8 letture fallite di fila si considera morto. I blocchi nelle zone illeggibili, senza altre copie, restano persi.
- **Space map:** la mappa in memoria (`src/mappa.rs`) costa al massimo 1 bit per blocco (32 MB di RAM per 1 TB di disco); i tratti da 128 MB tutti liberi o tutti pieni non costano niente. La raccolta dello spazio (`gc`) ne tiene un'altra finché dura.
- **Sale dei nomi dei dataset cifrati:** è sigillato con la chiave. I separatori dei nodi interni rivelano le impronte di alcuni nomi, che sono però indovinabili solo con la chiave.
- **Prestazioni su hardware reale:** non misurate.
- **Cassaforti:**
  - si chiude con `seal` solo una cartella vuota (per una piena: crearne una e copiarci dentro) o un file;
  - un file già scritto in chiaro e poi chiuso lascia i vecchi blocchi negli snapshot precedenti e sul disco finché non vengono riscritti (in un volume cifrato restano comunque cifrati);
  - visibili senza chiave: taglie, date, permessi, numero dei file e lunghezza dei nomi (a passi di 32 byte); attributi estesi e nome del file chiuso da solo restano in chiaro (o cifrati dal volume);
  - nessuna compressione dentro le cassaforti; spostare un file dentro o fuori è rifiutato (`Invalid`): si copia;
  - `lock` non chiude le cassaforti annidate aperte; un rollback le richiude tutte.

## 10. Livelli di cifratura e richieste del 09/12/2026

Richiesta di Ivan: file system all'avanguardia per NAS, uso personale e professionale; partizioni e ridimensionamento senza formattare; sempre indicizzato; cifrato in tutto, per volume, per cartella e per file.

| Richiesta | Stato | Come |
|---|---|---|
| Integrità, snapshot, RAID, auto-riparazione, backup (NAS) | Fatto | §3-§5 |
| Dischi aggiunti, tolti, ridotti, ingranditi a caldo | Fatto | `add_device`, `remove_device`, `resize_device`, app Dischi |
| Volumi senza taglia fissa | Fatto | I dataset condividono il pool e crescono da soli, con limite e spazio garantito a scelta (`set_limits`, in Dischi «Spazio») |
| Cifratura per volume | Fatto | passphrase per dataset, Argon2id |
| Cifratura per cartella e per file | Fatto (questa PR) | cassaforti, `tests/vault.rs` |
| Cifratura di tutto | Fatto | sotto le impronte, disco per disco (qui sotto), `tests/velo.rs`. **Decisione di Ivan (09/12/2026): cifratura a scelta**, il disco nasce in chiaro e l'utente cifra pool, volumi, cartelle o file quando vuole. L'installazione propone «Cifra il disco» |
| Sempre indicizzato | In parte | Ricerca per nome in O(log n) nelle cartelle. Manca l'indice di ricerca del contenuto |

Gerarchia delle chiavi (ogni livello avvolge il successivo; cambiare passphrase non riscrive i dati):

```
password/recupero ─▶ chiave del pool + sale del disco ─▶ chiave del disco (tutto, sotto le impronte)
passphrase/recupero ─▶ chiave del volume ─▶ chiave della cassaforte ─▶ chiave del file (madre + nonce)
```

Tutto il pool (`src/velo.rs`, `src/cifra.rs`):
- **Dove.** Uno strato fra il file system e il disco: ogni blocco da 4 KB passa per AES-256-XTS, con una chiave diversa per disco. Copre file, nomi, snapshot, mappe, registro, superblocchi e lo spazio libero, dove restano i file cancellati. Le impronte stanno sopra: un blocco alterato non torna e si ripara dalle copie.
- **Intestazione in chiaro.** Quattro copie (blocchi 10, 11, n-12, n-11) con impronta e MAC: fin dove è arrivata la conversione, la chiave avvolta da password e chiave di recupero (Argon2id, 64 MB, o 19 MB con poca RAM), la lingua per la domanda all'avvio. Chi ha il disco vede che è cifrato, la sua taglia e la lingua.
- **Sul posto.** Si accende e si toglie da Dischi a sistema in uso, senza formattare. La conversione va avanti in sottofondo (corre se nessuno lavora), copia ogni tratto in un posto libero prima di riscriverlo, e dopo un'interruzione riprende da lì. Un pool nuovo nasce già coperto.
- **Dischi che vanno e vengono.** Un disco nuovo entra già cifrato. Uno rimasto fuori mentre la password cambiava si rimette in pari; se la cifratura è stata tolta senza di lui, chiede la password di allora.
- **Avvio.** `kfs::boot` chiede la password prima di montare (`desk/src/sblocco.rs`), a schermo o sulla seriale. Esc parte senza dischi, e non ne crea di nuovi. Il sistema a 32 bit non apre i dischi cifrati e lo dice.
- **Aggiornamenti.** Un sistema vecchio non aprirebbe più i dischi: si accende solo se tutti e due gli slot hanno il livello 3 (`update::velo_ok`).
- **Velocità** (disco in RAM, 1 core con AES-NI): 1 GB si copre in 0,79 s; scrittura 602 MB/s (in chiaro 653), lettura 853 (1.306). Senza AES-NI circa 120 MB/s. `cargo run --release -p kintsugi --example velo`.
- **Limiti.** Non firma: chi scrive sul disco può rovinare dati o rimettere un blocco vecchio, non leggerli. Le partizioni EFI e i due slot del sistema restano in chiaro. Su un SSD le celle già sostituite dal disco possono conservare tratti scritti prima della cifratura: per dati davvero segreti va accesa all'installazione. Password e chiave di recupero perse: i dati non si recuperano.

Cassaforte (`seal`, `unlock`, `lock`):
- il contenuto si cifra sopra la cifratura del volume (SIV con l'indice del record);
- scrub, GC, tiering, deduplica e invio funzionano senza la chiave;
- il backup inviato resta cifrato e si apre con la stessa passphrase.

Prossimi passi:
1. Quota e riserva per volume, con contabilità dello spazio per dataset.
2. Indice di ricerca nell'albero del dataset, aggiornato nella stessa transazione, quindi mai disallineato:
   - parole di nomi e testi → inode;
   - nelle cassaforti, impronte con la chiave della cassaforte.
3. Chiusura di cartelle già piene. **Fatto**: più posti per cassaforte (password, chiave di recupero) e cambio passphrase senza riscrivere i dati (`vault_slots`, `rekey_vault`, `tests/vault.rs`); usati per le case degli utenti (docs/users.md).

Il Game Boy Advance resta sul file system minimo di `gba/src/fs.rs`. Kintsugi copre dal telefono al NAS.

## 11. Come provarlo

```sh
cargo test -p kintsugi                       # tutti i test (circa 2 minuti in debug)
cargo test -p kintsugi --test vault          # cassaforti
KINTSUGI_FUZZ=20000 KINTSUGI_SEED=7 cargo test --release -p kintsugi --test ostile   # dischi ostili
KINTSUGI_STORAGE_STEPS=15000 KINTSUGI_SEED=7 cargo test --release -p kintsugi --test storage random_ops
KINTSUGI_LOG_ROUNDS=400 KINTSUGI_SEED=7 cargo test --release -p kintsugi --test registro   # salvataggi e cadute di corrente
KINTSUGI_SNAP_ROUNDS=400 KINTSUGI_SEED=7 cargo test --release -p kintsugi --test snapshot   # snapshot a caso
KINTSUGI_CRASH_ROUNDS=600 cargo test --release -p kintsugi --test resilience crash
KINTSUGI_MODEL_STEPS=40000 cargo test --release -p kintsugi --test model
cargo run --release -p kintsugi --features std --example bench
cd x86 && bash scripts/build.sh && bash scripts/test-qemu.sh   # nel kernel, con disco dati
cd x86 && bash scripts/test-kfs-par.sh   # più core, e il registro: salva, toglie la corrente, riaccende
cd x86 && bash scripts/test-kfs-sostituisci.sh   # disco mancante sostituito dall'app Dischi (30 s)
```
