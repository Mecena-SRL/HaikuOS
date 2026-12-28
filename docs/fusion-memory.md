# Memoria unificata ("fusion") e scarico sulla GPU

> Stato: **RAM, RAM compressa, VRAM libera e disco di scambio funzionano nel kernel x86-64** (sezione 7), provati in QEMU; su hardware vero **da verificare**. **CPU e schede usano le stesse pagine** (sezione 8). Lo scarico della sezione 5 nel kernel lo fa `Team` ([fusion-gpu.md](fusion-gpu.md)); il resto delle sezioni 2-5 descrive il prototipo nel simulatore (`sim/src/fusion.rs`, `sim/src/offload.rs`).
> Legato a [resource-microkernels.md](resource-microkernels.md) e [memory-security.md](memory-security.md).

## 1. Obiettivo

Una sola memoria per i programmi, fatta di quattro livelli:

| Livello | Cos'è | Chi lo tocca direttamente |
|---|---|---|
| VRAM | memoria della GPU | GPU; CPU solo in modo unificato (con costo) |
| RAM | memoria principale | CPU; GPU solo in modo unificato (con costo) |
| Zram | RAM con pagine compresse (LZSS) | nessuno: si decomprime al primo accesso |
| SSD | swap cifrato e compresso (`swap.rs`) | nessuno: si rilegge al primo accesso |

Ogni pagina vive in un livello. Un accesso a una pagina in Zram o su SSD la riporta in un livello veloce (fault). Quindi lo swap non è un archivio: è RAM vera, più lenta. Lo spazio garantito ai programmi è VRAM + RAM + SSD; Zram è un guadagno in più, non una promessa (la compressione dipende dai dati).

Scopo a lungo termine: far girare su macchine con memorie diverse lavori più grandi della memoria veloce, ad esempio modelli linguistici con pesi più grandi di VRAM + RAM.

## 2. Modi

- **Separato:** la CPU usa solo la RAM, la GPU solo la VRAM. Una pagina usata dall'altro migra.
- **Unificato:** CPU e GPU leggono anche l'altro livello veloce, pagando il costo del bus. La VRAM libera fa da RAM in più e viceversa: prima di mandare una pagina giù, si usa lo spazio libero dell'altro livello.
- **Costi:** `Costs::DISCRETE` (GPU su PCIe: accesso incrociato 8 volte più caro) e `Costs::UMA` (Apple Silicon, APU: RAM e VRAM costano uguale). Il modo si cambia a caldo con `set_mode`.

## 3. Apprendimento

- Ogni regione di un programma ha un'etichetta (`tag("pesi")`, `tag("texture")`, `tag("heap")`).
- Durante l'esecuzione si contano gli accessi di CPU e GPU per ottavo di regione (`CHUNKS = 8`): così si impara anche quali parti di una regione servono alla GPU e quali alla CPU.
- All'uscita il profilo di (programma, etichetta) si aggiorna con una media mobile.
- Alla volta successiva ogni parte nasce già nel livello giusto: VRAM se la GPU fa almeno il 60% degli accessi, altrimenti RAM.
- I profili si esportano e si reimportano (`export_profiles`, `import_profiles`, formato `HFP1` con CRC-32C): sopravvivono al riavvio se salvati su disco.

Risultato nel test `il_sistema_impara_dove_mettere_le_texture`: alla seconda esecuzione le texture nascono in VRAM e il costo scende a meno di un terzo.

## 4. Ribilanciamento

`rebalance(budget)`, chiamato periodicamente dal monolite, al massimo `budget` spostamenti:

1. Le pagine calde (almeno `HOT` accessi nell'epoca) che non stanno nel livello preferito dal loro uso salgono o cambiano livello veloce. Si sposta solo se c'è posto o se la vittima è più fredda: niente ping-pong.
2. Se RAM o VRAM hanno meno pagine libere della riserva, le pagine fredde (`COLD_EPOCHS` epoche senza accessi) scendono: in Zram se si comprimono bene (al massimo 3/4 della pagina), altrimenti su SSD.
3. I contatori decadono a metà: conta l'uso recente.

Regole fisse:
- Una pagina tutta a zero non occupa memoria.
- Liberare una regione azzera i frame: il programma successivo non vede dati altrui.
- Una pagina scalzata da un livello veloce, in modo unificato, va prima nello spazio libero dell'altro livello veloce.

## 5. Scarico sulla GPU (`offload.rs`)

Per ogni lavoro (riempimento, copia, fusione con alpha, rasterizzazione, matrici, ridimensionamento) il pianificatore stima:

- CPU: `unità × costo` più il ritorno dei dati se stanno in VRAM;
- GPU: `avvio + unità × costo` più l'invio dei dati se non stanno in VRAM, più il lavoro già in coda.

Regole:
- A parità (entro il 25%) vince la GPU: libera la CPU per i programmi.
- Compressione e CRC sono seriali: restano sulla CPU.
- Dopo ogni lavoro il tempo misurato corregge la stima (media mobile 3/4 vecchio, 1/4 nuovo).
- Una scelta su 16 per tipo prova l'altra strada: così un cambio (GPU più veloce, CPU carica) viene scoperto.
- La coda della GPU scende esattamente di quanto era salita (`Choice::charge_ns`), così non deriva.

Comando GPU nuovo: `Cmd::Blend` (fusione con trasparenza per il compositore), accanto a `Fill` e `Copy`.

Le superfici del compositore (sfondo, finestre) hanno un gestore proprio, con gli stessi due livelli veloci: [vram.md](vram.md).

## 6. Da verificare

- Costi reali di bus, compressione e SSD su x86-64 e ARM64.
- Dimensione della pagina reale (qui 256 byte come lo swap; su x86-64 e ARM64 sarà 4 KiB o 16 KiB).
- Accesso della CPU alla VRAM (BAR ridimensionabile) e della GPU alla RAM (memoria pinned) sui driver veri.
- Soglie (`HOT`, `COLD_EPOCHS`, 60% GPU, 3/4 per la compressione) misurate su programmi veri.
- Impronte più fini di un ottavo di regione per regioni molto grandi (pesi di un modello linguistico): durante l'esecuzione il calore è già per tratto (sezione 8), ma da una volta all'altra si ricordano solo otto parti.

## 7. Nel kernel x86-64

Motore puro in `unimem/` (test con `cargo test`), aggancio in `x86/kernel/src/unimem.rs`, prova in QEMU con `x86/scripts/test-memoria.sh`.

### Come funziona

- **Chi la usa:** tutte le app in ring 3, dalle prove d'avvio alle finestre isolate (Calcolatrice, Testo, Musica...). Prima la loro memoria veniva dall'heap, tutta subito; ora una pagina occupa RAM solo quando l'app la tocca.
- **RAM:** fino a 288 MB la usa il resto del kernel, poi fino a 1 GB c'è la riserva dei programmi Linux (`mem.rs`). La memoria unificata prende tutto quello che viene dopo, anche oltre 4 GB, fino a 64 GB; se dopo resta poco, l'ultimo quarto della riserva Linux. Sotto 288 MB prende 8 MB dall'allocatore di pagine.
- **Errore di pagina:** la CPU ferma chi tocca una pagina assente, il motore la porta in RAM e l'istruzione riparte. Vale per le app e per il kernel quando legge la memoria di un'app.
- **Chi esce dalla RAM:** algoritmo dell'orologio sui bit "usata" scritti dalla CPU. Ordine: pagina a zero (non occupa nulla), RAM compressa (LZ, al massimo 3/4 di pagina), poi il più svelto tra VRAM e disco, misurati all'avvio.
- **Più core:** tolta una pagina, gli altri core svuotano il TLB con un NMI. Arriva anche a interrupt spenti, quindi non si blocca con chi aspetta un lucchetto. Mentre il core 0 è in un programma Linux (altre tabelle, altra IDT) l'NMI non si manda: quel core svuota il TLB da sé quando torna (`away`, `back`).
  QEMU 8.2 senza KVM a volte lascia gli NMI bloccati sul core 0 dopo l'`iretq` del gestore. Li sblocca il prossimo `iretq`, di solito quello del timer; chi aspetta a interrupt spenti (`with`, `away`) con un avviso in sospeso da 1 ms ne esegue uno a vuoto (`idt::unmask_nmi`). Prova: `x86/scripts/test-nmi.sh`.
- **Letture in fila:** le pagine successive salgono in anticipo, fino a 8, se c'è RAM libera.
- **A riposo:** ogni 16 ms la scrivania misura l'uso di 64 frame, tiene libera una scorta (1/32) e sposta la RAM compressa in eccesso.

### Apprendimento

Per ogni programma e per ogni ottavo della sua memoria si conta quanto è usato rispetto alla media. Alla volta dopo le parti calde restano in RAM più a lungo e quelle fredde escono per prime. I profili stanno in `/sistema/memoria` e si rileggono all'avvio. Nel test sull'host (due parti calde, 90% degli accessi) la seconda esecuzione ha il 16% di errori di pagina in meno.

### Sicurezza

- Fuori dalla RAM ogni pagina è cifrata e firmata (ChaCha20-Poly1305), con una chiave nuova a ogni avvio e un contatore mai ripetuto. L'impronta sta in RAM: una pagina alterata, spostata o vecchia si riconosce.
- Una pagina perduta chiude solo l'app che l'aveva; il kernel legge zeri e continua.
- Ogni frame si riscrive per intero prima di darlo: nessuno vede dati altrui.
- Prima della sospensione (S3) la VRAM si svuota, perché perde il contenuto. Se non c'è posto altrove, la sospensione viene rifiutata.

### Disco di scambio

Il kernel non tocca mai un disco che non sia stato marcato apposta: `python3 x86/scripts/blk-area.py --scambio immagine START [COUNT]` scrive il marcatore nell'ultimo settore. Serve un disco NVMe o AHCI dedicato.

### Limiti

- **Un disco solo per tutto:** una partizione di scambio sul disco di sistema non si può ancora usare, perché un errore di pagina potrebbe arrivare a metà di una scrittura del file system sullo stesso disco. Serve un driver che accetti richieste annidate; poi una voce nell'app Dischi.
- **VRAM delle GPU vere:** si usa solo se la scheda dichiara quanta ne ha (VBE: QEMU, Bochs, VirtualBox). Su NVIDIA, AMD e Intel la usa solo il driver della scheda ([gpu-driver.md](gpu-driver.md)).
- **Senza VRAM libera né disco** la compressione non aggiunge spazio: si promette solo ciò che c'è di sicuro (sezione 1). Restano i vantaggi di usare tutta la RAM e di occupare solo le pagine toccate.
- **App al massimo da 16 MB** (`MAX_SPACE`): il limite è nelle tabelle delle app, non qui.
- **ARM64:** il motore compila, l'aggancio al kernel manca.
- I programmi Linux e Windows usano prima la loro riserva, poi pagine in prestito da qui (`lend`, `unlend`): stanno ferme in RAM finché non tornano, quindi non si comprimono né vanno su disco. 64 MB restano sempre alle app native.
- Il resto del kernel (heap, scrivania, file system) non sta in questa memoria.

## 8. CPU e schede sulle stesse pagine

`fusion/src/share.rs` decide, `x86/kernel/src/fusione.rs` lo unisce alle pagine (`unimem.rs`) e alle schede (`gpus.rs`). Serve ai lavori più grandi della memoria della scheda, e anche della RAM: prima di tutto i pesi di un modello linguistico.

### Come funziona

- **A tratti.** Un lavoro lavora su tratti, cioè gruppi di pagine (qualche riga di una matrice). Chi lo scrive divide il lavoro; il sistema pensa a dove stanno i dati.
- **Pagine ferme.** Per la durata del lavoro il tratto sale in RAM e non si muove (`Engine::pin`): la scheda lo legge e lo scrive lì, senza copie. Al massimo un quarto della RAM insieme. Finito il lavoro le pagine possono tornare compresse o su disco.
- **Sparse in RAM, di seguito per chi le usa.** La CPU le vede in fila; alle schede si dà l'elenco delle pagine, anche oltre 4 GB.
- **Copie nella scheda.** Se la scheda ha memoria propria, ciò che si legge resta lì finché c'è posto (tre quarti della memoria), e le pagine corrispondenti lasciano la RAM per prime. Chi è chiaramente più caldo prende il posto di chi è più freddo. A parità nessuno si muove: un modello più grande della scheda ne tiene fissa una parte. Ciò che è appena cambiato (i numeri in ingresso a ogni passo) si copia solo dopo quattro letture senza altre scritture, così non scaccia i pesi.
- **Il dato buono è sempre quello del sistema.** Quando un tratto si scrive, le copie si buttano. Se la scheda si ferma, o il PC va in sospensione, non si perde niente e il lavoro si rifà.
- **Si impara.** Per ogni ottavo della memoria di un programma si ricorda quanto lo usano le schede (`Profile::gpu`, salvato con gli altri). Alla volta dopo le parti giuste salgono al primo uso. I profili già salvati si leggono ancora.

Con una scheda che ha memoria propria lavora solo quella. Senza, lavorano insieme processore e scheda integrata sulle stesse pagine.

### Prove

| Prova | Risultato |
|---|---|
| `unimem`: pagine ferme mentre tutto il resto va e viene, a spazio pieno | nessuna si muove, nessun byte perso |
| `fusion`: matrice doppia del posto nella scheda, dodici giri | dal secondo giro metà matrice non passa più dal bus, nessun viavai |
| `fusion`: parti calde in fondo alla matrice | la prima volta si spostano 4 copie; alla seconda il 99% di ciò che può stare nella scheda è letto da lì |
| `fusion`: scritture della CPU e delle schede mescolate, scheda che si ferma | mai dati vecchi, niente perso |
| Kernel in QEMU, a ogni avvio: matrice a 8 bit da 1,5 MB per un vettore, in 768 KB di RAM | uguale al conto della CPU, con le schede del PC e con una finta che ha posto per cinque fasce su dodici |
| Lo stesso con la GPU 3D virtuale di QEMU (virgl), che ha memoria propria | uguale; 65% dei byte letti dalla copia nella scheda |
| `gpudrv`: RAM a pezzi sparsa in disordine, su una scheda virtio finta | la scheda la vede in fila |

### Limiti

- **Mai provato su una scheda vera.** In QEMU c'è la GPU virtuale. Con 128 MB di RAM il kernel non accende le schede.
- **Lo usa un solo programma:** l'app Assistente coi modelli linguistici ([modelli-linguistici.md](modelli-linguistici.md)). Le app in ring 3 non hanno ancora un modo per chiederlo.
- `fusione::run_all` manda più tratti insieme, ma aspetta la fine, al massimo venti secondi; poi risponde `Busy` e quelle pagine restano ferme finché la scheda non finisce. Il tratto dopo si potrebbe portare su intanto.
- Da disco si legge una pagina alla volta: per pesi di molti GB servono letture grandi.
- Con l'IOMMU accesa (oggi spenta) le schede vedono solo i primi 4 GB: il resto lo fa il processore.
