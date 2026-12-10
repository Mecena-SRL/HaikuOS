# Memoria unificata ("fusion") e scarico sulla GPU

> Stato: prototipo nel simulatore (`sim/src/fusion.rs`, `sim/src/offload.rs`), con test sull'host. Nessuna misura su hardware reale: tutti i costi sono un modello, **da verificare**.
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
- Granularità per pagina e non solo per ottavo di regione per regioni molto grandi (pesi di un LLM).
