# Archivi e formato Origami

Crate `arc/` (`haiku-arc`, no_std + alloc, niente `unsafe`). Un archivio si apre dall'indice; un file si
scompatta solo quando serve: `Archivio::apri` → `voci` → `estrai(i, max)`. Algoritmi: `compcol` (MIT);
nostri i contenitori, il formato nativo e l'uso delle password.

## Cosa legge e cosa scrive

| Formato | Lettura | Scrittura | Password |
| --- | --- | --- | --- |
| Origami `.ori` | sì | sì | sì, nomi compresi |
| ZIP (anche 64; deflate, deflate64, bzip2, LZMA, PPMd, zstd, xz) | sì | deflate | AES (legge anche ZipCrypto); i nomi restano in chiaro, è il formato |
| 7z | sì | LZMA2 solido | AES-256, nomi compresi |
| RAR 4 e 5 | sì | **no** | AES, anche coi nomi cifrati |
| tar, tar.gz/bz2/xz/zst/lzma | sì | tar, gz, xz, zst | no |
| gz, bz2, xz, zst, lzma da soli | sì | no | no |

**RAR non si crea.** La licenza di UnRAR vieta di usare quel codice «to develop a RAR (WinRAR) compatible
archiver» o di ricrearne il compressore; anche libarchive legge soltanto.

Non si leggono: archivi a più volumi; ZIP e 7z con cifrature diverse da AES/ZipCrypto; RAR 1-2 «solidi»;
il filtro ARM di RAR 5; un RAR 4 «solido» con un file vuoto in mezzo (limite di `compcol`).

## Origami (`.ori`)

```
"Origami\x1A" · cifrato? [sale 16, Argon2id m, t] · blocchi indipendenti · indice · coda (dove sta l'indice)
```

- **Taglio a contenuto** (16-256 KB, media 64) e **deduplica** per impronta BLAKE3: copie e versioni
  simili costano una volta sola.
- **Al posto dei dizionari**, i file si ordinano per estensione: i simili stanno nello stesso blocco.
- **Metodo scelto dal contenuto**: un assaggio con zstd separa i byte già compressi (foto, video: copiati
  così, non si guadagna niente); i programmi x86/ARM64 passano dal filtro dei salti (BCJ) prima di LZMA2;
  il resto LZMA2. Modo «svelto»: zstd.
- **Blocchi da 4 MB**: per un file si aprono solo i suoi.
- **Indice** compresso in fondo, con la posizione e il sigillo di ogni blocco.
- **Password**: Argon2id (19 MiB, 2 passate) → XChaCha20 con autenticazione BLAKE3 (la stessa di Kintsugi),
  blocco per blocco e indice compreso. Ogni blocco è legato al suo posto. Senza password i dati sono persi.
  Si vede solo la misura dei blocchi.

## Misure

Contenitore x86-64 moderno, un processore; `cargo run --release --example misura -- CARTELLA`.

13,0 MB di sorgenti, documenti, programmi e qualche copia (niente foto):

| | dimensione | scrivere | leggere un file |
| --- | --- | --- | --- |
| zip -9 | 39,7% | 1,3 s | 6 ms |
| 7z -mx9 | **24,7%** | 3,2 s | 35 ms |
| tar + zstd -19 | 27,6% | 5,3 s | 31 ms |
| Origami 1 MB | 26,8% | 4,1 s | 11 ms |
| **Origami 4 MB** (scelto) | **25,7%** | 5,1 s | 38 ms |
| Origami 8 MB | 25,4% | 5,8 s | 62 ms |
| Origami svelto | 34,1% | 0,15 s | 4 ms |

32 MB con dentro 19 MB di PNG: zip 73,7%, 7z 63,6%, zstd 65,2%, Origami 68,7%.

Quindi: **7-Zip al massimo comprime ancora un po' meglio** (4% di spazio in meno sui dati comprimibili,
7% con le foto: il suo blocco unico vede tutto insieme). Origami in cambio legge un file in un tempo che
non cresce con l'archivio (sull'ultimo file dei 32 MB: 68 ms contro 123 ms di 7z) e gli bastano 4 MB di
dizionario contro i 64 MB di 7z. Non provato su processori vecchi veri.

## L'app Archivi (`apps/archivi`)

Isolata (ring 3, solo x86-64), senza alcun permesso: vede solo i file che l'utente le dà. Doppio clic su un archivio: si sfoglia come una cartella; un file si apre in una copia di passaggio (`Download/Aperti da archivi`), «Estrai» ed «Estrai tutto» scrivono accanto all'archivio. «Comprimi…» sui file scelti fa un Origami, ZIP o 7z, con password se si vuole.

- File op 17-22 e 26 (`desk/src/apps/iso.rs::archivio`). L'archivio si legge a pezzi (`haiku_arc::Sorgente`, op 22), su una
  chiavetta dov'è; ciò che esce va a pezzi da 1 MB (op 26, chiude la 18 o la 20). Lettura e scrittura sono provvisorie:
  le sostituisce il servizio dei file (`docs/servizio-file.md`), che alle app isolate non arriva ancora.
- A pezzi, senza tetto nell'app: estrarre da ZIP (anche AES), Origami e tar; creare Origami e ZIP (`estrai_su`, `crea_su`).
  Il tetto è la memoria della scrivania. In memoria per intero (48 MB dell'app): un file che esce da 7z, RAR o tar compresso
  fino a 24 MB, 12 MB di roba per un 7z nuovo.

## C'è, manca, scelto di non fare

**C'è:** sfogliare senza estrarre; aprire ed estrarre un file solo o tutto; creare Origami, ZIP, 7z; password e cifratura
(provate nel sistema avviato in QEMU: ZIP AES da 42 MB estratto da chiavetta, password sbagliata rifiutata, Origami cifrato
creato dallo stesso file); compressione Zstd automatica dei file in Kintsugi.

**Manca:**
- I file estratti fuori da Documenti, Immagini e Musica restano in memoria: al riavvio non ci sono più. È la scrivania che
  non ha ancora la casa sul disco (vale per tutti i file in Download, non solo per questi).
- File grandi dentro 7z, RAR e tar compressi (servono decompressori a finestra) e 7z grandi nuovi.
- Trascinare fuori, aggiungere o togliere da un archivio esistente, barra di avanzamento e «Annulla», ARM64, archivi a
  più volumi.

**Scelto di non fare:** creare RAR (la licenza lo vieta); ZipCrypto in scrittura (è rotto: ZIP usa AES); un interruttore
della compressione per cartella (decide il file system da sé).

## Compressione trasparente in Kintsugi

Non serve scegliere una cartella: i record dei file si scrivono con Zstd (livello 3, `kintsugi/src/zs.rs`, metodo
`COMP_ZSTD` nel puntatore di blocco); i nodi dell'albero restano LZ. A record da 64 KB, contando i blocchi da 4 KB
su disco: testi e sorgenti dal 63% al 36%, programmi dal 78% al 59%; scrittura 157 MB/s contro 191 di LZ, lettura
più veloce (un core, fuori dal sistema). Ciò che non si comprime (foto, video) resta com'è. I file scritti prima
restano LZ finché non si riscrivono.

Un sistema più vecchio non legge Zstd, quindi la scrittura si accende solo quando **ogni slot con un sistema** lo legge
(`boot/formato.txt` nello slot, `slots::all_read`, `update::zstd_ok`; [aggiornamenti.md](aggiornamenti.md)): dopo un
aggiornamento da una versione vecchia resta LZ finché non è aggiornata anche l'altra copia, cioè fino all'aggiornamento
successivo. Senza slot (chiavetta live) è accesa. Il segno sta nello slot e non nel pool perché il sistema vecchio non
saprebbe leggerne uno nuovo. Resta fuori chi monta il disco con una chiavetta vecchia.

## Sicurezza

Archivi = dati di altri. Percorsi ripuliti (`..`, radici, lettere di disco), collegamenti ignorati, uscita
sempre con un tetto (bombe), indici limitati, costo di Argon2id limitato. Prove: `cargo test --release`
(archivi fatti da zip, 7-Zip, WinRAR e tar veri) e gli stessi rovinati a caso
(`HAIKU_ARC_GIRI=1500`): mai un panico, mai byte cambiati in silenzio dove il formato ha una somma.
