# Dischi di Windows, Linux e Mac

Richiesta di Ivan (28/12/2026): leggere, scrivere, riparare e formattare i file system principali.

## 1. Stato

"Sistema" = usabile da File e Dischi. "Libreria" = c'è il codice provato, non ancora collegato.

| Formato | Leggere | Scrivere | Riparare | Formattare |
|---|---|---|---|---|
| FAT12/16/32 | sistema (USB, sola lettura) | no | no | FAT32 in Dischi |
| exFAT | sistema (USB, sola lettura) | no | no | no |
| NTFS | no | no (solo riduzione: installer) | no | no |
| ext2/3/4 | no | no (solo riduzione: installer) | no | no |
| Btrfs | no | no | no | no |
| XFS | no | no | no | no |
| APFS | libreria (dentro i .dmg) | no | no | no |
| HFS+ | libreria (dentro i .dmg) | no | no | no |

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
