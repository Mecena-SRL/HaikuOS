# API GPU di HaikuOS: la lingua dei programmi GPU

> Decisione di Ivan (02/12/2026): i programmi GPU si scrivono in una **lingua nostra dentro Rust**, non in SPIR-V né in GLSL. SPIR-V potrà arrivare dopo, come traduttore verso la nostra lingua. Crate: `hgpu/` (`haiku-gpu`).

## 1. Perché una lingua nostra

- **Un solo programma, tutti i backend.** Lo stesso programma gira sulla CPU (interprete), su virgl (TGSI) e, in futuro, sulle GPU native. Ogni backend è un traduttore.
- **Rust, non un altro linguaggio.** Il programma si costruisce con funzioni Rust (`p.add`, `p.mul`, ...). Niente compilatore esterno, niente testo da analizzare nel kernel.
- **Piccola e controllabile.** Tutte le operazioni sono note. `check` rifiuta i programmi rotti prima di usarli.

## 2. La lingua

- **Registri** a 32 bit (`R`), virtuali: ogni traduttore li porta su quelli veri. Ogni operazione ne crea uno nuovo; `set` ricopia un valore (variabili che cambiano in un ciclo). Non si risparmiano: li riusa l'ottimizzatore.
- **Operazioni** (`hgpu/src/op.rs`): `Un(op, d, a)`, `Bin(op, d, a, b)`, `Tri(op, d, a, b, c)`. Il tipo sta nell'operazione: quelle con `F` sono in virgola mobile a 32 bit, quelle con `I` interi con segno, le altre interi senza segno o bit. Ci sono aritmetica, resti, confronti (`!0` vero, `0` falso), scelta (`sel`), minimi e massimi, bit, conversioni, arrotondamenti, radice, reciproco, 2^x, log₂, seno, coseno, mezzi float.
- **Un solo significato.** Ogni operazione è scritta una volta in `eval`: la usano l'interprete e le prove dei traduttori. La matematica (`hgpu/src/math.rs`) è scritta sopra il tratto `Calc`: la stessa funzione fa il conto sulla CPU o scrive le operazioni in un programma, per le schede che non hanno l'istruzione. I bit sono gli stessi.
- **Precisione.** Somma, differenza e prodotto in virgola mobile sono esatti (arrotondati al più vicino) ovunque. Divisione, radice, `fmad` e le funzioni possono cambiare negli ultimi bit da una scheda all'altra.
- **Valori del filo**: `gid` (indice nel lavoro intero), `lid` (posto nel blocco), `group` (indice del blocco). Fili per blocco: `block`, 64 di base, al massimo 1024. Il lancio arrotonda i fili al blocco intero e può cominciare da un filo qualsiasi multiplo del blocco (`cpu::range`).
- **Memoria**: 8 buffer (`load`/`store`) e la memoria del blocco (`gload`/`gstore`, `Program::group` parole, a zero all'inizio di ogni blocco). Indirizzi in byte allineati a 4. Atomiche: `atom` (somma, bit, minimi, massimi, scambio) e `cas`. `barrier` fa incontrare tutti i fili del blocco.
- **Parametri** del lancio: 32 parole (128 byte, il minimo di Vulkan).
- **Controllo**: `begin_loop`/`break_if`/`next_if`/`end_loop`, `begin_if`/`begin_else`/`end_if`, annidamento fino a 16.
- **`Program::code`** controlla tutto e dà un `Code`, l'unica forma che interprete, traduttori e driver accettano: registri, buffer e parametri nei limiti, rami chiusi, barriere solo dove tutto il blocco fa la stessa strada (anche dentro un ciclo, se la condizione è uguale per il blocco), e **nessun registro letto prima di essere scritto** (su una scheda vera ci troverebbe i dati di un altro programma).
- Interi a 64 bit: coppie di registri, con aiuti pronti (`kernels::mul64`, `xorshr64`, `add64`).

- Due buffer legati alla stessa memoria: attraverso l'uno non è detto che si veda ciò che si è scritto attraverso l'altro. I bit di un NaN cambiano da un processore all'altro.

Esempio: `out[gid] = gid * 2`.

```rust
let mut p = Program::<16>::new();
let g = p.gid();
let (two, four) = (p.konst(2), p.konst(4));
let v = p.mul(g, two);
let at = p.mul(g, four);
p.store(0, at, v);
```

## 3. Backend

| Backend | Dove | Stato |
|---|---|---|
| CPU (interprete) | `hgpu/src/cpu.rs` | Riferimento, tutte le operazioni. Budget di 16 M operazioni per filo: un ciclo infinito dà errore, non blocca. |
| virgl (TGSI) | `hgpu/src/tgsi.rs` | Testo TGSI in un buffer dato dal chiamante. Usato dal driver virtio-gpu. Non accetta minimi e massimi atomici con e senza segno sulla stessa memoria (virglrenderer le dà un tipo solo). |
| NVIDIA Maxwell e Pascal | `hgpu/src/sm50.rs` | Interi, confronti, somma e prodotto in virgola mobile, buffer, cicli e condizioni. Il resto risponde `Unsupported`. |
| Altre GPU native | — | Un traduttore per famiglia, nel lavoro sui driver (`docs/gpu-driver.md`). |

Il kernel traduce i programmi all'avvio, mai nel percorso dei comandi.

**Ottimizzatore** (`hgpu/src/opt.rs`, `tune`): ogni traduttore gli dice che cosa sa fare la sua scheda (`Target`) e riceve un programma con gli stessi risultati, circa metà delle operazioni e pochi registri. Conta subito le costanti, toglie doppioni e rami mai presi, cambia le divisioni per una costante in prodotti, porta fuori dai cicli ciò che non cambia, scrive con le operazioni di base quelle che la scheda non ha. Lo sfondo della scrivania passa da 38 a 24 KB di TGSI.

**Forme dei valori** (`hgpu/src/shape.rs`): senza eseguire il programma si sa quali valori sono uguali per tutti i fili, quali crescono di un passo fisso e tra quali limiti stanno. `uses` dice per ogni buffer se il programma lo legge, se il filo `g` scrive solo il suo pezzo (`Uso::Suo { passo }`: più schede possono dividersi il lancio) o se scrive ovunque.

**Prove**: `hgpu/tests/caso` genera programmi sempre validi (tutte le operazioni, rami, cicli, barriere, atomiche). 600 passano dall'ottimizzatore con gli stessi bit; 340 danno gli stessi risultati anche su virglrenderer 1.0 con llvmpipe. Da lì tre trappole di virgl, risolte nel traduttore: ignora `CONT`, numera i buffer da quello più basso dichiarato, lascia nella memoria del blocco i dati di prima.

## 4. Primo uso: il calcolo di prova di fusion

`kernels::splitmix_sum` è il lavoro di prova di fusion (splitmix64) scritto nella lingua: 76 operazioni. Ha sostituito lo shader TGSI scritto a mano in `virtio/src/virgl.rs`.

- Sull'host, l'interprete dà le stesse somme di `haiku_fusion::unit_value` (test `splitmix_come_fusion`).
- In QEMU con virgl, il driver traduce il programma all'avvio e la GPU dà la somma corretta (`x86/scripts/test-virtio-gpu.sh`, quarto avvio).

## 5. Secondo uso: lo sfondo della scrivania sulla GPU

Profilo della scrivania (host, 2560×1600, due finestre aperte): lo **sfondo dinamico** è il 78% delle istruzioni del disegno, le finestre il 16% (vetro smerigliato e ombre). Lo sfondo si rigenera ogni mezz'ora e a ogni cambio di risoluzione.

`desk/src/art_gpu.rs` è lo stesso sfondo (`art::wallpaper`) scritto nella lingua: un filo per pixel, 720 operazioni, circa 24 KB di TGSI dopo l'ottimizzatore. La scrivania riceve un generatore esterno (`Desk::set_wall_gen`); il kernel le dà `vgpu::wallpaper`, che usa la GPU se c'è il 3D virgl, altrimenti la CPU.

- I pixel sono **uguali** a quelli della CPU: test sull'host (5 misure, giorno e notte) e prova all'avvio in QEMU (160×100, giorno e notte).
- La GPU scrive direttamente nei pixel dello sfondo: una risorsa temporanea appoggiata su quella memoria, lanci da al massimo 65 535 blocchi, una copia indietro.

Misurato in QEMU (TCG; GPU dell'host = Mesa llvmpipe sulla CPU dell'host):

| Sfondo 2560×1600 | Tempo |
|---|---|
| CPU (emulata) | 2,2–3,0 s |
| GPU virgl | 0,10–0,11 s |

Il primo fotogramma della scrivania scende da 3,1–4,2 s a 1,2 s. **Da verificare** con KVM e con una GPU vera: qui la CPU è emulata e la GPU è llvmpipe.

## 6. Prossimi passi (**da verificare**)

- Risorse dell'API (dispositivi, memoria, code, linee del tempo): contratto in `docs/gpu-driver.md`, da portare su virtio-gpu.
- Il resto del disegno della scrivania: vetro smerigliato e ombre delle finestre (il 16% che resta), poi riempimenti, copie e fusioni.
- Calcolo generale: ordinamenti, compressione, ricerca.
- Traduttore SPIR-V → lingua nostra, se servirà portare programmi esistenti.

## 7. Come provarlo

```
cd hgpu && cargo test
cd desk && cargo test --lib art_gpu
cd x86 && ./scripts/build.sh && ./scripts/test-virtio-gpu.sh
```

## 8. Primo pass grafico (backend CPU di riferimento)

`haiku_gpu::render` è il primo contratto minimo per un **draw**, distinto dal linguaggio di
calcolo descritto sopra. `CpuPass` riceve dal chiamante i buffer colore RGBA8 e profondità
a 16 bit; `Texture` prende in prestito i texel. Non usa heap, dipendenze esterne o codice
`unsafe`. `draw_triangle` prende vertici già proiettati sullo schermo e implementa campionamento
al centro del pixel, ritaglio ai bordi, regola top-left, interpolazione affine di UV e profondità,
texture nearest e test di profondità. Non è ancora una API completa tipo Metal/OpenGL: non
ci sono presentazione, shader di vertice/frammento, prospettiva, blending o code applicative.

Questo pass gira **sulla CPU**: serve come fallback e come riferimento per verificare lo stesso
disegno su un futuro backend virgl. Il percorso virgl già presente resta il percorso **compute**;
questo pass non aggiunge draw hardware, un driver nativo o una prova su GPU fisiche.
Test: `cargo test --manifest-path hgpu/Cargo.toml --test render`.
Anteprima host: `cargo run --release --manifest-path hgpu/Cargo.toml --example render_ppm > triangle.ppm`.

## 9. Registrazione e invio di un pass

`haiku_gpu::commands` introduce tre fasi separate, senza heap:

1. `Recorder` prende in prestito un buffer di comandi fornito dall'app. Il descrittore del
   pass decide se conservare o inizializzare colore e profondità, indipendentemente.
2. Una texture si associa per indice nella tabella del pass. Ogni draw non indicizzato
   indica primo vertice e quantità: solo liste di triangoli complete. `finish()` rende la
   lista immutabile. `validate()` controlla ogni comando e restituisce il primo errore con il
   suo indice, prima di toccare colore o profondità.
3. Il backend legge da `ValidatedPass` i draw ordinati e le risorse risolte. Il backend
   CPU esegue in modo sincrono con `CpuPass::submit()` (oppure `execute()` con un pass
   già validato). L'esempio `render_ppm` usa il percorso registrazione → invio.

È un contratto Rust locale: gli array di risorse sono prestiti, non handle con permessi.
Non ci sono ancora ABI tra processi, comandi hardware, fence, coda asincrona, shader di
vertice/frammento o swapchain. Il backend virgl compute non è coinvolto in questo pass.
Test del contratto: `cargo test --manifest-path hgpu/Cargo.toml --test commands`.

## Precisione e pass a risoluzione indipendente

- `surface::{View, ViewMut}`: superfici prestate con dimensione e stride
  verificati. Le righe di padding non vengono lette come pixel né scritte.
- `commands::DrawPerspective`: rapporto 1/w esplicito, conservato in una
  vista parallela ai vertici e verificato prima di clear e disegno. Le UV
  sono corrette in prospettiva; z è già profondità di finestra. Clipping
  omogeneo e proiezione restano a monte. Pesi uguali usano il percorso affine.
- `composite::blit`: nearest o bilineare al centro del pixel, gain in luce
  lineare, sostituzione o Porter–Duff source-over premoltiplicato. RGBA UNORM
  16 per canale, **lineare SDR**, non f16/HDR. Il filtro dei pixel trasparenti
  non incorpora RGB estraneo all'alpha. Il blit 1:1 evita i calcoli di
  campionamento; source-over elabora due pixel per vettore su x86-64 quando
  SSE2 è abilitato nel target. Il percorso scalare resta disponibile sugli
  altri target ed è il riferimento bit per bit.
- Tutti questi sono percorsi **CPU**. Questo non aggiunge una compatibilità API
  Metal/Vulkan/OpenGL, né sposta quei pass su una GPU fisica. Il pass
  successivo del driver deve preservare lo stesso contratto.

[Riferimento source-over W3C](https://www.w3.org/TR/compositing-1/).

### Compute RGBA32F per compositing

`rgba32` contiene un pass source-over su RGBA lineare premoltiplicato.
L'IR conserva il valore float come bit binary32, con operazioni ADD/MUL
float distinte dalle operazioni intere. Il dispatch usa tre buffer distinti
da 16 byte per pixel e protegge le lane eccedenti. L'interprete CPU e la
traduzione TGSI condividono la definizione del pass; il percorso CPU diretto
accetta stride e non alloca. Le primarie comuni e la linearizzazione sono
responsabilità del chiamante. Il profilo di contratto non richiede parità
bit per bit fra driver per subnormali, eccezioni o contrazione FMA.

L'immagine opzionale `virgl-resize-test` verifica anche upload dei due
ingressi, compute, fence e readback FP32. Il caso con frazioni binarie
ha confronto esatto CPU, inclusi HDR numerico e alpha; non è una
misura di throughput né la prova di un driver fisico.

### Percorso ibrido per RGBA32F

`rgba32_hybrid::source_over` è il punto di ingresso condiviso fra la
libreria e il servizio grafico interno x86. Riceve superfici strided già
lineari; aggrega le superfici dense senza copie nel router e rispetta il
padding delle altre. Le policy sono CPU, GPU richiesta e selezione per
costo. Auto confronta il tempo stimato della CPU con il tempo critico di
GPU + CPU, includendo il costo fisso e per pixel di staging, trasferimenti
e fence. Senza dispositivo, o se la stima non giustifica il lancio, esegue
su CPU. Le stime sono del chiamante: non c'è ancora autotuning di questo
pass in produzione.

Il backend virgl x86 accoda upload dei due ingressi, compute e readback
con una fence per comando. Fra l'invio e l'attesa, la CPU elabora la
parte disgiunta. Si riusano lo shader e tre buffer di staging da 64 KiB
(fino a 4.096 pixel per batch). Nessun DMA su memoria dell'app; su errore
Auto ricalcola il batch fallito sulla CPU, senza usare un readback
parziale e senza inviare altri batch di quel lavoro al dispositivo.
Su timeout il driver ferma la coda e conserva i buffer ancora esposti
al dispositivo. Input finiti; non si promette parità IEEE bit a bit
per tutte le GPU, subnormali o contrazione FMA.

L'immagine di verifica alterna nel kernel policy CPU, mista e GPU, con
una soglia sintetica solo per esercitare entrambi i percorsi. In QEMU il
pass misto confronta 9.514 pixel contro la CPU, poi riusa gli stessi
buffer per un secondo fotogramma. La modalità CPU senza virgl verifica
la degradazione automatica quando la capacità compute manca:

```sh
KERNEL_FEATURES=virgl-resize-test bash x86/scripts/build.sh
bash x86/scripts/test-virgl-resize.sh
VIRGL_CPU_ONLY=1 bash x86/scripts/test-virgl-resize.sh
```

Questo collegamento non è un'ABI GPU per processi non fidati: manca un
servizio applicativo con quote/handle e import/export di risorse. Non
aggiunge un backend compute fisico, superfici residenti fra più pass,
distribuzione su più GPU o accelerazione dei codec.

## Backend NVIDIA Maxwell/Pascal (`sm50.rs`)

`sm50::emit(&programma, &mut parole)` dà il codice macchina per SM 5.x/6.x (GTX 1060). Ogni operazione della lingua ha la sua traduzione, divisioni comprese; i test lo eseguono in un simulatore e lo confrontano con l'interprete. Dettagli e origine in `docs/gpu-nvidia.md` (d) e `docs/mesa-sources.md`.
