# App di HaikuOS: un file solo (`.hpk`, `.hlw`, `.hwin`, `.hmac`)

Decisioni di Ivan (21/12/2026): un posto solo per le app come sul Mac, si disinstallano portandole nel
Cestino, si possono aprire senza installarle ma sempre in sandbox, quelle di altri sistemi portano un segno
piccolo del loro sistema, e ogni app è un file unico. I dettagli sotto li ho scelti io.

## 1. Idea in breve

Un'app è **un file firmato**: dentro ci sono il programma, i suoi file e i permessi che chiede. Installarla è
mettere quel file in Applicazioni; toglierla è portarlo nel Cestino. Niente script, niente pezzi sparsi.

| File | App nata per | Oggi |
|---|---|---|
| `.hpk` | HaikuOS | parte |
| `.hlw` | Linux | parte: la prepara questo computer dai pacchetti di Ubuntu ([compat-layer.md](compat-layer.md) §0) |
| `.hwin` | Windows | fatto sul posto da un `.exe` ([compat-layer.md](compat-layer.md) §0.1) |
| `.hmac` | Mac | come sopra, per ultimo |

Il contenitore è lo stesso per tutti: cambia `origin` nel manifest. Se il nome del file dice un sistema e il
manifest un altro, il pacchetto è rifiutato (un'app Linux non si traveste da nostra). Android per ora usa
`.hpk` con `origin = "android"`. Un `.exe` si apre o si installa direttamente.

## 2. Formato

Contenitore semplice, senza compressione in v1 (la compressione arriva con il decompressore del
[layer di compatibilità](compat-layer.md), fase 2).

```
HPK1                      magic, 4 byte
u32 versione_formato      = 1
u32 lunghezza_manifest
manifest                  testo TOML (vedi sotto)
u32 numero_file
per file: percorso, u64 dimensione, sha256, u32 flag (eseguibile, collegamento, data)
dati dei file, in ordine
firma Ed25519             64 byte, sul SHA-256 di tutto ciò che precede
catena certificato        chiave dello sviluppatore + firma della chiave radice HaikuOS
```

Regole di lettura (come `debpkg`): percorso assoluto, `..`, componenti vuote o tipo sconosciuto
rifiutano **l'intero pacchetto**. Nessun link simbolico. Limiti: 64 MB per file, 256 file, manifest 16 KB; la scrivania apre pacchetti fino a 32 MB.

**Versione 2 (`pkg/src/capo.rs`), per le app grandi.** In testa sta il *capo*: manifest e indice, con percorso, posto,
misura e SHA-256 di ogni file. La firma copre il capo, quindi per aprire un'app da 100 MB se ne leggono pochi KB e il resto
arriva dal disco quando serve. I file da 64 KB in su cominciano a multipli di 64 KB, così due app con la stessa libreria
ne tengono una copia sola. Oggi la usano solo le app Linux, firmate con la chiave di questo computer.

## 3. Manifest (`haiku-package.toml`)

```toml
id = "org.esempio.note"        # nome unico, stile dominio inverso
name = "Note"                  # nome visibile, e nome del file in Applicazioni
version = "1.2.0"
arch = ["x86_64", "aarch64"]   # oppure "any" per dati o giochi
entry = "bin/note"             # ELF64 da lanciare
caps = ["input", "net"]        # permessi chiesti (stessi bit della nota ELF `Haiku`)
quota = { threads = 1, ram_kb = 4096, vram_kb = 0 }   # chiesta al monolite, non garantita
icon = "icona.png"             # quadrata, 16-512 punti; senza, una tessera con l'iniziale
origin = "linux"               # haiku (se manca), linux, windows, android, mac
window = "760x560"             # finestra all'apertura
commands = "htop"              # app Linux: programmi che il Terminale trova per nome
opens = "djvu cbz"             # app Linux: estensioni dei file che apre (doppio clic, «Apri con»)
previews = "djvu cbz:evince-thumbnailer -s %s %u %o"   # app Linux: anteprime che sa fare, `estensioni:comando;…`
site = "https://…/"           # l'app è questo sito: `entry` è chi lo apre (oggi Edge, con `--app=`)
```

Ogni permesso fuori da `FREE` (schermo, tastiera) si chiede alla persona e sta in `/Library/Permissions`
(`desk/src/perms.rs`); si cambia in Impostazioni › Privacy e permessi.

## 4. Strumento di creazione (`hdev hpk`)

Dentro `hdev` (host, `devtools/`), i semi segreti sempre da stdin:

- `hdev hpk build <cartella> <out.hpk> <catena> [target-cargo]`: legge `haiku-package.toml`, mette nel
  pacchetto tutti i file della cartella (tranne nascosti, `target`, `src`, `Cargo.*`, `build.rs`), firma.
  Con `target-cargo` prima compila (`cargo build --release --target …`) e il binario diventa `entry`.
- `hdev hpk info <file.hpk> [radice]`: manifest e file; con la chiave radice verifica anche tutto.
- `hdev hpk sign-root <chiave-sviluppatore>`: la radice firma uno sviluppatore; esce la catena da usare in `build`.
- `hdev pubkey`: chiave pubblica di un seme (c'era già).

Esempio: `echo $SEME_DEV | hdev hpk build note/ note.hpk dev.catena x86_64-unknown-none`.

## 5. Installare, aprire, togliere

**La scheda «Installa»** (`desk/src/apps/installer.rs`) si apre col doppio clic sul file. Una pagina sola: l'app
da una parte e la cartella Applicazioni dall'altra, chi l'ha firmata, un interruttore per ogni permesso (spenti).
Tre strade:

- **Installa** (pulsante, Invio, o trascinando l'icona sulla cartella): prima la password della persona, o di un
  amministratore se non lo è. Un aggiornamento prende il posto di prima solo se è più nuovo e dello stesso sviluppatore.
- **Apri senza installare:** stessa verifica, stessa sandbox. I dati stanno solo in memoria e spariscono alla
  chiusura; i permessi sono solo quelli accesi lì. Il titolo dice «(non installata)».
- **Trascinare il file in Applicazioni** da File: vale come installare, i permessi si chiedono al primo avvio. Un
  pacchetto che non passa la verifica resta un file qualunque.

**Applicazioni è l'unico posto.** Un'app installata non si sposta e non si rinomina; si vede in File (anche fra i Luoghi), nell'Indice (scaffale «Installate», poi dove la persona la mette),
in Cerca e sull'Orizzonte.

**Nel Cestino = disinstallata.** Da File, dall'Indice (trascinando o dal menu) o da Terminale (`rm`). La finestra si
chiude; dati e permessi restano finché non si svuota il Cestino, quindi Ripristina la riporta com'era. Svuotare
cancella file, dati e permessi. Le app del sistema e, per chi non è amministratore, anche quelle installate non si toccano.

**Segno del sistema d'origine:** tondo piccolo in basso a destra sull'icona (`icons.rs`), ovunque compaia l'app.

## 6. Sicurezza

- Firma, catena, digest e architettura si controllano a **ogni** avvio, non solo installando; id e sviluppatore
  devono essere quelli di quando è stata installata.
- La chiave radice è fissata a compilazione (`HAIKU_PKG_ROOTKEY`). La ricava `release.yml` dalla stessa frase segreta
  degli aggiornamenti con un prefisso suo: nel kernel e nei log va solo la parte pubblica. Un kernel compilato a mano
  senza questa variabile non accetta nessun pacchetto.
- Il kernel mette tetti alla quota chiesta (`TEST_APP`) e il monolite decide quanto dare (`docs/app-sandbox.md`).
- Nomi delle app del sistema, caratteri invisibili e percorsi che escono dal pacchetto: rifiutati.
- Chi non è amministratore installa solo passando dalla scheda, che ne chiede uno (`Fs::approvata`).
- Un programma rovinato dentro un pacchetto firmato non ferma il kernel: prova con 40.000 ELF alterati in
  `mk/src/userland.rs`.

**Giochi di Haiku Studio (senza firma).** «Esporta come app» (Ctrl+E) scrive in Documenti un `.hpk` di soli dati.
Si accetta senza firma solo se l'`id` inizia con `gioco.`, l'`entry` è un `.hgame`, l'origine è Haiku, non chiede
permessi oltre quelli liberi e i digest tornano (`Package::gioco`). Dentro non c'è codice: lo esegue Studio, nella
cartella e nella sandbox dell'app. La scheda dell'installer dice «Nessun autore verificato».

**Siti come app (senza firma).** Dal Browser («Installa come app») o da Installa incollando un indirizzo `https://`.
`desk/src/sito.rs` legge il manifest web (nome, `start_url`, icone), se no il titolo, `apple-touch-icon` e l'icona della
pagina, e fa un `.hpk` con `site = "…"` e nessun programma. Si accetta senza firma solo se l'`id` inizia con `sito.`,
l'`entry` è `sito`, non chiede permessi e ha al più l'icona (`Package::sito`). Lo apre il nostro Browser senza barra
dell'indirizzo, con cookie e dati suoi in `~/Library/Web/app.<id>.*`, tolti quando l'app si cancella. La scheda mostra
il sito vero, perché il nome lo sceglie il sito.

Limiti: un manifest aggiunto da uno script non si vede; le icone WebP e ICO restano la tessera con l'iniziale; chi vuole
una protezione sui contenuti (DRM Widevine, come Spotify) non suona.

## 7. Dove sta nel codice

| Parte | Dove |
|---|---|
| Formato, verifica, `Origin` ed estensioni (`no_std`) | `pkg/` |
| Creare e leggere pacchetti | `devtools/src/hpk.rs` (`hdev hpk`) |
| App installate: registro, `sync` fra cartelle e disco, `set_strato` | `desk/src/pacchetti.rs` |
| Scheda Installa | `desk/src/apps/installer.rs` |
| Finestra di un'app isolata e ganci col kernel (`Hooks.load(&Pacco)`) | `desk/src/apps/iso.rs` |
| Avvio in ring 3, quattro app installate aperte insieme | `x86/kernel/src/user.rs` (`iso_load`) |
| Disco: `/Applications/<id>.hpk`, Cestino in `/Applications/.Trash/`, dati in `/Library/Application Support/<id>/` | `x86/kernel/src/kfs.rs` |

Sul disco il nome è sempre `<id>.hpk`, qualunque sia l'origine. All'avvio il kernel legge ogni pacchetto per averne la
descrizione, poi lascia libera la memoria: i byte si rileggono solo per aprire l'app.

**Strati di compatibilità.** Il kernel chiama `pacchetti::set_strato(Origin::Linux)` quando sa far partire quelle app;
prima si rifiutano già all'installazione, con le parole giuste. `Pacco.origin` dice a `iso_load` quale strato usare.

Su GBA (288 KB) niente pacchetti: le app sono cartucce.

## 8. Prove

- `cargo test` in `pkg/`, `devtools/`, `mk/`, `desk/` (`pacchetti::prove`, `installer`, `app_installate_nell_indice_e_nel_cestino`).
- Nel kernel: `KERNEL_FEATURES=hpk-test bash x86/scripts/build.sh && bash x86/scripts/test-hpk.sh` (installa, riavvia,
  mette nel Cestino, riavvia). La funzione `hpk-test` porta due pacchetti di prova in Download e non sta nelle versioni pubblicate.
- Tavole: `cargo run --release --example preview -- 1280 800 DIR installa`.

## 9. Manca

- App di altri da scaricare: oggi non ce ne sono, e ogni sviluppatore va autorizzato con `hdev hpk sign-root`.
- Avvio su ARM64: la scrivania installa e mostra, il gancio che fa partire i pacchetti c'è solo su x86-64.
- Compressione, e la versione 2 per le app di HaikuOS (oggi fino a 32 MB).
- Prova su un PC vero e misura del tempo di verifica sui computer lenti di Ivan (Nexus 7, MacBook 2019).
