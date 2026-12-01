# Dischi: app per dischi, partizioni e volumi

Stato: app completa sull'host, `apps/disks/` (crate `haiku-disks`), 11 test verdi. Non è ancora collegata alla scrivania del kernel: vedi «Collegamento al sistema». Data: 2026-12-01.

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

Altre: `design/screens/disks/` (1280×800, conferma, chiavetta USB vergine). Si rigenerano con `cargo run --release --example preview -- <cartella>` in `apps/disks`.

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

## Collegamento al sistema (prossimi passi)

1. **Dischi veri:**
   - quando il ramo dei driver (`claude/storage-atoms`, registro `blkdev`) arriva in `main`, i dischi AHCI/NVMe/IDE entrano nell'app con modello, bus e flag rotazionale da IDENTIFY;
   - le partizioni del pool di sistema (`kfs`) vengono passate come protette.
2. **Scrivania:** voce «Dischi» nelle app di sistema del kernel, finestra con lo stesso `draw`. Il backend `Canvas` del kernel ha già `blend` e `rect_rounded`.
3. **Volumi montati:** montaggio e smontaggio dei volumi Kintsugi e FAT32 nel file manager; espulsione sicura delle chiavette.
4. **Pool su più dischi:** vista del pool (mirror, RAID, tiering) con aggiunta, rimozione e sostituzione dei dischi, usando le funzioni già pronte di Kintsugi.
5. **Altri formati:** exFAT in scrittura, salute SMART (NVMe log page 02h, ATA SMART), immagini disco, clonazione.

## Limiti

- Ridimensiona solo Kintsugi. FAT32, NTFS, ext4 e gli altri si vedono e si possono eliminare o formattare, non ridimensionare.
- Solo tabelle GPT: un disco MBR si vede come "non inizializzato" e si può solo inizializzare.
- Un pool Kintsugi su più dischi non si ridimensiona da questa vista.
