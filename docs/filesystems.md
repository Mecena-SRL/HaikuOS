# Dischi di Windows, Linux e Mac

Richiesta di Ivan (28/12/2026): leggere, scrivere, riparare e formattare i file system principali.

## 1. Stato

"Sistema" = usabile nel kernel vero (File, Dischi, servizio dei file). Da File sulle chiavette scrivibili (FAT32, exFAT, NTFS, ext, HFS+) si copia, si creano cartelle e file, si rinomina, si elimina per sempre (non c'è Cestino né «Annulla»), si vede lo spazio libero e si preme «Espelli»; le altre app le vedono in sola lettura. FAT12 e FAT16 si scrivono solo se il lettore le apre in scrittura (FAT12 no). "Libreria" = c'è il codice provato su immagini, non ancora collegato. Nessun formato è provato su dischi veri né con Windows, Linux o macOS in funzione.

| Formato | Leggere | Scrivere | Riparare | Formattare |
|---|---|---|---|---|
| FAT16/32 | sistema (USB) | sistema: servizio dei file (USB) | Dischi | FAT32 in Dischi |
| FAT12 | sistema (USB) | no | no | no |
| exFAT | sistema (USB) | sistema: servizio dei file (USB) | Dischi | Dischi |
| NTFS | sistema (USB) | sistema: servizio dei file (USB) | Dischi (fino a 32 GB) | Dischi |
| ext4 | sistema (USB) | sistema: servizio dei file (USB) | Dischi (fino a 128 GB) | Dischi |
| ext2/3 | sistema (USB) | sistema: servizio dei file (USB) | Dischi (fino a 128 GB) | Dischi |
| Btrfs | sistema (USB, sola lettura) | no | Dischi: superblocco e copie | Dischi |
| XFS | sistema (USB, sola lettura) | no | Dischi: superblocco e contatori | Dischi |
| APFS | sistema (USB, sola lettura) | libreria (solo volumi nostri o di `mkapfs`) | no, solo controllo | Dischi |
| HFS+ | sistema (USB) | sistema: servizio dei file (USB) | Dischi (fino a 128 GB) | Dischi |

In Dischi, «Primo soccorso» controlla senza scrivere, elenca i guasti e ripara solo dopo «Ripara». FAT ed exFAT: fino a 128 GB.

FAT ed exFAT scrivono anche a pezzi (`create`/`append`/`close`), per il servizio dei file (`docs/servizio-file.md`); anche NTFS, ext4 e HFS+.

Limiti della libreria:
- Le prove con la corrente tolta seguono l'ordine delle scritture: un disco che le riordina tra un `flush` e l'altro non è simulato.
- NTFS: un record che occupa due settori (cartelle dal nome lungo) si mette prima al sicuro in fondo a `$LogFile`, vuoto durante le nostre modifiche; se la corrente manca tra i due, il volume è sporco e `repair` lo completa. Windows quella copia non la conosce: se ci arriva prima lui, il suo controllo può mettere i file di quella cartella tra i recuperati.
- NTFS: compressi, cifrati, collegamenti, liste di attributi e file di sistema non si scrivono. `$UsnJrnl` non si aggiorna; la nostra `$UpCase` differisce da quella di Windows su 256 caratteri.
- ext4: sola lettura con checksum del journal v2 o fast_commit, quota, casefold e simili. Scrivendo in una cartella con indice htree l'indice si perde (`e2fsck -D` lo rifà).
- Btrfs: compressi, RAID e più dischi non si leggono; il controllo verifica le somme dei metadati, non quelle dei dati. XFS: solo la versione 5.
- HFS+: scrive nomi latini e CJK (non greco, cirillico, kana, emoji); catalogo fino a 64 MB.
- APFS: cifrati, sigillati, Fusion e file compressi non si leggono; provato solo su un'immagine fatta a mano.
- Riparazione che non c'è, per scelta: rifare gli alberi di Btrfs, XFS e APFS (quello che fanno `btrfs check --repair` e `xfs_repair`) non si può provare abbastanza da fidarsi. Si ripara solo ciò che ha una copia buona o si ricalcola con certezza; se c'è altro, non si scrive nulla.
- APFS: la scrittura resta spenta sui volumi fatti o modificati da un Mac (manca un'immagine vera per provarla), e con più volumi, istantanee, cloni o cifratura. Il nostro controllo è meno severo di `apfsck`.
- exFAT: il contenuto è controllato dal nostro lettore più `fsck.exfat`, non da un secondo lettore.
- NTFS ed exFAT/FAT tengono in memoria tabelle e record: pesante sui volumi molto grandi.

## 2. Regole (non perdere mai dati)

1. Prove solo su immagini disco. Mai su dischi veri.
2. Ogni risultato si controlla con lo strumento originale (`fsck.fat`, `fsck.exfat`, `e2fsck`, `ntfsfix`/`ntfsresize`, `btrfs check`, `xfs_repair -n`, `fsck.hfsplus`, `apfsck`).
3. La scrittura di un formato si accende solo quando passano le prove con la corrente tolta a ogni settore scritto.
4. Volume sporco, ibernato, cifrato o con funzioni sconosciute: sola lettura.
5. Riparare: prima si mostra cosa cambia (`check`), poi si applica (`repair`).
6. Codice nostro dalle specifiche. GPL: si studia, non si copia.

## 3. Forma del codice (fuori dal kernel)

`fs/vol` è il contratto (`Disk`, `Fs`, `Report`), senza dipendenze. Ogni formato è un crate `no_std` che vede solo il suo volume: così gira dentro un servizio isolato.

## 4. Ordine

FAT32/exFAT, ext4, NTFS; poi HFS+, Btrfs, XFS; APFS per ultimo (la scrittura è il caso più delicato).
