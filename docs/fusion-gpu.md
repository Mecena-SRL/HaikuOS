# Fusion GPU: più dispositivi di calcolo come uno solo

> Stato: prototipo puro nel crate `fusion/` (`haiku-fusion`, `no_std`, solo interi, 25 test) e integrazione nel simulatore (`sim/src/fusion_gpu.rs`, 4 test). Nessun hardware reale. Tutti i numeri sono del modello e sono **da verificare**.
> Legato a [fusion-memory.md](fusion-memory.md), [machine-profile.md](machine-profile.md) (§2, §3, §6), [resource-microkernels.md](resource-microkernels.md) e [graphics-acceleration.md](graphics-acceleration.md).
> Nota: `docs/hardware-vocabulary.md` (§4) era indicato come lettura, ma su `main` non esiste. Da allineare quando arriva.

## 1. Idea

Più GPU diverse (es. una NVIDIA, una Radeon e la integrata Intel) e la CPU lavorano insieme come una sola "fusion GPU":

- il sistema **misura** ogni dispositivo: velocità, avvio, banda verso la RAM, potenza;
- dalle misure nasce una **gerarchia**, come i core veloci ed efficienti di Apple;
- il lavoro si divide **in proporzione** alla velocità misurata, in modo asincrono;
- nessuno aspetta il più lento: non è un RAID o una RAM dual channel male accoppiata, dove tutto va alla velocità del pezzo peggiore.

Un **microkernel coordinatore** (`gpu-fusion`) fa parlare tra loro i microkernel delle singole risorse. Il monolite resta com'è: solo quote e permessi.

## 2. Limiti fisici (da rispettare)

1. **I core di una GPU non sono indirizzabili dal sistema operativo.** Il sistema manda comandi a una coda; il firmware e lo scheduler interno della GPU li distribuiscono su SM, CU o EU. Il numero di unità dichiarato è solo un'informazione.
2. **Ogni GPU parla la propria lingua.** Formato dei comandi, ISA degli shader e firmware sono diversi per NVIDIA, AMD e Intel. Lo stesso lavoro va compilato per ognuna.
3. **Tra GPU diverse i dati passano dal PCIe.** Ordine di grandezza: decine di GB/s (PCIe 4.0 x16 circa 25–32 GB/s) contro centinaia o migliaia di GB/s della VRAM. **Da verificare** sui sistemi veri.

Conseguenza: la fusione realistica è **a livello di lavori**:

- lotti di calcolo indipendenti (inferenza a lotti, simulazioni, compressione a blocchi);
- tile di un'immagine renderizzata offline;
- fotogrammi o gruppi di fotogrammi offline (rendering, codifica video a segmenti);
- non dentro un singolo fotogramma in tempo reale.

## 3. Cosa è possibile e cosa no

| Possibile | Perché |
|---|---|
| Lavori divisibili in parti indipendenti | Ogni parte resta su un dispositivo; il PCIe porta solo ingresso e risultato. |
| GPU di marche diverse insieme | Ognuna ha il proprio driver e la propria coda: il coordinatore manda solo "fai le unità da A a B". |
| Precedente reale: DirectX 12 *explicit multi-adapter* | In modalità "unlinked" un'applicazione usa GPU di marche diverse, gestendo da sé lavoro e copie. Nel 2015 *Ashes of the Singularity* ha mostrato AMD e NVIDIA insieme (con rendering a fotogrammi alterni scritto dagli sviluppatori). Fonti: [AnandTech](https://www.anandtech.com/show/9740/directx-12-geforce-plus-radeon-mgpu-preview/3), [PC Gamer](https://pcgamer.com/ashes-of-the-singularity-benchmark-unites-amd-and-nvidia-under-dx12sort-of). Era una dimostrazione tecnica; l'adozione nei giochi successivi è **da verificare**. |

| Non possibile (o non sensato) | Perché |
|---|---|
| SLI/CrossFire tra marche diverse dentro un fotogramma | Servono memoria e sincronizzazione condivise a ogni passo del fotogramma; tra marche diverse c'è solo il PCIe. Anche tra GPU uguali SLI e CrossFire sono stati abbandonati (**da verificare** le date). |
| Indirizzare i core di una GPU dal sistema | Non esposti dall'hardware (§2, punto 1). |
| Una VRAM unica tra GPU | Ogni VRAM è privata. Copiare costa banda PCIe. |
| Lavori piccoli divisi | Avvio, invio e raccolta costano più di ciò che si guadagna (§6). |

## 4. Modello

Crate `fusion/` (Rust `no_std`, solo interi, nessun heap). Unità: tempo in ns, costo per unità in ps, banda in MB/s, potenza in mW, energia in µJ.

### 4.1 Dispositivo

- **Dichiarato** (`DeviceSpec`, dal microkernel di risorsa): nome, classe (CPU, integrata, discreta), unità di calcolo (solo informative), VRAM, motore di copia.
- **Misurato** (`Measure`, dalla sonda): costo per unità, avvio, banda verso la RAM (0 = memoria condivisa), banda locale, potenza.
- Costo di un'unità con `b` byte da trasferire: calcolo + `b × 10⁶ / banda` ps. Con motore di copia calcolo e copia si sovrappongono: conta il più lento.

### 4.2 Gerarchia (`levels`)

Calcolata **per ogni lavoro**, perché dipende da quanti byte passano sul PCIe:

| Livello | Regola |
|---|---|
| Prestazioni | al più 2 volte più lento del più veloce |
| Efficienza | più lento, ma meno energia per unità del miglior dispositivo prestazioni |
| Supporto | il resto: usato solo con intento `Fast` o come ripiego |

Esempio dei test: per un lavoro di calcolo (64 B per unità) le due discrete sono prestazioni, la integrata efficienza, la CPU supporto. Con 4 KiB per unità la integrata (niente copia) diventa prestazioni e la discreta media su PCIe x8 scende a supporto.

### 4.3 Divisione (`plan`)

1. **Intento:** `Fast` usa tutti i livelli; `Balanced` esclude il supporto; `Saver` usa un solo dispositivo, quello con meno energia per unità.
2. **Budget di potenza** (dal monolite): si tolgono i dispositivi meno efficienti finché la somma entra.
3. **Parti proporzionali:** ricerca binaria del tempo `T` più piccolo in cui la somma di ciò che ognuno finisce entro `T` copre il lavoro. Si prova con i k più veloci, per ogni k. Ogni dispositivo in più paga un invio in serie (`DISPATCH_NS` = 2 µs) e una raccolta (`SYNC_NS` = 20 µs). **Da verificare** entrambi.
4. **Margine:** si divide solo se si guadagna almeno il 10% sul miglior dispositivo da solo.
5. **Budget di energia** (per lavoro): se superato, si ripiega sul dispositivo più parsimonioso; se nemmeno quello basta, errore.

### 4.4 Esecuzione (`Coordinator`)

- Ogni parte va in 8 fette; al più 2 fette in volo per dispositivo. Una fetta dura almeno 2 volte l'avvio, così l'avvio della successiva si nasconde dietro il calcolo.
- Ogni fetta ha un numero di **fence**. Un risultato vale solo se la sua fence è in volo su un dispositivo sano.
- **Misure vere:** ogni risultato porta inizio e fine. La corsia si corregge subito; il modello del dispositivo piano piano (media mobile 7/8 + 1/8).
- **Furto di lavoro:** chi finisce prima prende la coda delle fette non ancora inviate della corsia che finirebbe per ultima, solo se così finisce prima. Le fette già sulla GPU non si rubano: sono nella sua VRAM.
- **Guasto** (errore, sparizione, timeout a 4 volte la stima + 200 µs): il dispositivo passa a `Down`; le sue fette in volo e non inviate tornano in un elenco orfano e le prendono gli altri. Le risposte tardive si ignorano. Nessuna unità si perde, nessuna si conta due volte (verificato con la somma dei risultati).
- **Ritorno sicuro:** dopo un guasto il `Tuner` scarta la strategia divisa; i lavori seguenti vanno su un solo dispositivo. Una nuova sonda (`probe`, es. dopo un cambio di hardware) riammette i dispositivi e riapre la divisione.

### 4.5 Scelte con il `Tuner` di `haiku-profile`

Tre manopole (`fusione-piccolo`, `fusione-medio`, `fusione-grande`, per tempo stimato del miglior dispositivo: sotto 1 ms, sotto 100 ms, oltre) con tre varianti: `Single` (base, mai scartata), `Levels`, `All`. Il modello propone, le misure confermano. Regole di machine-profile.md §3: menu finito, base sicura, esplorazione solo con gettoni del monolite, profilo congelabile.

### 4.6 Microkernel e monolite

- Manifest `gpu-fusion`: tipo GPU, ARM64 e x86-64, opzionale, dipende da `Kind::Gpu`. `mk::plan` lo attiva dopo i microkernel GPU; sul GBA si salta.
- Messaggi a coda fissa: `ToDevice::Probe`, `ToDevice::Run { seq, seed, start, end, bytes_per_unit }`; risposte `Measured`, `Done { seq, sum, start_ns, end_ns }`, `Failed { seq }`. Il coordinatore non tocca memoria o registri dei dispositivi.
- Il monolite concede solo `Grant { devices, power_cap_mw }` e i gettoni di esplorazione, e può fermare il coordinatore. Non decide come dividere.

## 5. Simulazione

### 5.1 Dispositivi (`fusion/src/simdev.rs`, valori **da verificare**)

| Id | Dispositivo | Costo per unità | Avvio | Banda verso RAM | Potenza |
|---|---|---|---|---|---|
| 0 | discreta veloce | 20 ns | 10 µs | 25 GB/s (PCIe 4.0 x16), copia parallela | 350 W |
| 1 | discreta media | 40 ns | 12 µs | 12 GB/s (PCIe 4.0 x8), copia parallela | 200 W |
| 2 | integrata | 130 ns | 8 µs | RAM condivisa, niente copia | 30 W |
| 3 | CPU (16 core) | 400 ns | 2 µs | RAM condivisa | 120 W |

### 5.2 Numeri (`cd fusion && cargo run --release --example numeri`)

| Lavoro | Veloce da sola | Fusione | Rapporto | Unità per dispositivo (0/1/2/3) | Energia fusione |
|---|---|---|---|---|---|
| calcolo, 10⁶ unità × 64 B | 20,010 ms | 11,814 ms | 59% | 586973/293386/90289/29352 | 8216 mJ |
| calcolo, 10⁵ unità × 64 B | 2,010 ms | 1,250 ms | 62% | 58756/29278/9024/2942 | 821 mJ |
| trasferimenti, 10⁶ unità × 4 KiB | 163,850 ms | 52,090 ms | 31% | 317460/152369/400129/130042 | 36408 mJ |

- **Soglia di divisione** (calcolo, 64 B per unità): fino a 4700 unità un solo dispositivo; da 4800 due (97 µs); da 16200 tre; da 56200 quattro. Per poche decine di unità vince la CPU (avvio più corto): con 10 unità la CPU, con 100 la discreta veloce.
- **Misura sbagliata** (la media va a un terzo della velocità dichiarata): con furto 18,7 ms (6 furti), senza 35,3 ms.
- **Guasti:** media che sparisce dopo 3 ms → 17,3 ms; veloce bloccata dopo 1 ms → 29,3 ms (timeout compreso). Somma dei risultati sempre corretta.
- **Energia:** fusione 8216 mJ in 11,8 ms; intento risparmio (solo integrata) 3900 mJ in 130 ms. La fusione finisce prima ma consuma più energia della veloce da sola (7000 mJ): è il prezzo del tempo.
- **Tetto di 400 W:** restano veloce e integrata (17,4 ms).
- Il caso "trasferimenti" favorisce la integrata perché il modello non conta la contesa sulla banda della RAM tra CPU e integrata (qui circa 41 GB/s su 90). **Da verificare**: probabilmente il guadagno reale è minore.

### 5.3 Test

- `fusion/` (`cargo test`): 12 test di modello e messaggi, 13 scenari (`tests/scenari.rs`): lavoro grande sotto il 62% della veloce da sola, gerarchia che cambia con i trasferimenti, lavori piccoli su un solo dispositivo, sparizione, errore, blocco con risposte tardive ignorate, tutti guasti, furto che corregge una misura sbagliata, correzione appresa nel piano successivo, permessi e potenza dal monolite, intenti, contratto `mk`, sonda che riammette.
- `sim/` (`cargo test --test fusion_gpu`): tre microkernel `gpu::Gpu` (con coda, fence e VRAM propri) più la CPU simulata. Ordine di attivazione con `resource::plan`; fusione sotto il 62% della veloce da sola; lavoro piccolo che non tocca la GPU media; il monolite ferma una GPU (`halt`) a metà lavoro e nulla si perde.

## 6. Piano verso l'hardware vero

Dopo i driver GPU di graphics-acceleration.md (fasi 2 e 3). Nessun codice nel kernel x86-64 in questa fase.

1. **virtio-gpu** in QEMU: primo backend vero del coordinatore. Due istanze virtio-gpu più la CPU per provare messaggi, fence e guasti (QEMU permette di togliere un dispositivo a caldo: **da verificare**). Senza 3D (virgl/venus) si possono dividere solo copie e riempimenti.
2. **Intel integrata** (fase 3): blitter e poi calcolo. Serve un compilatore di shader per l'ISA Intel o kernel precompilati: **da verificare** cosa si può riusare da Mesa.
3. **Sonda vera:** lavoro di prova per ogni tipo di lavoro (oggi uno solo), misura di banda PCIe e avvio con il timer di sistema, potenza da RAPL (Intel/AMD) o dai sensori della scheda: **da verificare** cosa è leggibile senza driver proprietario.
4. **Memoria:** parti piccole abbastanza da stare nella VRAM; legame con la memoria unificata (fusion-memory.md) per sapere dove stanno i dati.
5. **AMD e NVIDIA:** solo dopo Intel, e solo con firmware ridistribuibile (machine-profile.md §6.4).

## 7. Apple Neural Engine e chip T2

**Apple Neural Engine (ANE).**
- Apple non documenta né l'ISA né l'interfaccia dell'ANE; lo si usa solo tramite Core ML.
- Esiste lavoro di reverse engineering per Linux su Apple Silicon: il driver [eiln/ane](https://github.com/eiln/ane), di una persona che ha contribuito ad Asahi Linux. Il driver non manda operazioni come "convoluzione": esegue descrittori già compilati dal compilatore di Apple. Quanto sia parte ufficiale di Asahi è **da verificare**.
- Per HaikuOS: l'ANE potrebbe essere un microkernel di risorsa per lavori di inferenza, ma solo dopo il supporto Apple Silicon e solo riusando quel lavoro (licenza **da verificare**). Non entra in una fusione di lavori generici: sa fare solo reti neurali compilate.

**Chip T2 (Mac Intel 2018–2020).**
- È un SoC separato (derivato da Apple A10, **da verificare**) con il proprio sistema, bridgeOS. Gestisce controller SSD e cifratura, audio, Secure Enclave, Touch ID, fotocamera, tastiera e trackpad interni.
- Non è un acceleratore di calcolo per il sistema: HaikuOS non può eseguirci lavoro.
- Linux ci parla con il driver [apple-bce](https://github.com/kekrby/apple-bce) (progetto t2linux): emula un controller USB (VHCI) per tastiera e trackpad e fornisce l'audio (oggi solo uscita). Nel 2025 è stato proposto nello staging del kernel ([LKML](https://lkml.iu.edu/hypermail/linux/kernel/2503.1/00657.html)); stato attuale **da verificare**.
- HaikuOS potrebbe parlarci solo nello stesso modo di apple-bce, come microkernel di periferica: **da verificare** tutto, compreso se l'SSD è raggiungibile senza passare dal T2.

## 8. Limiti noti e da verificare

- Un solo tipo di lavoro di riferimento per la sonda: i costi veri cambiano per tipo di lavoro.
- Nessuna contesa modellata: PCIe condiviso tra due GPU sullo stesso switch, RAM condivisa tra CPU e integrata.
- Il tempo è simulato (`Backend::next_event`); su hardware serviranno interrupt, fence della GPU e un orologio.
- Un risultato sbagliato in silenzio non si scopre: si rileva solo un errore dichiarato o un timeout. Un controllo a campione sulla CPU è possibile, **da verificare** il costo.
- Il dispositivo CPU usa gli stessi core del coordinatore e dei programmi: con intento `Balanced` resta libero.
- Costanti (`DISPATCH_NS`, `SYNC_NS`, margine 10%, timeout, 8 fette) scelte a mano: **da misurare**.

## 9. Primo lavoro media: ridimensionamento per fasce

`fusion::resize` prepara un piano per un resize RGBA8 nearest-neighbor per
fasce orizzontali. Usa il pianificatore esistente con una misura **del resize**,
senza estrapolare dal benchmark splitmix. Per ogni backend entrano nel conto
la coda, l'upload dell'intera sorgente se non è locale, il traffico per riga,
la quota di potenza e il limite di tempo stimato. Una stima non dà garanzie
real-time. Si inviano solo backend compatibili già verificati e autorizzati.

Il percorso CPU produce i pixel senza allocazioni interne, con divisioni per
riga e un accumulatore in orizzontale. `haiku_gpu::resize` contiene lo stesso
kernel compute in Rust e il relativo encoder TGSI. Il test esegue le fasce
combinate con riferimento nativo e interprete dello shader e confronta tutti
i pixel. Una [prova di boot separata](virtio-gpu.md#9-resize-rgba8-attraverso-virgl)
esegue ora quelle fasce sul backend virgl con upload e readback. Il prossimo
passaggio è dare al servizio applicativo buffer autorizzati e riferimenti
di residenza, poi integrare le risposte nel coordinatore asincrono.

Dopo una nuova sonda del coordinatore, le strategie scartate a causa di un
guasto sono di nuovo valutabili con la nuova topologia; il budget di
esplorazione già concesso non viene aumentato.

Verifica host: `cargo test --locked --release --manifest-path fusion/Cargo.toml`.
Misura CPU locale (non un confronto con una GPU):
`cargo run --locked --release --manifest-path fusion/Cargo.toml --example resize_4k`.
