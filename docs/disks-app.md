# Dischi: app per dischi, partizioni e volumi

Stato: `apps/disks/` (crate `haiku-disks`, `no_std` + `alloc`), 14 test verdi; nel kernel x86-64 si apre dalla scrivania (Attività → Sistema, ricerca «dischi», «partizioni»…) o con **F7**, sui dischi veri (IDE, AHCI, NVMe) del file system di sistema. Data: 2026-12-21.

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
| Pool di sistema su più dischi | ![](../design/screens/disks/disks_pool_480x272.png) | ![](../design/screens/disks/disks_pool_1920x1080.png) |

Nel kernel vero, in QEMU:
- disco SATA con GPT e pool di sistema, più SSD NVMe: `design/screens/disks/disks_qemu_kernel_1920x1080.png`;
- pool di sistema su NVMe allargato, con il mouse, a una partizione SATA: `design/screens/disks/disks_qemu_pool_1920x1080.png`. Dopo il riavvio il pool si rimonta da entrambi i dischi (406 MB, `ahci0p1, nvme0`).

Disco di avvio in sola lettura: `design/screens/disks/disks_boot_1920x1080.png`.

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
  - F7 la apre da qualunque punto, ma non dalla schermata di blocco;
  - il kernel la esegue a schermo intero, a piena risoluzione (`x86/kernel/src/diskmode.rs`, `desk.rs`);
  - F7 o Esc torna alla scrivania.
- **Comandi:**
  - mouse sui pulsanti, sulla mappa e sulla lista;
  - frecce per le righe, Tab per cambiare disco;
  - nelle finestre: Invio conferma, Esc annulla, frecce cambiano la taglia, tastiera per i nomi.
- **Dischi:** sono gli stessi dispositivi del file system di sistema (`kfs::disks()`), condivisi e non copiati, con il modello da IDENTIFY e il bus.
- **Protezioni del pool di sistema montato:**
  - le sue partizioni sono protette: niente eliminazione, formattazione, cambio di tipo o ridimensionamento;
  - lo stesso vale per il primo soccorso, perché un secondo montaggio dello stesso pool lo corromperebbe;
  - un pool di sistema su disco intero blocca «Inizializza» su quel disco;
  - Elimina, Ridimensiona e Formatta sono rifiutati subito su una partizione protetta, senza aprire la finestra.
- **Pool di sistema su più dischi** (voce «Pool di sistema» nella barra laterale):
  - mostra i dischi del pool, con classe (SSD o HDD), taglia, spazio libero e stato, più i dataset e lo spazio occupato;
  - **Aggiungi al pool**: su un altro disco, una partizione vuota (formato «Nessuno») entra nel pool a caldo. Il suo tipo GPT diventa Kintsugi, così all'avvio il pool si ritrova intero; da quel momento la partizione è protetta;
  - **Elimina** nella vista del pool toglie un disco: i suoi blocchi passano prima sugli altri, poi la partizione torna libera. L'ultimo disco non si toglie;
  - **Primo soccorso** nella vista del pool fa verifica (scrub) e TRIM;
  - l'app non monta mai il pool da sé: chiede tutto a chi lo ha montato, il kernel, attraverso il trait `haiku_disks::pool::PoolHost`, implementato da `kfs::Host`.
- **Disco di avvio** (IDE master con l'immagine di HaikuOS):
  - compare nella barra laterale con la scritta «avvio»;
  - è in sola lettura: ogni strumento che scrive viene rifiutato e il primo soccorso controlla senza riparare;
  - non entra mai nel pool di sistema.

Prossimi passi:

1. Volumi montati: montaggio e smontaggio dei volumi Kintsugi e FAT32 nel file manager; espulsione sicura delle chiavette.
2. Livello di ridondanza del pool scelto dall'app (copie, RAID) e sostituzione di un disco in un solo passo.
3. Altri formati: exFAT in scrittura, salute SMART (NVMe log page 02h, ATA SMART), immagini disco, clonazione.

## Limiti

- Ridimensiona solo Kintsugi. FAT32, NTFS, ext4 e gli altri si vedono e si possono eliminare o formattare, non ridimensionare.
- Solo tabelle GPT: un disco MBR si vede come "non inizializzato" e si può solo inizializzare.
- Un pool Kintsugi su più dischi non si ridimensiona da questa vista.
- Il disco di avvio è in sola lettura: lo gestisce ancora il vecchio caricatore (HAIKUFS1).
- I dischi aggiunti al pool da Dischi usano la ridondanza già impostata nel pool: mirror e RAID non si scelgono ancora dall'app.
