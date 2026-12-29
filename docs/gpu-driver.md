# Driver delle GPU: il contratto

> Ordine di Ivan (21/12/2026): riscrivere i driver di ogni famiglia di GPU, metterli nel sistema come microkernel e far lavorare insieme schede anche diverse, in modo sincrono e asincrono. Questo documento dice che cosa ogni driver offre al resto del sistema. Le famiglie, le fonti e le licenze stanno in [gpu-famiglie.md](gpu-famiglie.md).

## 1. Chi fa che cosa

| Pezzo | Dove | Ruolo |
|---|---|---|
| Contratto | `hgpu/src/hal.rs` | Il tratto `Gpu`: memoria, programmi, comandi, linee del tempo. Uguale per tutte le schede. |
| Scheda di riferimento | `hgpu/src/soft.rs` | Le stesse regole eseguite dalla CPU. Ripiego senza GPU e confronto per i driver. |
| Prova di conformità | `hgpu/src/conform.rs` | Le stesse prove per ogni driver: sull'host, in QEMU e sulla scheda vera. |
| Traduttori | `hgpu/src/tgsi.rs`, `nv.rs`, `eu.rs`, `rdna.rs`, `ir3.rs` | Dalla nostra lingua (`docs/gpu-api.md`) alla lingua macchina di ogni famiglia: macchine virtuali, NVIDIA, Intel, AMD, Qualcomm. |
| Catalogo | `gpudrv/src/catalog.rs` | Riconosce ogni GPU: 85 famiglie, 1659 modelli PCI, NVIDIA e Mali dai registri, le ARM dal device tree. |
| Driver | `gpudrv/`, poi `x86/kernel/src/` | Registri e code di una famiglia, dietro il contratto. Ciò che le schede vere fanno tutte allo stesso modo sta in `gpudrv/src/board.rs`: una famiglia nuova scrive solo il suo `Engine`. |
| Monolite | `fusion/src/team.rs` | Più schede come una sola: tiene la fila, i permessi e divide il lavoro ([fusion-gpu.md](fusion-gpu.md)). |

Il motore grafico parla solo col contratto: non sa se sotto c'è una NVIDIA, una Adreno o la CPU.

## 2. Il contratto

- **Memoria** (`alloc`, `import`, `free`, `map`): `Heap::Local` è la memoria più veloce per la scheda, `Heap::Shared` è RAM vista da tutti e due. `import` mostra alla scheda memoria che c'è già (una finestra, un fotogramma video, i dati di un'altra scheda) senza copiarla.
- **Programmi** (`pipeline`): la scheda riceve un programma già controllato (`Code`) e lo traduce nella propria lingua.
- **Comandi** (`Cmd`): copia, riempimento, copia a righe, lancio di calcolo, barriera, orologio, schermo. Un lancio ha un inizio e un numero di fili: dividerlo tra due schede vuol dire farne due. In `DispatchUpTo` quanti blocchi lanciare lo dice una memoria, tre parole scritte da un lancio di prima (blocchi, 1, 1, come le vogliono tutte le schede), mai più di `threads`: chi non lo sa fare lancia tutto (`Cmd::plain`), e i blocchi in più li ferma il programma.
- **Linee del tempo** (`Lines`, `Point`): numeri in RAM che crescono e basta. È la forma dei semafori di Vulkan, delle fence di DirectX 12 e degli eventi condivisi di Metal. Sono le stesse per tutte le schede, quindi una può aspettare il lavoro di un'altra.

Regole:

1. **Niente attese.** `submit` accoda o risponde `Busy` (coda piena, o un punto da aspettare non è ancora arrivato e la scheda non sa aspettare da sola). La fila la tiene il monolite, che così può far rispettare le quote.
2. **Errori chiari.** Un errore di `submit` vuol dire che niente è partito. Un errore di `poll` vuol dire che la scheda si è fermata: il monolite rifà altrove gli invii non segnalati. Fa eccezione `Program`: un programma è uscito dai suoi buffer o girava senza fine; la scheda va avanti e il suo punto arriva lo stesso.
3. **Un punto arrivato rende i dati visibili** alla CPU e alle altre schede. Dentro la stessa coda, tra chi scrive e chi legge serve una barriera, per fasi (copia, calcolo, disegno, video).
4. **Riferimenti con generazione.** Un riferimento scaduto dà `Handle`, mai la memoria di un altro.
5. **In ordine.** I punti di una coda arrivano nell'ordine degli invii. Un invio troppo lungo dà `NoSpace`: chi lo manda lo divide.
6. **Memoria.** Quella nuova è a zero, mai i resti di un'altra app. I buffer di un lancio cominciano a multipli di 256 byte (`ALIGN`) e devono esserci almeno quelli che il programma tocca (`Code::bufs`). In una copia i due tratti non si toccano. I controlli comuni stanno in `Cmd::check`.
7. **Sonno.** Prima della sospensione (S3) `sleep`: la scheda finisce ciò che ha cominciato e si ferma. Dopo, `wake`: riparte con memorie e programmi di prima, o risponde `Lost` e il suo lavoro passa alle altre. Oggi si risvegliano le Intel e il processore; per le altre manca `Engine::wake`.
8. **Niente heap.** `Slab` (tabella con generazioni) e `Space` (spazio di indirizzi) servono a tutti i driver.

## 3. Scrivere un driver

1. Crate puro (`gpudrv/`): registri dietro un tratto, memoria e orologio da `hgpu::host::Host`, provato sull'host con una scheda finta.
   - Scheda vera (PCI o nel telefono): un `Engine` di `board.rs` (tabelle, programmi, comandi di un invio, coda) e una scheda finta che superi le tredici prove di `gpudrv/tests/banco` (`banco!`). Esempi: `amd.rs`, `intel.rs`, `nvidia.rs`, `adreno.rs`. Nel kernel bastano poche righe (`x86/kernel/src/agpu.rs`): `gpus::each` trova le schede e le mette nella federazione.
   - Macchina virtuale, che parla in un altro modo: `virtio.rs` implementa `Gpu` da solo.
2. Implementare il contratto, aggiungendo ciò che la scheda sa fare a gradi: prima `Copy` e `Fill`, poi `Dispatch`, poi il disegno. Ciò che manca risponde `Unsupported` e il monolite usa un'altra scheda.
3. Passare `conform::run`. All'avvio il kernel la ripete sulla scheda vera: se fallisce, il driver si spegne e resta lo schermo di prima. La voce «HaikuOS (grafica di base)» del menu di avvio non accende nessuna scheda vera.

## 4. Stato

| Driver | Contratto | Provato |
|---|---|---|
| CPU (`soft`): interprete, o programmi compilati su più core (`with`) | tutto tranne lo schermo | host e QEMU |
| virtio-gpu (`gpudrv/src/virtio.rs`) | col 3D virgl tutto tranne l'orologio; senza, solo lo schermo | host finto e QEMU 8.2 (2D e virgl) |
| Più schede insieme (`fusion/src/team.rs`) | tutto tranne l'orologio | schede finte, QEMU con virgl più processore |
| Intel dalla 7ª alla 12,5: Core dal 2012 al 2024, Core Ultra fino ad Arrow Lake, schede Arc A ([gpu-intel.md](gpu-intel.md)) | tutto, sullo schermo del firmware | scheda finta che esegue i comandi (27 modelli) e strumento Intel, mai su scheda vera |
| AMD dalla prima GCN alle RDNA 2: Radeon HD 7000, R7, R9 e Fury, RX da 400 a 6000, i Mac dal 2013, Steam Deck, A8 e A10 dal 2014, Ryzen dal 2000 al 9000 ([gpu-amd.md](gpu-amd.md)) | tutto, sullo schermo del firmware | scheda finta che controlla ogni passo (48 modelli), firmware veri aperti in QEMU, mai su scheda vera |
| NVIDIA Maxwell 2, Pascal, Turing e Ampere, da GTX 950 a RTX 3090 Ti ([gpu-nvidia.md](gpu-nvidia.md)) | tutto, sullo schermo del firmware | scheda finta che controlla ogni passo (18 modelli), firmware veri, mai su scheda vera |
| Adreno 320 ([gpu-adreno.md](gpu-adreno.md)) | tutto; per le altre 3xx solo il traduttore | tablet finto che controlla ogni passo (4 stati), microcodici veri, mai su un tablet vero |

Prova: `cargo test --manifest-path hgpu/Cargo.toml --test hal`.
