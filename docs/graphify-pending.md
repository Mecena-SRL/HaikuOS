# Da aggiornare in Graphify

Graphify non è disponibile nell'ambiente di lavoro: questo file raccoglie ciò che va riportato quando è accessibile.

- PR #222: `docs/hardware-compatibility.md` (piano per classe hardware).
- PR #223: `x86/kernel/src/pci.rs` (enumerazione PCI bus 0).
- Ramo corrente: `x86/kernel/src/ahci.rs` (rilevamento porte AHCI, solo lettura registri), `scripts/test-qemu.sh` (disco SATA di prova in QEMU).
- Ramo corrente: `x86/kernel/src/fb.rs` (limite 4K, riempimento a span), `x86/scripts/grub.cfg` (ordine modi 4K, 1080p).
- Ramo corrente: `gui/src/genicon.rs` (icone generative, cartella L0-L2, cache), `docs/vector-generative.md`, `gui/examples/gen_icon.rs`, `design/screens/gen_folder_*.png`.
- Ramo corrente: `games/gwent/` (nuovo crate, regole Gwent, render, host).
- Ramo corrente: `appeditor/` (nuovo crate, modello app/tabelle/viste, formato `.happ`, parser a regole, CLI), `docs/app-editor.md`.
- Ramo claude/project-thread-ucaf90: `apps/phone/` (app telefono, nucleo host) e `docs/phone.md`.
- Ramo corrente: `gui/src/shell.rs` (`mount_store`, `fs_dirty`), `x86/kernel/src/kfs.rs` (`load`/`save` tra `/kintsugi` e `/utente` su Kintsugi), test `gui/tests/store.rs`.
- Ramo claude/project-thread-hsgrra: `virtio/` (nuovo crate: trasporto virtio 1.x, virtqueue, comandi GPU 2D), `x86/kernel/src/vgpu.rs` (driver virtio-gpu, microkernel `gpu-virtio`, backend fusion), `x86/scripts/test-virtio-gpu.sh`, `docs/virtio-gpu.md`.
- PR virgl: `virtio/src/virgl.rs` (comandi Gallium, shader di calcolo TGSI), `x86/kernel/src/vgpu.rs` (contesto 3D, `gpu_sum`, `CpuDev`).
- Ramo claude/project-thread-khsfva: `desk/src/updates.rs` (stato aggiornamenti, `Source`, comandi WhatsApp con mittenti autorizzati), pannello "Aggiornamenti" in `desk/src/apps/settings.rs`.
- Ramo claude/project-thread-hsgrra: `hgpu/` (nuovo crate `haiku-gpu`: lingua GPU dentro Rust, interprete CPU, traduttore TGSI, `kernels::splitmix_sum`), `docs/gpu-api.md`; `x86/kernel/src/vgpu.rs` usa lo shader tradotto.
- Ramo claude/project-thread-hsgrra: `desk/src/art_gpu.rs` (sfondo nella lingua GPU), `Desk::set_wall_gen`, `art::wall_setup`; `hgpu` con divisione, confronti con segno, `mark`/`release`; `vgpu::wallpaper` e `wallpaper_selftest`.
- Ramo claude/project-thread-g3vpjs: `desk/src/keyboard.rs` (tastiera virtuale, 3 forme), `desk/examples/keyboard.rs`, `docs/tastiere.md`, `docs/revisione-telefono.md`.
- Ramo claude/project-thread-hsgrra: `desk/src/rcache.rs` (cache dei disegni su disco, RLE), `Desk::cache_save`/`cache_load`, `Thumbs::export`/`import`, `desk/build.rs` (ART_HASH); kernel `desk.rs` (cache su Kintsugi, giro delle app F12), `mem::heap_used`; `x86/scripts/test-cache-psp.sh`, `docs/render-cache.md`.
- Ramo claude/project-thread-h2s1ai: `mk/src/sandbox.rs` (sandbox app, quote dinamiche, revoca permessi), `caps` nel workspace con `Caps::without`, `docs/app-sandbox.md`.
- Ramo claude/project-thread-0ssc1r: `mk/src/ledger.rs` (quote del monolite, riserva 5-10%), `mk/src/proto.rs` (messaggi del monolite), prova all'avvio in `x86/kernel/src/main.rs` e `arm64/src/main.rs`, `docs/monolith-resources.md`.
- Ramo claude/project-thread-0ssc1r: `x86/kernel/src/smp.rs` (core secondari INIT-SIPI, trampolino 0x6000), `apic::base`, `idt::load_idt`.
- Ramo claude/project-thread-0ssc1r: `arm64/src/smp.rs` (core secondari con PSCI CPU_ON, MMU con i registri del core di avvio).
- Ramo claude/project-thread-h2s1ai: `x86/kernel/src/user.rs` (app in ring 3, `int 0x80`, guasti isolati), `paging::map_user`, GDT utente e `set_user_gate`/`set_rsp0` in `idt.rs`.
- Ramo claude/project-thread-h2s1ai: `mk/src/userland.rs` (parte comune app isolate), `arm64/src/user.rs` (app in EL0, `svc #0`), `mmu::map_user`/`sync_icache`, vettori EL0; `x86/kernel/src/user.rs` ora sopra `userland`, ripristino di IF all'uscita.
- Ramo claude/project-thread-0ssc1r: `sched/src/cores.rs` (casella di lavoro per core, `pick` per dominio e quota, `mix_work`), `smp::run`/`POOL` su x86-64 (IPI di risveglio) e ARM64 (sev/wfe), `sched_bench` all'avvio.
- Ramo claude/project-thread-0ssc1r: `idt::init_ap`/`idt::cpu` (GDT e TSS per core), `set_rsp0` per core, `smp::selftest`; `smp::run` esegue la parte del core 0.
- Ramo claude/project-thread-h2s1ai: `paging::app_space` (CR3 per app), `user::run_thread` (thread di app in ring 3 sui core di `smp::POOL`), `userland` con `PAGES`/`MAX_THREADS`/`SYS_THREAD_END`/`work`.
- Ramo claude/project-thread-h2s1ai: ARM64 `mmu::app_space`/`switch` (TTBR0 per app), `arm64/src/user.rs` con `run_thread` sui core di `smp::POOL`.
- Ramo claude/project-thread-0ssc1r: lock spin del heap in `x86/kernel/src/mem.rs` (tra core), `smp::heap_selftest`.
- Ramo claude/project-thread-h2s1ai: prelazione x86-64 (`user_preempt`/`user_timer`/`user_resume`/`run_slice`, aggancio in `apic_timer_isr`), prova `preempt_selftest`.
- Ramo claude/project-thread-h2s1ai: prelazione ARM64 (`el0_irq` al vettore 0x480, `user_irq`/`user_resume`/`run_slice`, `irq_handler` restituisce il numero, `TICK_MS`), prova `preempt_selftest`.
- Ramo claude/project-thread-0ssc1r: timer di prelazione per core (`smp::slice_timer`, vettore 49, `smp::preempt`/`PREEMPT`, `ap_slice_isr` → `user_preempt`), `run_slice` su qualunque core, `user::migrate_selftest`; lock delle pagine fisiche (`mem::with_phys`).
- Ramo claude/project-thread-h2s1ai: `haiku-elfload::parse64` (ELF64 x86-64/AArch64, `Segment.flags`), `userland::Space::load_elf`/`ciao_ok`, `apps/ciao` (prima app fuori dal kernel, `apps/build.sh` → `apps/bin/`), `user::elf_selftest` su x86-64 e ARM64.
- Ramo claude/project-thread-0ssc1r: `x86/kernel/src/elastic.rs` (quote elastiche: il registro restringe e riallarga i core di un'app mentre gira), `user::spin_code`/`spin_count`, `load`/`kill` pub(crate).
- elastic::auto_selftest: quota ristretta dal monolite con l'uso misurato (ledger::report + tick)
- arm64/src/heap.rs: heap kernel ARM64 (memcore + lock spin), prova da tutti i core
- Ramo claude/project-thread-h2s1ai: `sandbox::Screen`/`draw_with_data` (pixel di `Draw` dalla pagina dati), `userland::Windows` (finestre 64x32 nel monolite, `Monolith.win`), `apps/ciao` disegna la sua finestra.
- haiku_vram: limite VRAM per app (set_limit/alloc_as/Quota) legato al registro del monolite
