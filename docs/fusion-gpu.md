# Più schede come una sola

> Ivan (21/12/2026): il sistema deve lavorare all'unisono e distribuire il carico su più GPU, anche diverse, in modo sincrono e asincrono.
> Stato: `fusion/src/team.rs`, acceso nel kernel x86-64 (`x86/kernel/src/gpus.rs`). Provato con schede finte sull'host e in QEMU (GPU virtuale più processore). **Mai su due GPU vere.**
> Legato a [gpu-driver.md](gpu-driver.md) (il contratto dei driver), [gpu-api.md](gpu-api.md) (la lingua) e [virtio-gpu.md](virtio-gpu.md).

## 1. Idea

Ogni scheda video sta dietro lo stesso contratto (`hal::Gpu`). `Team` ne prende quante ce ne sono, di qualunque marca, più il processore, ed è a sua volta una `hal::Gpu`: il motore grafico e la scrivania gli mandano il lavoro come se la scheda fosse una sola.

- **Lavori diversi vanno insieme su schede diverse.** È la parte asincrona: chi manda non aspetta, e quattro code separate tengono distinti i lavori che non dipendono tra loro.
- **Un lavoro solo si divide tra più schede**, in proporzione a quanto vanno davvero, se così finisce prima.
- **Nessuno aspetta il più lento.** Non è una RAID: una scheda lenta riceve poco, o niente.

Una scheda entra solo dopo la prova di conformità (`conform`). Se sbaglia resta per lo schermo e non calcola.

## 2. Come lavora

1. **Misura.** Quando entra, ogni scheda esegue un calcolo e una copia di prova: tempo di avvio, operazioni al microsecondo, byte al secondo tra RAM e scheda. Qualche millisecondo in tutto.
2. **Sceglie.** Per ogni comando stima quando finirebbe ogni scheda: ciò che ha già in fila, l'avvio, i dati da portarle, il calcolo. Vince chi finisce prima.
3. **Divide.** Si può dividere un lancio in cui ogni filo scrive solo nel suo tratto (lo dice `shape::uses`, senza eseguire il programma). La prima volta lo fa da sola la scheda migliore, così si sa quanto dura; poi si divide se si guadagna almeno il 10%. A tempi quasi uguali ogni scheda tiene i dati che ha già.
4. **Impara.** Le stime si correggono con i tempi veri. Un lancio corto non dice niente su uno molto più lungo: conta soprattutto l'attesa.
5. **Segue i dati.** Di ogni tratto di memoria sa quali copie sono buone (RAM, scheda A, scheda B) e da quale lotto. Prima di un comando porta solo ciò che manca. Un buffer che il programma riscrive per intero (`shape::fills`) non si porta affatto; un riempimento si fa dove e quando qualcuno lo legge.
6. **Aspetta solo chi serve.** Ogni scheda ha la sua linea del tempo. Un lotto parte quando sono arrivati i lotti da cui dipende, anche di un'altra scheda, senza passare dal motore.

Il monolite tiene i permessi: `grant` dice quali schede può usare chi calcola. Lo schermo resta sempre alla scheda che ce l'ha.

**Se una scheda si ferma** `poll` risponde `Lost` una volta. Le altre vanno avanti, i lavori non finiti si rifanno sulle schede rimaste. Se era quella dello schermo si torna alla VRAM VBE. Un programma sbagliato (`Program`) non ferma nessuno. Dopo una sospensione vale lo stesso per le schede che non si risvegliano.

**Se la memoria di una scheda è piena** il lavoro va a un'altra; se non basta nessuna, l'invio torna indietro intero e niente è partito.

## 3. Il processore

È una scheda come le altre (`hgpu/src/soft.rs`), coi programmi compilati in istruzioni vettoriali (`hgpu/src/jit.rs`) e divisi tra i core liberi (`jit::Prog`). Lavora in RAM, senza copie, e parte in pochi microsecondi: prende i lavori piccoli e aiuta in quelli grandi. Senza GPU riconosciute fa tutto lui.

Oggi lavora dentro l'invio, quindi riceve i lotti per ultimo, quando le altre schede sono già partite.

## 4. Limiti fisici

1. **I core di una GPU non si comandano uno per uno.** Il sistema manda comandi a una coda; li distribuisce la scheda.
2. **Ogni GPU parla la propria lingua.** Lo stesso programma si traduce per ogni marca (`hgpu/src/tgsi.rs`, `nv.rs`, `jit.rs`).
3. **Tra due GPU i dati passano dalla RAM**, sul PCIe: decine di GB/s contro centinaia della memoria della scheda. Dividere conviene quando c'è molto calcolo per byte.
4. **Una memoria video unica non esiste.** Ogni scheda ha la sua, `Team` tiene le copie in ordine.

Precedente reale: DirectX 12 *explicit multi-adapter*, con schede AMD e NVIDIA insieme in *Ashes of the Singularity* ([AnandTech](https://www.anandtech.com/show/9740/directx-12-geforce-plus-radeon-mgpu-preview/3), [PC Gamer](https://pcgamer.com/ashes-of-the-singularity-benchmark-unites-amd-and-nvidia-under-dx12sort-of)). Lì il lavoro lo divideva il gioco, a mano; qui lo fa il sistema.

## 5. Prove

**Sull'host** (`cargo test --release --manifest-path fusion/Cargo.toml`): schede finte che eseguono davvero i comandi in un tempo simulato, e fanno di proposito ciò che una GPU può fare (comandi senza barriera in ordine sparso, letture presto, scritture tardi).

| Prova | Risultato |
|---|---|
| 60 sequenze a caso, fino a 5 schede insieme | memoria uguale a quella di una scheda sola. `SEMI=1500` ne prova di più |
| Un lancio su 4 schede (velocità 10, 5, 1,7, 0,25) | 2,4 ms contro 4,0 della più veloce da sola: il 60%, il minimo possibile è il 59% |
| Due lavori che non si possono dividere, due schede uguali | tutti e due nel tempo di uno |
| Una catena di lanci sugli stessi dati | ogni scheda tiene il suo pezzo, nessuna copia |
| Una scheda 6 volte più lenta del previsto su un programma | dopo tre lanci riceve il giusto |
| Scheda che muore a metà lavoro o non si risveglia, memoria piena, permessi, schermo su un'altra scheda, programma sbagliato | come al punto 2 |

**In QEMU** (`x86/scripts/test-virtio-gpu.sh`, avvio 4): scheda virtuale 3D, una seconda senza calcolo e il processore. Lo sfondo della scrivania è uguale al pixel su ognuna da sola e con metà immagine a testa. A 2560x1600 lo calcola la GPU in 57-72 ms (120 prima di questo passo): il processore emulato è troppo lento per aiutare, e `Team` se ne accorge. Rompendo apposta la scheda a metà sfondo, l'immagine l'ha finita il processore e la scrivania è partita lo stesso.

**Da verificare:** tutto su schede vere. La prima prova utile è il MacBook Pro 2019 (Intel più AMD), quando ci saranno i due driver.

## 6. Apple Neural Engine e chip T2

**Apple Neural Engine (ANE).**
- Apple non documenta né l'ISA né l'interfaccia dell'ANE; lo si usa solo tramite Core ML.
- Esiste lavoro di reverse engineering per Linux su Apple Silicon: il driver [eiln/ane](https://github.com/eiln/ane), di una persona che ha contribuito ad Asahi Linux. Il driver non manda operazioni come "convoluzione": esegue descrittori già compilati dal compilatore di Apple. Quanto sia parte ufficiale di Asahi è **da verificare**.
- Per HaikuOS: l'ANE potrebbe essere un microkernel di risorsa per lavori di inferenza, ma solo dopo il supporto Apple Silicon e solo riusando quel lavoro (licenza **da verificare**). Non entra in una fusione di lavori generici: sa fare solo reti neurali compilate.

**Chip T2 (Mac Intel 2018–2020).**
- È un SoC separato (derivato da Apple A10, **da verificare**) con il proprio sistema, bridgeOS. Gestisce controller SSD e cifratura, audio, Secure Enclave, Touch ID, fotocamera, tastiera e trackpad interni.
- Non è un acceleratore di calcolo per il sistema: HaikuOS non può eseguirci lavoro.
- Linux ci parla con il driver [apple-bce](https://github.com/kekrby/apple-bce) (progetto t2linux): emula un controller USB (VHCI) per tastiera e trackpad e fornisce l'audio (oggi solo uscita). Nel 2025 è stato proposto nello staging del kernel ([LKML](https://lkml.iu.edu/hypermail/linux/kernel/2503.1/00657.html)); stato attuale **da verificare**.
- HaikuOS potrebbe parlarci solo nello stesso modo di apple-bce, come microkernel di periferica: **da verificare** tutto, compreso se l'SSD è raggiungibile senza passare dal T2.

## 7. Ridimensionare un'immagine a fasce

`fusion::resize` prepara un piano per ridurre o ingrandire un'immagine RGBA8 a fasce orizzontali, con una misura del ridimensionamento stesso: coda, invio della sorgente se non è locale, traffico per riga, potenza e tempo. Il percorso CPU produce i pixel senza allocazioni; `haiku_gpu::resize` ha lo stesso programma per le GPU, e il test confronta tutti i pixel. Una [prova di boot separata](virtio-gpu.md#9-resize-rgba8-attraverso-virgl) lo esegue su virgl.

Usa ancora un pianificatore suo (`fusion/src/model.rs`, lo stesso conto che `Team` fa per dividere un lancio): il passo dopo è farne un lancio normale, che `Team` divide da sé.

Misura CPU locale: `cargo run --locked --release --manifest-path fusion/Cargo.toml --example resize_4k`.

## 8. Che cosa manca

- **Processore asincrono.** Mentre calcola la sua parte il ciclo principale è fermo. Prossimo passo: lavoro sugli altri core, senza aspettare.
- **Consumi.** `Grant` ha un tetto di potenza che `Team` non guarda ancora.
- **Scelte a vista corta.** Ogni comando si decide da solo: `Team` non sa se una catena lunga ripagherebbe uno spostamento di dati.
- **Banda condivisa.** Due schede sullo stesso PCIe, o integrata e processore sulla stessa RAM, si rallentano a vicenda: oggi lo si scopre solo dai tempi veri.
- **Un risultato sbagliato in silenzio non si scopre**, dopo la prova iniziale.
