# API GPU di HaikuOS: la lingua dei programmi GPU

> Decisione di Ivan (02/12/2026): i programmi GPU si scrivono in una **lingua nostra dentro Rust**, non in SPIR-V né in GLSL. SPIR-V potrà arrivare dopo, come traduttore verso la nostra lingua. Crate: `hgpu/` (`haiku-gpu`). Che cosa prendiamo da Vulkan, Metal, DirectX e dagli altri, e il 3D che ne viene: [grafica-3d.md](grafica-3d.md).

## 1. Perché una lingua nostra

- **Un solo programma, tutti i backend.** Lo stesso programma gira sulla CPU (interprete), su virgl (TGSI) e, in futuro, sulle GPU native. Ogni backend è un traduttore.
- **Rust, non un altro linguaggio.** Il programma si scrive con gli operatori e le funzioni di Rust, che ne controlla i tipi. Niente compilatore esterno, niente testo da analizzare nel kernel.
- **Piccola e controllabile.** Tutte le operazioni sono note. `check` rifiuta i programmi rotti prima di usarli.

## 2. La lingua

### Come si scrive

`hgpu/src/typed.rs`: si scrive Rust, coi suoi operatori, e `Shader::write` raccoglie le operazioni.

```rust
type U<'a> = V<'a, u32>;

fn verso<'a>(a: U<'a>, b: U<'a>, t: U<'a>) -> U<'a> {
    (a * (256 - t) + b * t + 128) >> 8
}

// Ogni filo porta il suo pixel di `t` parti su 256 verso `c`, dentro il cerchio di raggio `r`.
let p = Shader::write(64, |g| {
    let ([w, r, c, t], schermo, i) = (g.params(), g.buf(0), g.gid());
    let (x, y) = ((i % w).i() - r.i(), (i / w).i() - r.i());
    g.when((x * x + y * y).u().le(r * r), || {
        schermo.put(i, verso(schermo.at(i), c, t));
    });
});
let code = p.code()?;      // controllato: è ciò che vuole un driver (`Gpu::pipeline`)
```

- Un **valore** (`V<u32>`, `V<i32>`, `V<f32>`, `V<bool>`) si copia come un numero e non cambia; ciò che cambia è una `Var` (`g.var(0u32)`, `get`, `set`).
- `if` e `for` di Rust valgono **mentre il programma si scrive**: le funzioni fanno da modelli, i cicli si srotolano. `when`, `either`, `each`, `repeat` (con `stop_if` e `next_if`) e `once` (un corpo da cui si esce prima con `stop_if`) valgono **mentre gira**.
- Memoria: `g.buf(i)` un buffer del lancio, `g.shared(parole)` quella del blocco, divisa da sé; `at`, `put`, `byte`, `atom`, `cas`. Gli indici sono
  parole; con `buf.bytes()` sono byte, multipli di 4.
- Le costanti stanno in un registro solo, scritto all'inizio: usarne una in un ciclo non costa niente.
- Chi traduce un'altra lingua (`hvk/`) apre e chiude i rami da sé: `open_if`, `open_else`, `close_if`, `open_loop`, `close_loop`; `Var::live` è il
  registro stesso, che cambia quando la variabile cambia.
- Una chiusura che riceve un valore vuole il tempo di vita scritto: il corpo si mette in una funzione `fn corpo<'a>(g: &'a Writer)`, e dentro `|x: U<'a>| …`. Con `U<'_>` Rust non lo indovina.
- Esempi veri: lo sfondo della scrivania (`desk/src/art_gpu.rs`, un terzo delle righe di prima) il motore 2D (`hdraw/src/programmi.rs`) e quello 3D (`h3d/src/programmi.rs`).

**Un programma svelto.** I fili vanno a onde (8, 16, 32 o 64 secondo la scheda): se uno solo entra in un ramo, gli altri lo aspettano. Misurato
sul motore 2D, da 334 a 144 operazioni a pixel:

- Ciò che è uguale per tutto il blocco lo trova un filo solo, prima di una `barrier`, e lo lascia agli altri nella memoria del blocco.
- Il tratto fra due `barrier` in cui si legge la memoria del blocco non deve anche scriverci: allora un indirizzo uguale per tutti dà un valore
  uguale per tutti, chi traduce lo vede (`shape::of`) e il conto si fa una volta sola per onda.
- Fra due strade `either`, non due `when` di fila. Meglio ancora la stessa strada per tutti: un rettangolo senza buco ne ha uno dove non c'è nessun
  pixel, e nessuno chiede se c'è.
- `next_if` e `stop_if` stanno bene nel corpo del ciclo. Dentro un `when` spengono i fili, ma il resto del giro si percorre lo stesso.
- Sul processore ciò che è uguale per tutto il blocco (parametri, numero del blocco, ciò che se ne ricava, la memoria del blocco dove nessuno
  scrive) si conta una volta per blocco, e un ciclo con la condizione uguale per tutti gira una volta sola: il blocco può scorrere un elenco
  comune quasi gratis. Chi non serve più lascia il giro con `next_if` alla fine del corpo, non con un `when` che lo avvolge.
- Due numeri piccoli in una parola: con un bit di guardia fra l'uno e l'altro si sommano, si sottraggono e si confrontano insieme.

### Che cosa vedono i traduttori

- **Registri** a 32 bit (`R`), virtuali: ogni traduttore li porta su quelli veri. Ogni operazione ne crea uno nuovo; `set` ricopia un valore (variabili che cambiano in un ciclo). Non si risparmiano: li riusa l'ottimizzatore.
- **Operazioni** (`hgpu/src/op.rs`): `Un(op, d, a)`, `Bin(op, d, a, b)`, `Tri(op, d, a, b, c)`. Il tipo sta nell'operazione: quelle con `F` sono in virgola mobile a 32 bit, quelle con `I` interi con segno, le altre interi senza segno o bit. Ci sono aritmetica, resti, confronti (`!0` vero, `0` falso), scelta (`sel`), minimi e massimi, bit, conversioni, arrotondamenti, radice, reciproco, 2^x, log₂, seno, coseno, mezzi float.
- **Un solo significato.** Ogni operazione è scritta una volta in `eval`: la usano l'interprete e le prove dei traduttori. La matematica (`hgpu/src/math.rs`) è scritta sopra il tratto `Calc`: la stessa funzione fa il conto sulla CPU o scrive le operazioni in un programma, per le schede che non hanno l'istruzione. I bit sono gli stessi.
- **Precisione.** Somma, differenza e prodotto in virgola mobile sono esatti (arrotondati al più vicino) ovunque. Divisione, radice, `fmad` e le funzioni possono cambiare negli ultimi bit da una scheda all'altra. `fmad` arrotonda una volta sola dove la scheda lo sa fare (Intel, AMD, NVIDIA, processori con FMA), due altrove (Adreno, gli altri processori): chi confronta coi bit dell'interprete prepara il programma per la stessa scheda (`tune`).
- **Valori del filo**: `gid` (indice nel lavoro intero), `lid` (posto nel blocco), `group` (indice del blocco). Fili per blocco: `block`, 64 di base, al massimo 1024. Il lancio arrotonda i fili al blocco intero e può cominciare da un filo qualsiasi multiplo del blocco (`cpu::range`).
- **Memoria**: 8 buffer (`load`/`store`) e la memoria del blocco (`gload`/`gstore`, `Program::group` parole, a zero all'inizio di ogni blocco). Indirizzi in byte allineati a 4. Atomiche: `atom` (somma, bit, minimi, massimi, scambio) e `cas`. `barrier` fa incontrare tutti i fili del blocco.
- **Parametri** del lancio: 32 parole (128 byte, il minimo di Vulkan).
- **Controllo**: `begin_loop`/`break_if`/`next_if`/`end_loop`, `begin_if`/`begin_else`/`end_if`, annidamento fino a 16.
- **`Program::code`** controlla tutto e dà un `Code`, l'unica forma che interprete, traduttori e driver accettano: registri, buffer e parametri nei limiti, rami chiusi, barriere solo dove tutto il blocco fa la stessa strada (anche dentro un ciclo, se la condizione è uguale per il blocco), e **nessun registro letto prima di essere scritto** (su una scheda vera ci troverebbe i dati di un altro programma).
- Interi a 64 bit: coppie di registri, con aiuti pronti (`kernels::mul64`, `xorshr64`, `add64`).

- Due buffer legati alla stessa memoria: attraverso l'uno non è detto che si veda ciò che si è scritto attraverso l'altro. I bit di un NaN cambiano da un processore all'altro.
- Senza heap c'è `Program::<N>`, lo stesso programma un'operazione per volta (`p.add`, `p.store`): lo usano i programmi piccoli di prova.

## 3. Backend

| Backend | Dove | Stato |
|---|---|---|
| CPU (interprete) | `hgpu/src/cpu.rs` | Riferimento, tutte le operazioni. Budget di 16 M operazioni per filo: un ciclo infinito dà errore, non blocca. |
| CPU (compilatore) | `hgpu/src/jit.rs`, `x86.rs` | Istruzioni vere SSE2, SSE4.1 o AVX2, tutte le operazioni, gli stessi bit dell'interprete. Per ora solo x86 a 64 bit (§4). |
| virgl (TGSI) | `hgpu/src/tgsi.rs` | Testo TGSI in un buffer dato dal chiamante. Usato dal driver virtio-gpu. Non accetta minimi e massimi atomici con e senza segno sulla stessa memoria (virglrenderer le dà un tipo solo). |
| NVIDIA da Maxwell 2 ad Ampere | `hgpu/src/nv.rs` | Codice macchina, tutte le operazioni. Provato in un simulatore, mai su una scheda vera ([gpu-nvidia.md](gpu-nvidia.md) §2). |
| Qualcomm Adreno 3xx | `hgpu/src/ir3.rs` | Codice macchina, tutte le operazioni; la divisione tra float può sbagliare gli ultimi bit. Provato in un simulatore, mai su una scheda vera ([gpu-adreno.md](gpu-adreno.md)). |
| Altre GPU native | — | Un traduttore per famiglia, nel lavoro sui driver (`docs/gpu-driver.md`). |

Il kernel traduce i programmi all'avvio, mai nel percorso dei comandi.

**Ottimizzatore** (`hgpu/src/opt.rs`, `tune`): ogni traduttore gli dice che cosa sa fare la sua scheda (`Target`) e riceve un programma con gli stessi risultati, circa metà delle operazioni e pochi registri. Conta subito le costanti, toglie doppioni (anche di conti che leggono una variabile, finché nessuno la riscrive), scritture che nessuno legge e rami mai presi, cambia le divisioni per una costante in prodotti, porta fuori dai cicli ciò che non cambia, scrive con le operazioni di base quelle che la scheda non ha. Lo sfondo della scrivania passa da 38 a 24 KB di TGSI.

**Forme dei valori** (`hgpu/src/shape.rs`): senza eseguire il programma si sa quali valori sono uguali per tutti i fili, quali crescono di un passo fisso e tra quali limiti stanno, anche in virgola mobile (`Shape::real`, con gli zeri distinti per segno: `Real` è l'intervallo, e se può non essere un numero). Con quello l'ottimizzatore toglie ciò che non cambia niente, bit per bit: un minimo già rispettato, un confronto dall'esito sicuro, un prodotto per zero o per uno; e un numero che non può uscire dagli interi si converte con un'istruzione, senza controlli. **Conviene quindi dire i limiti presto**: un `clamp` prima di `u()` costa meno che lasciare il dubbio. `uses` dice per ogni buffer se il programma lo legge, se il filo `g` scrive solo il suo pezzo (`Uso::Suo { passo }`: più schede possono dividersi il lancio) o se scrive ovunque.

`fills` dice quali buffer il programma riscrive per intero: ciò che c'era prima non va copiato.

**Prove**: `hgpu/tests/caso` genera programmi sempre validi (tutte le operazioni, rami, cicli, barriere, atomiche, righe). 600 passano dall'ottimizzatore con gli stessi bit, 900 dal compilatore per la CPU a ognuno dei quattro livelli, più 1.500 fatti apposta per chi va a blocchi (`caso/blocchi.rs`) e catene di numeri coi limiti che si toccano, zeri di tutti e due i segni compresi (`caso/numeri.rs`; `SEMI=20000` ne fa di più); 340 danno gli stessi risultati anche su virglrenderer 1.0 con llvmpipe. Da lì tre trappole di virgl, risolte nel traduttore: ignora `CONT`, numera i buffer da quello più basso dichiarato, lascia nella memoria del blocco i dati di prima.

## 4. Il compilatore per la CPU

Un sistema senza GPU riconosciuta, o con una GPU occupata, esegue gli stessi programmi in fretta, con le istruzioni migliori che la CPU ha.

- **4 o 8 fili per volta** (SSE, AVX2), un vettore. `pieces.rs` divide il programma in pezzi, `jit.rs` li scrive.
- **A righe**: ciò che è uguale per tutti si conta una volta per lancio, ciò che dipende solo dalla riga di pixel una volta per riga.
- **A blocchi**, se il programma ha barriere o memoria del blocco: ciò che è uguale per il blocco si conta una volta sola, i cicli e i rami che il
  blocco prende insieme girano una volta sola, il resto lo fa ogni vettore, un pezzo dopo l'altro. Una barriera è la fine di un pezzo e non
  costa niente. Una lettura comune si fa anche prima di sapere se qualcuno ci arriva: se è fuori posto si nota solo quando qualcuno ci arriva.
- **Un perno per i vicini.** Ciò che dipende solo da un numero letto in fila (il triangolo che ogni pixel vede) si conta una volta per tutti i fili
  dello stesso vettore, quando hanno lo stesso numero; se no, ognuno il suo. Nel motore 3D sono i piani dei colori, quasi metà dei conti.
- **Il livello della macchina** lo dice `Level::here()`, al kernel e alle app: SSE2, SSE4.1, AVX2 con FMA e F16C (moltiplica e somma in un colpo solo, float a 16 bit; una macchina
  virtuale può toglierle, e allora si scende a SSE4.1), e `Gather` se otto letture sparse con un'istruzione vanno più in fretta che una per una. Su molti Intel
  dal 2015 al 2021 una correzione di sicurezza l'ha resa lentissima: si fa una gara, 25 µs la prima volta.
- **Registri**: pezzo per pezzo, a chi fa risparmiare di più; ciò che passa da un pezzo all'altro sta nel quadro.
- **Rami**: un salto se i fili scelgono insieme, altrimenti si calcola tutto e si scrive solo dove il filo è acceso. Una variabile tiene ciò che
  avevano i fili spenti solo se uno di loro può ancora leggerla (`shape::keeps`). Non è solo un'istruzione in meno: chi è spento continua a fare conti
  su numeri qualunque, e quelli vicinissimi a zero costano al processore cento volte gli altri.
- **Memoria**: ogni accesso è controllato. Indirizzi in fila, ogni 4 byte o ogni 8, un controllo per vettore (anche se chi è il filo lo dicono il blocco e il posto nel blocco: un vettore sta sempre in un blocco solo, quando è di 8 fili o di un loro multiplo); sparsi, un controllo e otto letture insieme, o una sola se sono uguali; fuori dal buffer si legge zero, non si scrive, e il lancio dà `OutOfBounds`.
- **Cicli senza uscita**: un contatore li ferma (`Error::Budget`).
- **In un sistema** (`jit::Prog`): `new` compila e mette il codice nella `Casa` che il sistema dà, pagine che si eseguono e non si scrivono; `run` divide i fili tra i suoi core. Nel kernel la casa è `smp::Squadra`: `paging::code` (voce 509 della PML4, 2 MB in tutto, restituite con `uncode`) e i core liberi (`smp::each`). Dal ciclo principale: da un altro core i tratti si fanno uno dopo l'altro.

Misurato sull'host, un core solo:

| Lavoro | Interprete | Rust scritto a mano | SSE2 | SSE4.1 | AVX2 |
|---|---|---|---|---|---|
| Sfondo 1280×800 | 5409 ms | 101 ms | 85 ms | 61 ms | **31 ms** |
| Ridimensionare 1920×1080 → 1280×800 | 82 ms | — | 7,7 ms | 4,3 ms | **2,1 ms** |

Compilare lo sfondo costa 1 ms e dà 14–20 KB. In un emulatore senza virtualizzazione (QEMU TCG) le istruzioni vettoriali costano più di quelle semplici: lo sfondo 2560×1600 passa da 2–3 s a 10,7. Perciò il kernel la prima volta mette in gara le due strade su 160×100 pixel e tiene la più veloce (righe `[gpu] sfondo` del log).

## 5. Primo uso: il calcolo di prova di fusion

`kernels::splitmix_sum` (splitmix64) è il lavoro di prova delle schede, scritto nella lingua: 76 operazioni. Ha sostituito lo shader TGSI scritto a mano in `virtio/src/virgl.rs`.

- Sull'host, l'interprete dà le stesse somme del Rust (test `splitmix_somma_le_unita`).
- `Team` lo usa per misurare quanto va ogni scheda.
- È il lavoro della prova di conformità di ogni driver (`hgpu/src/conform.rs`): in QEMU con virgl la GPU dà gli stessi bit dell'interprete (`x86/scripts/test-virtio-gpu.sh`, quarto avvio).

## 6. Secondo uso: lo sfondo della scrivania sulla GPU

Profilo della scrivania (host, 2560×1600, due finestre aperte): lo **sfondo dinamico** è il 78% delle istruzioni del disegno, le finestre il 16% (vetro smerigliato e ombre). Lo sfondo si rigenera ogni mezz'ora e a ogni cambio di risoluzione.

`desk/src/art_gpu.rs` è lo stesso sfondo (`art::wallpaper`) scritto nella lingua: un filo per pixel, 859 operazioni, 21 KB di TGSI dopo l'ottimizzatore. La scrivania riceve un generatore esterno (`Desk::set_wall_gen`); il kernel le dà `gpus::wallpaper`, che lo manda a tutte le schede insieme, processore compreso ([fusion-gpu.md](fusion-gpu.md)).

- I pixel sono **uguali** a quelli della CPU: test sull'host (5 misure, giorno e notte) e prova all'avvio in QEMU (160×100, giorno e notte).
- La GPU scrive direttamente nei pixel dello sfondo, mostrati alla scheda con `import`: un lancio solo.

Misurato in QEMU (TCG; GPU dell'host = Mesa llvmpipe sulla CPU dell'host):

| Sfondo 2560×1600 | Tempo |
|---|---|
| CPU (emulata) | 2,2–3,0 s |
| GPU virgl | 0,06 s (0,10–0,11 finché si portavano alla scheda anche i pixel da riscrivere) |

Il primo fotogramma della scrivania scende da 3,1–4,2 s a 1,2 s. **Da verificare** con KVM e con una GPU vera: qui la CPU è emulata e la GPU è llvmpipe.

## 7. Terzo uso: il motore 2D

Tutto ciò che la scrivania disegna, vetro e ombre compresi, può farlo la scheda con quattro programmi (`hdraw/src/programmi.rs`), gli stessi pixel del processore: vedi [disegno.md](disegno.md), «L'elenco su una scheda video».

Prossimi passi (**da verificare**):

- Calcolo generale: ordinamenti, compressione, ricerca.
- Traduttore SPIR-V → lingua nostra, se servirà portare programmi esistenti.

## 8. Come provarlo

```
cd hgpu && cargo test
cd desk && cargo test --lib art_gpu
cd x86 && ./scripts/build.sh && ./scripts/test-virtio-gpu.sh
```

## 9. Il 3D

Triangoli, profondità, immagini e trasparenze si disegnano con programmi di questa lingua: `h3d/`, vedi [grafica-3d.md](grafica-3d.md).

## Precisione e pass a risoluzione indipendente

- `surface::{View, ViewMut}`: superfici prestate con dimensione e stride
  verificati. Le righe di padding non vengono lette come pixel né scritte.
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

Chi lo manda alle GPU usa il contratto comune ([gpu-driver.md](gpu-driver.md)): a scegliere e a
dividere tra schede e processore pensa `Team` ([fusion-gpu.md](fusion-gpu.md)), coi tempi misurati.
