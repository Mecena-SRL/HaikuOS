# Formato pacchetto nativo HaikuOS (`.hpk`)

Stato: proposta (15/12/2026); passi 1-3, 5 e 6 fatti (crate `pkg/`, comando `hdev hpk`, `pkg::install`, app Installa), passo 4 in parte (21/12/2026). Ivan decide filosofia e linguaggi; i dettagli sotto li ho scelti io.

## 1. Idea in breve

Un file `.hpk` è un pacchetto firmato che contiene un'app: manifest, file, permessi richiesti.
Si installa con un wizard nella scrivania, si disinstalla cancellando una cartella. Niente script
che girano nel sistema, niente dipendenze risolte (v1).

Perché così: un `.deb` ha script, dipendenze e prende il sistema intero. Qui ogni app è un programma
utente in ring 3/EL0 (sandbox, [app-sandbox.md](app-sandbox.md)) con permessi scritti nel manifest,
quindi installare non può cambiare il sistema.

## 2. Formato

Contenitore semplice, senza compressione in v1 (la compressione arriva con il decompressore del
[layer di compatibilità](compat-layer.md), fase 2).

```
HPK1                      magic, 4 byte
u32 versione_formato      = 1
u32 lunghezza_manifest
manifest                  testo TOML (vedi sotto)
u32 numero_file
per file: percorso, u64 dimensione, sha256, u32 flag (eseguibile)
dati dei file, in ordine
firma Ed25519             64 byte, sul SHA-256 di tutto ciò che precede
catena certificato        chiave dello sviluppatore + firma della chiave radice HaikuOS
```

Regole di lettura (come `debpkg`): percorso assoluto, `..`, componenti vuote o tipo sconosciuto
rifiutano **l'intero pacchetto**. Nessun link simbolico. Limiti: 64 MB per file, 256 file, manifest 16 KB.

## 3. Manifest (`haiku-package.toml`)

```toml
id = "org.esempio.note"        # nome unico, stile dominio inverso
name = "Note"                  # nome visibile
version = "1.2.0"
arch = ["x86_64", "aarch64"]   # oppure "any" per dati o giochi
entry = "bin/note"             # ELF64 da lanciare
caps = ["input", "fs-docs"]    # permessi chiesti (stessi bit della nota ELF `Haiku`)
quota = { threads = 1, ram_kb = 4096, vram_kb = 0 }   # chiesta al monolite, non garantita
icon = "icona.svg"
```

Ogni `caps` non in `FREE` (schermo, tastiera) si chiede all'utente nel wizard e si salva in
`/Library/Permissions`, come già fa `desk/src/perms.rs`.

## 4. Strumento di creazione (`hdev hpk`)

Dentro `hdev` (host, `devtools/`), i semi segreti sempre da stdin:

- `hdev hpk build <cartella> <out.hpk> <catena> [target-cargo]`: legge `haiku-package.toml`, mette nel
  pacchetto tutti i file della cartella (tranne nascosti, `target`, `src`, `Cargo.*`, `build.rs`), firma.
  Con `target-cargo` prima compila (`cargo build --release --target …`) e il binario diventa `entry`.
- `hdev hpk info <file.hpk> [radice]`: manifest e file; con la chiave radice verifica anche tutto.
- `hdev hpk sign-root <chiave-sviluppatore>`: la radice firma uno sviluppatore; esce la catena da usare in `build`.
- `hdev pubkey`: chiave pubblica di un seme (c'era già).

Esempio: `echo $SEME_DEV | hdev hpk build note/ note.hpk dev.catena x86_64-unknown-none`.

## 5. Installazione: il wizard

Un'app nella scrivania «Installa», con lo stile «Carta e luce»:

1. **Apri:** doppio clic sul `.hpk` o «Apri con Installa».
2. **Verifica:** firma, catena e digest. Mostra chi ha firmato. Pacchetto non firmato: rifiutato in v1.
3. **Permessi:** un interruttore per ogni permesso chiesto. Quelli di sistema (`FREE`) sono già attivi;
   gli altri partono spenti, come in Impostazioni → Privacy e permessi.
4. **Dove:** `~/Applications` per l'utente (default, nessuna password). `/Applications` per tutti
   richiede la conferma amministratore già prevista da Monolite/Accounts.
5. **Installa:** scrive in una cartella temporanea, controlla i digest, poi rinomina in un colpo solo.
   Se qualcosa fallisce, il pacchetto è rimosso e l'installazione torna com'era.
6. **Fine:** «Apri» o «Chiudi». L'app compare nel menu Applicazioni.

**Senza installare (standalone):** al doppio clic il wizard offre anche «Apri». Stessa verifica e stessi
permessi, poi l'app parte nella sandbox leggendo i file dal pacchetto, ovunque sia (chiavetta, Download).
Non copia niente e non entra nel menu. Permessi e dati (`~/Library/Apps/<id>/`) restano legati all'`id`,
quindi valgono al prossimo avvio e se poi la si installa.

Disinstallazione: stessa app, elenco «Installate», cancella la cartella e i permessi salvati.

## 6. Sicurezza

- Chiave radice HaikuOS fissata a compilazione (come `HAIKU_RELEASE_PUBKEY` in `updfetch`).
  Le chiavi degli sviluppatori sono firmate dalla radice; senza catena, niente installazione.
- Nessuno script di installazione. Tutto ciò che serve (file, icone, dati) sta nel pacchetto.
- L'app installata parte con il minimo (come ogni app in sandbox) e cresce solo con i permessi concessi.
- Aggiornamento di un'app: stesso `id`, versione più alta, stessa chiave di sviluppatore. Se cambia
  chiave, il wizard lo mostra come nuova app.

## 7. Dove sta nel codice (previsto)

| Parte | Dove | Note |
|---|---|---|
| Lettore/verifica `no_std` | `pkg/` (`haiku-pkg`, **fatto**) | Condiviso da kernel e installer; `pack` con la feature `alloc` |
| Strumento `hdev hpk` | `devtools/src/hpk.rs` (**fatto**) | std, solo sull'host |
| Wizard | `desk/src/apps/installer.rs` (**fatto**) | App della scrivania, come le altre |
| Permessi | `desk/src/perms.rs` | Già esistente |

Su GBA (288 KB) niente wizard: le app sono cartucce, non servono `.hpk`.

## 8. Passi di implementazione

1. **Fatto:** crate `pkg/` con lettore/verifica `.hpk` (`no_std`), test: magic, percorso invalido, firma errata, digest errato. Nessun I/O.
2. **Fatto:** parser del manifest TOML minimo (`pkg/src/manifest.rs`: solo chiavi sopra; campi ignoti o ripetuti = errore). 6 prove in `pkg/tests/hpk.rs`; compila `no_std` per x86-64 e aarch64.
3. **Fatto:** `hdev hpk` (`devtools/src/hpk.rs`) con `build` (anche con cargo), `info`, `sign-root`; prova su pacchetto creato e riletto, e a mano con l'ELF vero di `apps/ciao`.
4. **In parte:** catena di firma. Fatti `sign-root`, controllo della catena in `pkg/` e `pkg::root_key()` (`HAIKU_PKG_ROOTKEY` a compilazione). Manca: generare la chiave radice vera e tenerla nei secret GitHub, come la chiave degli aggiornamenti.
5. **Fatto:** installazione transazionale (`pkg/src/install.rs`, feature `alloc`): `install` scrive in `<base>/.<id>.new`, sposta la vecchia in `.<id>.old`, rinomina; aggiornamento solo con versione più alta e stessa chiave di sviluppatore; `uninstall`. Il disco è il tratto `Store` (adattatori per Kintsugi e `desk` nel passo 6). Prova con disco finto che fa fallire ogni singola operazione: il disco resta identico a prima.
6. **Fatto (senza «Apri»):** app «Installa» in `desk/src/apps/installer.rs` (`AppKind::Installer`, si apre col doppio clic su un `.hpk`): Verifica → Permessi (interruttori, salvati in `perms.rs` con l'`id`) → Dove (solo per me; «per tutti» solo se la persona è amministratore) → Fatto, o Errore con il motivo. `FsStore` adatta l'albero di `desk` al tratto `Store`. Anteprime: `cargo run --release --example preview -- 1280 800 DIR installa`. Sicurezza (21/12): password della persona prima di installare (`Req::Unlock`), Continua/Installa si armano dopo 700 ms su ogni schermata (niente clic per sbaglio o da un'altra finestra), impronta dello sviluppatore a 16 cifre, avviso per i permessi delicati (rete, scrittura, fotocamera, background, altre app), pacchetto verificato di nuovo al momento di scrivere. Poi (21/12): «Aggiornamento da X a Y» e «Stesso sviluppatore di prima», sviluppatore «già conosciuto» (ha altre app installate) o «nuovo per te» (in rosso caldo), aggiornamento vecchio o di un altro sviluppatore fermato già alla verifica, permessi concessi prima restano accesi, «Mostra i file», Invio/Esc. Manca: «Apri» senza installare (serve avviare un ELF dal pacchetto nella sandbox, passo 8), scrittura su Kintsugi nel kernel.
7. Permessi: collegare l'interruttore allo stesso store di `perms.rs`; test che un permesso spento blocchi la chiamata.
8. Menu Applicazioni legge `~/Applications` e `/Applications`; voce «Installate» per disinstallare.
9. Prova in QEMU x86-64: installare un `.hpk` di prova (app «Ciao» già in `apps/ciao`), avviarla, disinstallarla.
10. Prova aarch64 con la stessa app (`arch = "aarch64"`).
11. Decompressione (fase 2 del layer di compatibilità) per pacchetti compressi.
12. Conversione `.deb` → `.hpk` come strumento separato, solo se serve (non nel formato).

## 9. Da verificare

- Dimensione del verificatore nel kernel (quanta memoria occupa SHA-256 + Ed25519 su 64 MB).
- Tempo di verifica sui computer lenti di Ivan (Nexus 7, MacBook 2019): da misurare.
