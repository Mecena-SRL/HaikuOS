# Kintsugi: il file system di HaikuOS

Stato: implementato in `kintsugi/` (crate `no_std` + `alloc`), testato sull'host e avviato nel kernel x86-64 in QEMU. Data: 2026-12-01.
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

- **Etichette.** I primi e gli ultimi 16 blocchi di ogni dispositivo sono riservati. Contengono un anello di 8 superblocchi in testa e 8 in coda. Ogni superblocco porta:
  - txg e GUID del pool;
  - l'indice del dispositivo nel pool;
  - il puntatore all'albero meta;
  - per ogni dispositivo: la taglia e la radice della space map;
  - un BLAKE3 di sé stesso.
- **Puntatore di blocco (112 byte).**
  - Indirizzi: 3 DVA (dispositivo, blocco) e il numero di copie.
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
| contatore di riferimenti | `(0, 20, blocco)` |
| deduplica | `(0, 21, impronta)` |

### Transazione

1. Per ogni dataset: i record sporchi vanno nell'albero. Un record diventa un buco, un dato inline, un blocco deduplicato o un blocco nuovo.
2. Si decide la sorte dei blocchi abbandonati:
   - con contatore: si decrementa;
   - nati dopo l'ultimo snapshot: si liberano;
   - altrimenti: restano allo snapshot.
3. Gli alberi si scrivono dal basso verso l'alto. Le radici entrano nell'albero meta, che si scrive a sua volta.
4. La space map si aggiorna in copy-on-write fino al punto fisso.
5. Barriera, superblocco su ogni dispositivo, barriera. Il commit vale solo se almeno un superblocco è persistente.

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
| Aggiunta di un disco a caldo | Fatto | `add_device_online` |
| Atomicità dopo un crash in qualunque punto | Fatto | `crash_anywhere_is_atomic`: 1800 immagini di crash in release, tutte coerenti |
| Riavvolgimento automatico alla transazione precedente | Fatto | `rewind_to_previous_transaction` |
| Rilevamento delle scritture mal indirizzate | Fatto | `misdirected_write_detected` |
| Verifica completa in linea (fsck) | Fatto | dopo ogni test |
| Invio e ricezione, completo e incrementale, autenticato | Fatto | `send_receive_incremental` |
| Primitive (BLAKE3, XChaCha20) | Fatto | vettori dell'implementazione ufficiale BLAKE3 e di libsodium |
| Avvio nel kernel x86-64 (ATA slave, QEMU) | Fatto | `x86/scripts/test-qemu.sh`: contatore di avvii persistente |

Test a modello: 40.000 operazioni casuali (scrittura, sovrascrittura parziale, troncamento, cancellazione, rename tra cartelle, reflink, snapshot, distruzione, rimontaggio) confrontate con una mappa in memoria. La verifica completa riporta 0 blocchi persi e 0 errori.

## 6. Prestazioni misurate

Host Xeon a 2,3 GHz, un core, disco in RAM, BLAKE3 portabile senza SIMD (`cargo run --release -p kintsugi --example bench`):

| Configurazione | Scrittura | Lettura | File piccoli creati |
|---|---|---|---|
| Semplice | 363 MB/s | 337 MB/s | 219.000/s |
| Compresso | 232 MB/s | 374 MB/s | 231.000/s |
| Cifrato + compresso | 156 MB/s | 193 MB/s | 253.000/s |
| Mirror 2 copie | 300 MB/s | 421 MB/s | 265.000/s |

Sono costi della CPU, non del disco. Margini noti:

- BLAKE3 con SIMD e su più thread (l'algoritmo è un albero, quindi parallelo per costruzione);
- compressione e cifratura dei record in parallelo;
- cache dei nodi con politica di sostituzione.

Nel kernel in QEMU (ATA PIO, un settore per comando): montaggio, scrittura, commit e scrub in circa 90 ms. Con AHCI o NVMe a DMA il tempo dipenderà dal disco: **da misurare** su hardware reale.

## 7. Supporti diversi

- **SD, eMMC, chiavette:**
  - non si sovrascrive mai in posto;
  - si scrive in avanti;
  - la space map tocca pochi blocchi per commit.

  Non c'è un FTL nostro: lo fa il controller della scheda.
- **SSD NVMe/SATA:** stesse proprietà.
  - Da fare: TRIM dei blocchi liberati, usciti dalla quarantena.
  - Da fare: indicazioni di posizionamento FDP o "stream" per separare metadati e dati.
- **HDD:** il copy-on-write frammenta i file riscritti a caso. Rimedi:
  - record da 64 KiB;
  - allocazione in avanti;
  - da fare: deframmentazione in background con riscrittura dei record.
- **HDD e SSD insieme:**
  - Oggi le copie si distribuiscono per spazio libero.
  - Il tiering (metadati e dati caldi su SSD, dati freddi su HDD, come bcachefs) è il primo passo della roadmap.
  - Il "pareggio" che chiedevi c'è già: un disco grande e due piccoli con 2 copie usano tutto lo spazio. Il test `mixed_sizes...` lo prova con 96 + 48 + 48 MB.

## 8. Roadmap

Ordinata per beneficio diviso costo:

1. **Tiering e cache SSD.** Una classe per dispositivo (veloce/lento). Metadati e piccoli file sul veloce; un promotore in background per i dati letti spesso.
2. **TRIM e FDP/stream** per SSD e SD.
3. **Erasure coding Reed-Solomon (RAID5/6) senza write hole.** Stripe sempre nuove, come bcachefs, con i checksum dei blocchi nel puntatore.
4. **Rimozione di un disco e riduzione del pool.** I blocchi si spostano con una mappa di indirezione (ZFS device removal) o riscrivendo gli alberi.
5. **Argon2id** al posto della derivazione semplificata della passphrase in `crypto.rs`.
6. **Parallelismo:** BLAKE3 SIMD e multi-thread, pipeline di compressione e cifratura, commit concorrente dei dataset.
7. **Quote, ACL NFSv4, nomi insensibili alle maiuscole per dataset, volume di sistema sigillato** (radice Merkle firmata, come l'SSV di APFS).
8. **Integrazione:**
   - driver AHCI e NVMe a DMA;
   - tabella GPT con partizioni Kintsugi;
   - VFS della scrivania, con file manager, terminale e impostazioni sul file system vero.
9. **Bε-tree** (buffer nei nodi interni, BetrFS) per carichi con milioni di piccole scritture casuali.
10. **ZNS:** allocazione per zone con append.

## 9. Limiti attuali, dichiarati

- **Errori di I/O durante il commit:** lo stato in memoria non è più affidabile. Si rimonta, e il disco è sempre coerente.
- **Rename:** controlla i cicli risalendo i genitori.
- **Symlink:** `lookup` non li segue (`readlink` sì).
- **Concorrenza:** un solo thread. Il pool non è `Sync`.
- **Snapshot:** non si distrugge uno snapshot con cloni (`Busy`), né un file system con snapshot.
- **Space map:** la bitmap in memoria costa 2 bit per blocco (64 MB di RAM per 1 TB di disco).
- **Sale dei nomi dei dataset cifrati:** è sigillato con la chiave. I separatori dei nodi interni rivelano le impronte di alcuni nomi, che sono però indovinabili solo con la chiave.
- **Passphrase:** derivazione memory-hard semplificata, da sostituire con Argon2id (passo 5).
- **Prestazioni su hardware reale:** non misurate.

## 10. Come provarlo

```sh
cargo test -p kintsugi                       # tutti i test (circa 35 s in debug)
KINTSUGI_CRASH_ROUNDS=600 cargo test --release -p kintsugi --test resilience crash
KINTSUGI_MODEL_STEPS=40000 cargo test --release -p kintsugi --test model
cargo run --release -p kintsugi --example bench
cd x86 && bash scripts/build.sh && bash scripts/test-qemu.sh   # nel kernel, con disco dati
```
