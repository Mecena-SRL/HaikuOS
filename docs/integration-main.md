# Integrazione dei rami CPU, GPU, media e Office

- `mk/`, `hgpu/`, `fusion/` e i driver x86 incorporano la base CPU/GPU
  e l'esecuzione virgl del resize e del compositing FP32. Virgl in QEMU con
  llvmpipe verifica il percorso, non è un driver nativo per una GPU fisica.
- `media-gpu/` e `prisma/` sono SDK Rust separati dal kernel. OpenEXR
  scanline ZIP/ZIPS è nativo. Il test di interoperabilità FFmpeg su host
  non attiva decoder video H.264/H.265/ProRes su HaikuOS.
- `desk/` è il desktop avviabile: Carta, Griglia, Scena e Server sono
  disponibili, con i limiti di formato in [Carta e suite Office](carta-office-ui.md).
- Il codice della suite creativa del ramo #564 è preservato in `suite/`
  e nella variante `creative-desk/`, isolata dal kernel. La variante è
  un'anteprima su host, non un secondo desktop installabile; non
  comprende la nuova integrazione Office. Contiene le app e le fixture
  originali, mentre Prisma proviene dallo stesso albero del ramo
  grafico. La versione che collegava tutto il desktop creativo e la
  pompa audio al kernel superava i limiti del loader x86. Non è attiva
  nell'immagine standard. I [manuali creativi](manuali/README.md)
  descrivono questa variante, non l'immagine avviabile.
- Il prototipo installer #550 è separato e non viene attivato qui.

## Riproduzione

```sh
cargo test --locked --manifest-path mk/Cargo.toml
cargo test --locked --manifest-path hgpu/Cargo.toml
cargo test --locked --manifest-path fusion/Cargo.toml
cargo test --locked --manifest-path media-gpu/Cargo.toml
cargo test --manifest-path office/Cargo.toml
cargo test --manifest-path desk/Cargo.toml --test office_workflows
cargo test --manifest-path suite/Cargo.toml
cargo test --manifest-path creative-desk/Cargo.toml --tests
KERNEL_FEATURES=virgl-resize-test bash x86/scripts/build.sh
bash x86/scripts/test-virgl-resize.sh
VIRGL_CPU_ONLY=1 bash x86/scripts/test-virgl-resize.sh
```
