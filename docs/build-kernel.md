# Compilare e provare il kernel x86

Nell'ambiente cloud (Ubuntu, Rust stable) il kernel compila e parte in QEMU con questi passi:

```sh
apt-get update && apt-get install -y qemu-system-x86   # nasm, objcopy, python3 ci sono già
cd x86
bash scripts/build.sh          # ~3 min, crea build/haikuos.img
bash scripts/test-qemu.sh      # avvia in QEMU headless e verifica le righe [ok]
```

Mentre si lavora, `CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 bash scripts/build.sh` ci mette 1 minuto.
Gli altri `x86/scripts/test-*.sh` si lanciano allo stesso modo dopo `build.sh`.
Senza `apt-get update` prima, `apt-get install` non trova `qemu-system-x86`.

## Quanto può essere grande

- **In memoria** codice, dati, bss e stack devono finire entro 76 MB (`linker.ld` si ferma prima di fare un kernel più grande): fin lì arrivano le
  pagine da 4 KB della protezione W^X (`NPT` in `paging.rs`), e nella ISO più in su c'è il loader. Il 23/12/2026 si arriva a 41 MB.
  Sopra, a indirizzi fissi: firmware 80, microcodice e poi buffer video 96, archivio d'installazione 132, heap grande 160-320 (dietro, sulla chiavetta live, il microcodice per l'installer).
- **Sul disco di prova** (non compresso) il file ha 44 MB (`mkimage.py`), e oggi ne usa 30.
- **Nella ISO, sul disco installato e negli aggiornamenti** `kernel.bin` è compresso (`lz4 -l`, in `mkiso.sh`) e il loader lo scioglie:
  30 MB diventano 17. I firmware delle schede (`nvfw.tar`) stanno in 15 MB (`FW_MAX` in `loader.asm` e `mem.rs`), a 80 MB di memoria; il 28/12/2026 ne usano 14, quindi per altre schede va prima allargato il posto. Gli aggiornamenti (`slot.tar`) pesano la somma: oggi 26 MB, e i sistemi installati prima del 22/12 ne scaricano al massimo 32.
  Chi aggiunge dati al kernel non deve fare niente; i file grossi conviene comunque metterli già compressi (come `officina-x86_64.gz`).

## Virgola mobile e registri vettoriali

Dal 22/12/2026 il kernel usa SSE2 come ogni programma a 64 bit. Prima ogni conto con la virgola era una chiamata di funzione.
Stesso codice e stesso livello di ottimizzazione, un core Xeon a 2,1 GHz, prima e dopo:

| Lavoro | Prima | Dopo |
|---|---|---|
| 5 s di MP3 | 674 ms | 22 ms |
| 5 s di Opus | 138 ms | 6 ms |
| JavaScript, conti con la virgola | 226 ms | 138 ms |
| Pagina di Wikipedia, da zero | 39 ms | 26 ms |
| Scrivania: aprire un'app | 6,9 ms | 4,9 ms |
| Copiare 64 byte | 72 cicli | 4 cicli |
| Copiare 5 KB non allineati | 366 cicli | 119 cicli |
| Peso del kernel | 20,2 MB | 19,7 MB |

- **Bersaglio nostro**: `x86/kernel/x86_64-haikuos.json`. È quello di serie dei kernel, che però vieta SSE anche a `core`: perciò `core` e
  `alloc` si compilano insieme al kernel (`kernel/.cargo/config.toml`). Servono `rust-src`, che rustup scarica da solo
  (`kernel/rust-toolchain.toml`), e `RUSTC_BOOTSTRAP=1`, che mette `build.sh`: per un `cargo check` a mano va scritto davanti.
- **La regola**: ogni ingresso in assembly che chiama Rust salva i registri vettoriali con `fpu_in!` e li rimette con `fpu_out!`
  (`kernel/src/fpu.rs`). Vale per eccezioni, interruzioni, chiamate delle app e dei programmi Linux e Windows. Chi incrementa un
  contatore e basta, senza Rust, non ne ha bisogno. Un blocco `asm!` che usa `xmm` lo deve dichiarare (`out("xmm0") _`).
- **AVX** è acceso su ogni core se la CPU lo ha (`fpu::avx()`): una funzione può usarlo con `#[target_feature(enable = "avx2")]`
  dopo averlo chiesto a `profile::simd()`.
- **Copie di memoria**: `memcore/src/bytes.rs` al posto di quelle del compilatore, che avviavano `rep movs` anche per 8 byte.
- **Prova**: `scripts/test-fpu.sh`. Con la feature `prova-fpu` il kernel sporca apposta i registri a ogni ingresso; tolto un ripristino alla
  volta, in otto punti, la prova fallisce sempre.
