# Dischi: app per dischi, partizioni e volumi

Stato: `apps/disks/` (crate `haiku-disks`, `no_std` + `alloc`), 16 test d'integrazione verdi; nel kernel x86-64 si apre dalla scrivania (Attività → Sistema, ricerca «dischi», «partizioni»…) o con **F7**, sui dischi veri (IDE, AHCI, NVMe) del file system di sistema. Data: 2026-12-21.

Prende il meglio di **Utility Disco** di Apple:
- barra laterale dei dispositivi;
- Primo soccorso;
- Inizializza;
- dettagli del volume.

E il meglio di **GParted**:
- mappa colorata delle partizioni;
- operazioni in coda con anteprima, applicate tutte insieme solo alla fine.

## Schermate

| | 480×272 | 1920×1080 |
|---|---|---|
| Vista del disco | ![](../design/screens/disks/disks_480x272.png) | ![](../design/screens/disks/disks_1920x1080.png) |
| Nuova partizione | ![](../design/screens/disks/disks_new_480x272.png) | ![](../design/screens/disks/disks_new_1920x1080.png) |
| Operazioni in coda (anteprima) | ![](../design/screens/disks/disks_queue_480x272.png) | ![](../design/screens/disks/disks_queue_1920x1080.png) |
| Primo soccorso | ![](../design/screens/disks/disks_firstaid_480x272.png) | ![](../design/screens/disks/disks_firstaid_1920x1080.png) |

Nel kernel vero, in QEMU (disco SATA con GPT e pool di sistema, SSD NVMe): `design/screens/disks/disks_qemu_kernel_1920x1080.png`.

Altre: `design/screens/disks/` (1280×800, conferma, chiavetta USB vergine). Le anteprime usano esattamente i colori del tema 0 del kernel. Si rigenerano con `cargo run --release --example preview -- <cartella>` in `apps/disks`.

## Cosa fa

- **Dispositivi:** NVMe, SATA, IDE, USB e schede SD, con icone diverse per SSD, HDD e dispositivi esterni.
- **Intestazione del disco:** taglia, bus, tipo (SSD o HDD) e stato della tabella.
- **Mappa delle partizioni:**
  - colori per file system (Kintsugi in oro, FAT32 verde, NTFS blu, ext lilla, APFS e HFS+ grigio, swap arancio);
  - parte occupata in evidenza, minimo leggibile anche per le partizioni piccole;
  - un clic su un segmento seleziona la partizione.
- **Lista:** nome, file system, dimensione, occupato, tipo. Un `*` segna ciò che cambierà con le operazioni in coda.
- **Operazioni:** si aggiungono alla coda, si vedono subito in anteprima e partono solo con Applica, dopo una conferma che le elenca.
  - Nuova partizione: cursore della taglia, tipo GPT, formato, nome.
  - Elimina.
  - Ridimensiona: Kintsugi a caldo; la riduzione si ferma al minimo calcolato dall'occupato più un margine.
  - Formatta: Kintsugi, Kintsugi cifrato con passphrase (Argon2id), FAT32 compatibile, nessuno.
  - Annulla l'ultima.
- **Primo soccorso (non distruttivo):**
  - ripara la tabella GPT dalla copia valida (primaria, di riserva, MBR protettiva);
  - su ogni volume Kintsugi esegue scrub con riparazione dalle copie e verifica completa.
- **Inizializza:** nuova tabella GPT vuota, anch'essa in coda con conferma.
- **Riconoscimento dei file system** (come `blkid`): Kintsugi (con dataset, dischi del pool, cifratura e salute), FAT32 (etichetta e occupato, da FSInfo o dalla FAT), FAT, exFAT, NTFS, ext2/3/4, APFS, HFS+, swap, vuota.

## Sicurezza dei dati

- **Ogni operazione è validata sul modello prima di toccare il disco:**
  - partizioni sovrapposte;
  - fuori dal disco;
  - non allineate a 1 MiB;
  - troppo piccole (minimo 8 MiB; FAT32 34 MB);
  - nome oltre 36 caratteri;
  - riduzione sotto l'occupato;
  - file system che non si sanno ridimensionare.
- **Partizioni di sistema protette** (in uso o con l'attributo GPT "richiesta dalla piattaforma"): non si eliminano, non si formattano, non si inizializza il loro disco. Si possono solo ingrandire.
- **Scrittura della GPT:** prima la copia di riserva, poi la primaria, poi la MBR protettiva, con barriere. Un'interruzione lascia sempre almeno una copia valida.
- **Ridimensionamento nell'ordine sicuro:** riducendo, prima il file system e poi la partizione; ingrandendo, il contrario.
- **Formattazione ed eliminazione** cancellano le firme a inizio e fine partizione, come `wipefs`, così un vecchio pool non può riapparire. L'eliminazione manda anche il TRIM dello spazio liberato.
- **Anteprima = realtà:** il test di scenario verifica che la tabella applicata coincida con quella dell'anteprima.

## Verifiche

`cargo test` in `apps/disks`: 11 test.

- **GPT:**
  - controllata con tre lettori indipendenti: `sgdisk -v` («No problems found»), `parted` e il lettore GPT del simulatore;
  - nomi UTF-16 con accenti ed emoji;
  - CRC32 sul vettore standard;
  - danni alla copia primaria o di riserva riparati;
  - con entrambe distrutte non si inventa nessuna tabella.
- **FAT32:** `fsck.fat` non trova errori, `fatlabel` legge l'etichetta, il lettore FAT32 del simulatore apre il volume.
- **Scenario completo:**
  1. inizializza, crea un sistema Kintsugi e una FAT32;
  2. scrive 6 MB di file nel pool;
  3. rifiuta la riduzione sotto l'occupato;
  4. riduce a 80 MiB, elimina la FAT32, ingrandisce a 250 MiB;
  5. tutti i file sono intatti, la verifica del pool è pulita e `sgdisk` approva la tabella.
- **Formattazione:** un vecchio pool con dati non riappare; il formato cifrato crea un dataset bloccato.
- **App usata solo a clic** a 480×272, 1280×800 e 1920×1080: inizializza, due partizioni dalla mappa, applica, elimina e annulla, cambio disco. Prima di Applica il disco non viene toccato.
- **Primo soccorso** dall'app su una GPT danneggiata.
- **Disegno** di ogni stato e finestra a quattro risoluzioni.

## Collegamento al sistema

Fatto:

- **Avvio:**
  - nella nuova scrivania (`haiku-desk`) Dischi è un'app di sistema: Attività → Sistema, oppure ricerca per «dischi», «partizioni», «formatta», «ssd» e simili;
  - F7 la apre da qualunque punto, ma non dalla schermata di blocco né quando l'app davanti usa F7 per sé (pannelli di File e Anteprima, `Desk::claims`);
  - dal 21/12/2026, nel kernel x86 con la nuova scrivania, è una finestra come le altre (`desk/src/apps/dischi.rs`: la vista sta nella scrivania, il modello resta qui; il kernel le dà i dischi con `dischi::set_host`): larga = isola dei dispositivi e pagina, stretta (PSP, telefono) = elenco poi pagina; F9 la barra, Ctrl+W chiude; vedi `docs/carta-e-luce.md` §6;
  - lo schermo intero (`x86/kernel/src/diskmode.rs`, F7 o Esc per tornare) resta nella scrivania classica a heap piccolo, nell'installer grafico (`diskmode::disk_list`) e su ARM64.
- **Comandi:**
  - mouse sui pulsanti, sulla mappa e sulla lista;
  - frecce per le righe, Tab per cambiare disco;
  - nelle finestre: Invio conferma, Esc annulla, frecce cambiano la taglia, tastiera per i nomi;
  - solo nella finestra della scrivania: Ctrl+N nuova partizione, Canc elimina, Ctrl+Z annulla l'ultima, Ctrl+Invio applica; nei dialoghi Su, Giù e Tab passano da una riga all'altra.
- **Dischi:** sono gli stessi dispositivi del file system di sistema (`kfs::disks()`), condivisi e non copiati, con il modello da IDENTIFY e il bus.
- **Protezioni del pool di sistema montato:**
  - le sue partizioni sono protette: niente eliminazione, formattazione, cambio di tipo o ridimensionamento;
  - lo stesso vale per il primo soccorso, perché un secondo montaggio dello stesso pool lo corromperebbe;
  - un pool di sistema su disco intero blocca «Inizializza» su quel disco.

Prossimi passi:

1. Volumi montati: montaggio e smontaggio dei volumi Kintsugi e FAT32 nel file manager; espulsione sicura delle chiavette.
2. Pool su più dischi: vista del pool (mirror, RAID, tiering) con aggiunta, rimozione e sostituzione dei dischi, usando le funzioni già pronte di Kintsugi. Fatto: motore dei calcoli (`apps/disks/src/pool.rs`: protezione per volume, capacità utile, dischi sopportabili, salute) e vista **Pool** (pulsante Pool: dischi del pool, volumi con protezione, nuovo volume con Nessuna / Copia doppia / Copia tripla / Parità 1-3; schermate `design/screens/disks/pool_*`). Nel kernel x86-64 legge il pool vero (`kfs::pool_info`) e crea i volumi (`kfs::create_volume`).
   Fatto anche: **dischi del pool a caldo dalla vista Pool**.
   - «Aggiungi un disco»: sceglie una partizione vuota (formato «Nessuno») di un altro disco. La partizione diventa di tipo Kintsugi ed entra nel pool (`PoolReq::AddDisk` → `kfs::add_disk`), poi resta protetta.
   - «Togli dal pool»: toglie il disco scelto nell'elenco; i suoi dati passano prima sugli altri (`PoolReq::RemoveDisk` → `kfs::remove_disk`), poi la partizione torna libera. Va avanti in sottofondo con la percentuale; finché dura il pulsante diventa «Tieni nel pool» (`PoolReq::KeepDisk`), e un avviso dice quando il disco è fuori. L'ultimo disco non si toglie.
   - «Verifica»: scrub con riparazione dalle copie e TRIM dello spazio libero (`PoolReq::Check` → `kfs::check`). Va avanti in sottofondo, con la percentuale nella pagina del pool e un avviso alla fine.

   Provato nel kernel vero in QEMU, col mouse:
   - pool su NVMe allargato a una partizione SATA (da 256 a 406 MB);
   - verifica senza errori;
   - NVMe tolto, con i dati passati sul SATA;
   - dopo il riavvio il pool si rimonta dal SATA e l'NVMe è di nuovo libero.

   Schermate: `design/screens/disks/qemu_pool_*`. Ogni disco va al posto scritto nel suo superblocco (`kintsugi::part::slot`), qualunque sia l'ordine in cui il kernel lo trova.

   Verifica programmata: il kernel rifà da solo verifica e TRIM ogni 7 giorni, dopo 2 minuti senza input (`kfs::housekeeping`, data in `/sistema/ultima-verifica`); il tiering SSD/HDD gira ogni minuto a sistema fermo.

   Disco mancante: la pagina del pool lo sceglie da sola e il pulsante diventa «Sostituisci il disco»; si propongono solo partizioni vuote abbastanza grandi. «Protezione» cambia copie o parità di un volume esistente, file già scritti compresi; con un disco mancante è spento. Lo spazio utile tiene conto dei dischi di misure diverse (90 + 60 MB a specchio: 60 MB). Prova: `x86/scripts/test-kfs-sostituisci.sh`.

   Disco che si rompe a sistema acceso: la finestra aperta si aggiorna da sola (ogni 2 secondi confronta il pool, senza toccare i dischi), il disco resta nell'elenco come «Non risponde» e non si interroga più, perché ogni tentativo può bloccare per secondi. La scrivania mostra un avviso.

   Salute del disco (SMART, `apps/disks/src/smart.rs`): un giudizio in una frase (in buona salute, da tenere d'occhio, guasto annunciato) e i numeri che il disco dà davvero (temperatura, vita usata, ore, errori). NVMe e SATA; i dischi IDE non la danno. Provata solo con i dischi finti di QEMU.

   Disco di scorta: in «Aggiungi un disco» la voce «Uso» sceglie fra «Più spazio» e «Di scorta» (`PoolReq::AddSpare` → `kfs::add_spare`). La scorta resta vuota e non conta nello spazio. Se un disco si rompe entra da sola, la pagina mostra l'avanzamento e un avviso dice quando il pool è di nuovo protetto. Si toglie in ogni momento. Schermate: `design/screens/disks/dischi_scorta_*`.

   Memoria veloce: con dischi rotanti nel pool, «Uso» offre anche «Memoria veloce» (`PoolReq::AddFast` → `kfs::add_fast`), un SSD con una copia di ciò che si legge spesso ([kintsugi.md](kintsugi.md)). Una per pool; non è spazio né scorta; si toglie in ogni momento, e se si rompe un avviso dice che i dati ci sono tutti. Schermate: `design/screens/disks/dischi_veloce*`.

   Togliere un disco che manca: «Togli dal pool» vale anche per lui. I suoi dati si ricostruiscono sui dischi rimasti e il pool torna senza avvisi; se alcuni file erano solo lì, si rifiuta e lo dice.

   Per il Server mancano: volumi con protezione, disco di scorta, SMART.
3. Altri formati: exFAT in scrittura, immagini disco, clonazione.

## Limiti

- Ridimensiona solo Kintsugi. FAT32, NTFS, ext4 e gli altri si vedono e si possono eliminare o formattare, non ridimensionare.
- Solo tabelle GPT: un disco MBR si vede come "non inizializzato" e si può solo inizializzare.
- Un pool Kintsugi su più dischi non si ridimensiona da questa vista.
- Il disco di avvio (IDE master fuori dalla chiavetta live) compare in **sola lettura**: nessuno strumento che scrive, primo soccorso solo di controllo, mai nel pool né tra i dischi dell'installer (`design/screens/disks/qemu_disco_avvio_1280x800.png`). Lo gestisce ancora il vecchio caricatore.
