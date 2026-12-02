# API GPU di HaikuOS: la lingua dei programmi GPU

> Decisione di Ivan (02/12/2026): i programmi GPU si scrivono in una **lingua nostra dentro Rust**, non in SPIR-V né in GLSL. SPIR-V potrà arrivare dopo, come traduttore verso la nostra lingua. Crate: `hgpu/` (`haiku-gpu`).

## 1. Perché una lingua nostra

- **Un solo programma, tutti i backend.** Lo stesso programma gira sulla CPU (interprete), su virgl (TGSI) e, in futuro, sulle GPU native. Ogni backend è un traduttore.
- **Rust, non un altro linguaggio.** Il programma si costruisce con funzioni Rust (`p.add`, `p.mul`, ...). Niente compilatore esterno, niente testo da analizzare nel kernel.
- **Piccola e controllabile.** Tutte le operazioni sono note. `check` rifiuta i programmi rotti prima di usarli.

## 2. La lingua

- Registri a 32 bit (`R`), al massimo 96 per programma. Ogni operazione crea un registro nuovo. `set` ricopia un valore (variabili che cambiano in un ciclo).
- Interi senza segno a 32 bit, con avvolgimento. Confronti: `!0` vero, `0` falso.
- Operazioni: `konst`, `param` (16 costanti del lancio), `gid` (indice globale del filo), `add`, `sub`, `mul`, `mul_hi`, `mad`, `and`, `or`, `xor`, `shl`, `shr` (conteggio mascherato a 31), `lt`, `ge`.
- Memoria: 4 buffer, `load`/`store` a indirizzi in byte allineati a 4.
- Controllo: `begin_loop`/`break_if`/`end_loop`, `begin_if`/`end_if`, annidamento fino a 8.
- Fili per blocco: `block` (64 di base). Il lancio arrotonda i fili al blocco intero.
- Interi a 64 bit: coppie di registri, con aiuti pronti (`kernels::mul64`, `xorshr64`, `add64`).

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
| CPU (interprete) | `hgpu/src/cpu.rs` | Riferimento. Budget di 16 M operazioni per filo: un ciclo infinito dà errore, non blocca. |
| virgl (TGSI) | `hgpu/src/tgsi.rs` | Testo TGSI in un buffer fisso, niente heap. Usato dal driver virtio-gpu. |
| GPU native | — | Da fare: un traduttore per famiglia (Intel, AMD). **Da verificare** su hardware vero. |

Regole: `no_std`, niente heap, dimensioni fisse. Il kernel traduce i programmi all'avvio, mai nel percorso dei comandi.

## 4. Primo uso: il calcolo di prova di fusion

`kernels::splitmix_sum` è il lavoro di prova di fusion (splitmix64) scritto nella lingua: 76 operazioni, 66 registri, circa 3,9 KB di TGSI. Ha sostituito lo shader TGSI scritto a mano in `virtio/src/virgl.rs`.

- Sull'host, l'interprete dà le stesse somme di `haiku_fusion::unit_value` (test `splitmix_come_fusion`).
- In QEMU con virgl, il driver traduce il programma all'avvio e la GPU dà la somma corretta (`x86/scripts/test-virtio-gpu.sh`, quarto avvio).

## 5. Prossimi passi (**da verificare**)

- Risorse dell'API: dispositivi, buffer, code con fence, sopra virtio-gpu e la CPU.
- Più lavoro sulla GPU: compositore (riempimenti, copie, fusioni), poi calcolo generale (ordinamenti, compressione, ricerca).
- Tipi nuovi nella lingua quando servono: virgola mobile a 32 bit, vettori.
- Traduttore SPIR-V → lingua nostra, se servirà portare programmi esistenti.

## 6. Come provarlo

```
cd hgpu && cargo test
cd x86 && ./scripts/build.sh && ./scripts/test-virtio-gpu.sh
```
