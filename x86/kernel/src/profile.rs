//! Profilo macchina sul kernel x86-64 (docs/machine-profile.md). Qui solo l'I/O: leggere CPUID e
//! PCI, misurare le varianti con il TSC, salvare il profilo su disco. Le decisioni stanno nel crate
//! puro `haiku-profile`, testato sull'host.
//!
//! Manopole:
//! - `blit`: copia di una riga dal buffer di lavoro alla scheda video (ogni quadro).
//!   0 = `copy_nonoverlapping` (base), 1 = `rep movsd`, 2 = `rep movsq`,
//!   3 = SSE2 con scritture non temporali, 4 = AVX con scritture non temporali.
//! - `fill`: riempimento di pixel nel buffer di lavoro.
//!   0 = `slice::fill` (base), 1 = `rep stosd`, 2 = `rep stosq`, 3 = SSE2, 4 = AVX.
//!
//! Le varianti 3 e 4 esistono solo se la CPU ha le istruzioni e il kernel le ha abilitate
//! (`enable_simd`); altrimenti sono segnate non disponibili e non si misurano.
use core::arch::asm;
use core::cell::UnsafeCell;

use haiku_gpudrv::catalog;
use haiku_profile::hw::{cpuid, pci as pcid, Arch, Gpu, Hw};
use haiku_profile::intent::{place, Intent};
use haiku_profile::isa;
use haiku_profile::text;
use haiku_profile::tune::{KnobId, Tuner};

use crate::console::{put_dec, puts};
use crate::storage::{Storage, PROFILE};
use crate::{blkdev, fb, mem, pci, timer};

/// Una scelta su 32 prova un'altra variante, se ci sono gettoni.
const EXPLORE_EVERY: u32 = 32;
/// Quadri tra una concessione di gettoni e la successiva (circa 10 s a 60 Hz).
const GRANT_FRAMES: u32 = 600;
/// Quadri tra due controlli per salvare il profilo cambiato.
const SAVE_FRAMES: u32 = 600;
/// Limite per variante: oltre 8 volte la base è "troppo lenta" e si scarta.
const LIMIT_X: u64 = 8;

struct State {
    t: Tuner,
    blit: Option<KnobId>,
    fill: Option<KnobId>,
    fp: u32,
    /// Gettoni (cicli TSC) concessi a ogni periodo: il 2% di un secondo.
    grant: u64,
    frames: u32,
    saved: [u8; 2],
    /// SSE e AVX abilitati da `enable_simd`.
    sse: bool,
    avx: bool,
    /// Il profilo scoperto e il nome che il processore dichiara (CPUID 0x80000002..4), per «Informazioni».
    hw: Option<Hw>,
    brand: [u8; 48],
}

struct Global(UnsafeCell<State>);
// Kernel a un solo core, senza interrupt che usano il profilo: un solo accesso alla volta.
unsafe impl Sync for Global {}

static S: Global = Global(UnsafeCell::new(State {
    t: Tuner::new(EXPLORE_EVERY),
    blit: None,
    fill: None,
    fp: 0,
    grant: 0,
    frames: 0,
    saved: [0; 2],
    sse: false,
    avx: false,
    hw: None,
    brand: [0; 48],
}));

fn st() -> &'static mut State {
    unsafe { &mut *S.0.get() }
}

fn cpuid(leaf: u32, sub: u32) -> (u32, u32, u32, u32) {
    #[allow(unused_unsafe)]
    let r = unsafe { core::arch::x86_64::__cpuid_count(leaf, sub) };
    (r.eax, r.ebx, r.ecx, r.edx)
}

/// Abilita SSE e, se la CPU ha XSAVE e AVX, anche AVX. Torna (sse, avx).
///
/// Il codice Rust del kernel è compilato senza SSE (soft-float): i registri vettoriali li usano
/// solo le varianti in assembly di questo file. Un solo core e nessun cambio di contesto: per ora
/// non serve salvarli. Con il multitasking servirà XSAVE per ogni task (docs/machine-profile.md).
fn enable_simd(max: u32, c1: u32, d1: u32) -> (bool, bool) {
    if d1 & (1 << 26) == 0 {
        return (false, false);
    }
    // XCR0 deve poter contenere lo stato AVX (bit 2), da CPUID foglia 0xD.
    let xcr0_avx = max >= 0xD && cpuid(0xD, 0).0 & 0b111 == 0b111;
    let avx = c1 & (1 << 26) != 0 && c1 & (1 << 28) != 0 && xcr0_avx;
    unsafe {
        let mut cr0: u64;
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack, preserves_flags));
        cr0 = (cr0 & !(1 << 2)) | (1 << 1); // EM = 0 (niente emulazione), MP = 1
        asm!("mov cr0, {}", in(reg) cr0, options(nostack, preserves_flags));
        let mut cr4: u64;
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
        cr4 |= (1 << 9) | (1 << 10); // OSFXSR, OSXMMEXCPT
        if avx {
            cr4 |= 1 << 18; // OSXSAVE
        }
        asm!("mov cr4, {}", in(reg) cr4, options(nostack, preserves_flags));
        if avx {
            // XCR0 = x87 | SSE | AVX.
            asm!("xsetbv", in("ecx") 0u32, in("eax") 0b111u32, in("edx") 0u32, options(nostack, preserves_flags));
        }
    }
    (true, avx)
}

/// Che istruzioni vettoriali si possono usare adesso: accese dal kernel e presenti nella CPU.
pub fn simd() -> Option<haiku_gpu::jit::Level> {
    use haiku_gpu::jit::Level::*;
    let avx2 = st().avx && cpuid(0, 0).0 >= 7 && cpuid(7, 0).1 & 1 << 5 != 0;
    let level = if avx2 { Avx2 } else if cpuid(1, 0).2 & 1 << 19 != 0 { Sse41 } else { Sse2 };
    st().sse.then_some(level)
}

/// Scoperta: CPU da CPUID, RAM dal loader, GPU dal bus PCI 0.
pub fn discover() -> Hw {
    let mut hw = Hw::new(Arch::X86_64);
    let (max, vb, vc, vd) = cpuid(0, 0);
    let (_, _, c1, d1) = cpuid(1, 0);
    let (sse, avx) = enable_simd(max, c1, d1);
    {
        let s = st();
        (s.sse, s.avx) = (sse, avx);
    }
    // Riletta dopo l'abilitazione: ora OSXSAVE è acceso se XSAVE è attivo.
    let (a1, b1, c1, d1) = cpuid(1, 0);
    let (_, b7, _, d7) = if max >= 7 { cpuid(7, 0) } else { (0, 0, 0, 0) };
    let (ext_max, ..) = cpuid(0x8000_0000, 0);
    if ext_max >= 0x8000_0004 {
        for (i, leaf) in (0x8000_0002u32..=0x8000_0004).enumerate() {
            let r = cpuid(leaf, 0);
            for (j, v) in [r.0, r.1, r.2, r.3].into_iter().enumerate() {
                st().brand[i * 16 + j * 4..][..4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    let ext1_ecx = if ext_max >= 0x8000_0001 { cpuid(0x8000_0001, 0).2 } else { 0 };
    hw.simd = cpuid::simd(c1, d1, b7);
    hw.isa = isa::x86(isa::X86Regs { l1_ecx: c1, l1_edx: d1, l7_ebx: b7, l7_edx: d7, ext1_ecx });
    hw.perf_cores = cpuid::logical(b1, d1);
    // Cache: foglia 4 (Intel) o 0x8000_001D (AMD), stesso formato.
    let amd = (vb, vd, vc) == (0x6874_7541, 0x6974_6E65, 0x444D_4163);
    let leaf = if amd && ext_max >= 0x8000_001D { Some(0x8000_001D) } else if !amd && max >= 4 { Some(4) } else { None };
    if let Some(leaf) = leaf {
        for sub in 0..8 {
            let (a, b, c, _) = cpuid(leaf, sub);
            let Some(k) = cpuid::cache(a, b, c) else { break };
            match (k.level, k.data) {
                (1, true) => hw.l1d_kb = k.kb,
                (2, _) => hw.l2_kb = k.kb,
                (3, _) => hw.l3_kb = k.kb,
                _ => {}
            }
        }
    }
    hw.ram_mb = (mem::usable() >> 20) as u32;
    pci::scan(|d| {
        if d.class == pcid::CLASS_DISPLAY {
            hw.add_gpu(gpu(d));
        }
    });
    puts("[profilo] cpu ");
    let v = [vb.to_le_bytes(), vd.to_le_bytes(), vc.to_le_bytes()];
    puts(core::str::from_utf8(v.as_flattened()).unwrap_or("?"));
    puts(", ");
    put_dec(hw.cores() as u32);
    puts(" core logici, simd");
    for n in hw.simd.names() {
        puts(" ");
        puts(n);
    }
    puts(", L1d ");
    put_dec(hw.l1d_kb);
    puts(" KB L2 ");
    put_dec(hw.l2_kb);
    puts(" KB L3 ");
    put_dec(hw.l3_kb);
    puts(" KB, RAM ");
    put_dec(hw.ram_mb);
    puts(" MB\n");
    let (fam, model, step) = isa::x86_signature(a1);
    puts("[profilo] isa ");
    puts(isa::x86_level(hw.isa).name());
    puts(" (famiglia ");
    put_dec(fam);
    puts(" modello ");
    put_dec(model);
    puts(" rev ");
    put_dec(step);
    puts("):");
    for n in hw.isa.names() {
        puts(" ");
        puts(n);
    }
    puts("\n[ok] SSE ");
    puts(if sse { "abilitato" } else { "assente" });
    puts(", AVX ");
    puts(if avx { "abilitato\n" } else { "assente o non abilitabile\n" });
    if cpuid::hybrid(d7) {
        // Senza avvio degli altri core si conosce solo il tipo del core di avvio.
        puts("[profilo] CPU ibrida: tipi dei core da verificare (serve SMP)\n");
    }
    for g in hw.gpus() {
        puts("[profilo] gpu ");
        puts(&gpu_name(g));
        puts(" ");
        put_hex16(g.vendor);
        puts(":");
        put_hex16(g.device);
        puts(", BAR ");
        put_dec((g.bar_bytes >> 20) as u32);
        puts(" MB");
        if g.link_gen > 0 {
            puts(", PCIe gen ");
            put_dec(g.link_gen as u32);
            puts(" x");
            put_dec(g.link_width as u32);
        } else {
            puts(", PCI (non PCIe)");
        }
        puts(" (BAR = finestra per la CPU, non VRAM reale)\n");
    }
    hw
}

/// Legge una GPU dallo spazio di configurazione: id, finestre di memoria, collegamento PCIe.
fn gpu(d: pci::Dev) -> Gpu {
    let rd = |reg: u8| pci::read(d.bus, d.dev, d.func, reg);
    let device = (rd(0) >> 16) as u16;
    // Misura delle BAR: decodifica spenta durante la prova, poi tutto come prima.
    let cmd = rd(0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd & !0x3);
    let mut bar_bytes = 0u64;
    let mut i = 0u8;
    while i < 6 {
        let reg = 0x10 + 4 * i;
        let orig = rd(reg);
        if orig & 1 != 0 {
            i += 1;
            continue;
        }
        pci::write(d.bus, d.dev, d.func, reg, 0xFFFF_FFFF);
        let lo = rd(reg);
        pci::write(d.bus, d.dev, d.func, reg, orig);
        let hi = if pcid::bar_is_64(orig) && i < 5 {
            let o = rd(reg + 4);
            pci::write(d.bus, d.dev, d.func, reg + 4, 0xFFFF_FFFF);
            let h = rd(reg + 4);
            pci::write(d.bus, d.dev, d.func, reg + 4, o);
            i += 1;
            Some(h)
        } else {
            None
        };
        bar_bytes += pcid::bar_size(lo, hi);
        i += 1;
    }
    pci::write(d.bus, d.dev, d.func, 0x04, cmd);
    // Capability PCI Express: Link Status a +0x12.
    let (mut link_gen, mut link_width) = (0, 0);
    if (cmd >> 16) & 0x10 != 0 {
        let mut ptr = (rd(0x34) & 0xFC) as u8;
        for _ in 0..48 {
            if ptr == 0 {
                break;
            }
            let h = rd(ptr);
            if h as u8 == pcid::CAP_PCIE {
                (link_gen, link_width) = pcid::link((rd(ptr + 0x10) >> 16) as u16);
                break;
            }
            ptr = ((h >> 8) & 0xFC) as u8;
        }
    }
    let chip = if d.vendor == 0x10de { crate::nvgpu::boot0(d) } else { 0 };
    Gpu { vendor: d.vendor, device, bar_bytes, link_gen, link_width, chip }
}

/// Nome per il log e per «Informazioni», dal catalogo di tutte le famiglie (docs/gpu-famiglie.md).
fn gpu_name(g: &Gpu) -> alloc::string::String {
    match catalog::nvidia(g.chip).filter(|_| g.vendor == 0x10de).or_else(|| catalog::pci(g.vendor, g.device)) {
        Some(f) => alloc::format!("{f}"),
        None => alloc::format!("{} {:04x}:{:04x}", pcid::vendor_name(g.vendor), g.vendor, g.device),
    }
}

fn put_hex16(v: u16) {
    let mut b = [0u8; 4];
    for (i, c) in b.iter_mut().enumerate() {
        *c = b"0123456789abcdef"[(v >> (12 - 4 * i) & 0xF) as usize];
    }
    puts(core::str::from_utf8(&b).unwrap_or("?"));
}

/// La macchina per «Informazioni» (`haiku_desk::sysinfo::set`).
pub fn sysinfo() -> haiku_desk::sysinfo::Hw {
    let s = st();
    let n = s.brand.iter().position(|&c| c == 0).unwrap_or(s.brand.len());
    let cpu = haiku_desk::sysinfo::tidy(core::str::from_utf8(&s.brand[..n]).unwrap_or(""));
    let mut out = haiku_desk::sysinfo::Hw { arch: "x86-64", cpu, audio: crate::snd::names(), ..Default::default() };
    if let Some(hw) = s.hw {
        out.cores = hw.cores();
        out.ram_mb = hw.ram_mb;
        // Poche parole, non l'elenco: il livello x86-64, la vettoriale migliore e la cache più grande.
        let mut d = alloc::string::String::from(isa::x86_level(hw.isa).name());
        if let Some(v) = hw.simd.names().last() {
            d += " · ";
            d.extend(v.chars().map(|c| c.to_ascii_uppercase()));
        }
        let c = hw.l3_kb.max(hw.l2_kb);
        if c >= 1024 {
            d += &alloc::format!(" · cache {} MB", c / 1024);
        } else if c > 0 {
            d += &alloc::format!(" · cache {c} KB");
        }
        out.cpu_detail = d;
        out.gpus = hw.gpus().map(gpu_name).collect();
    }
    out
}

/// Avvio: scoperta, poi profilo salvato se l'hardware è lo stesso, altrimenti calibrazione.
pub fn init(f: Option<&fb::Fb>, cpu_mhz: u32) {
    let hw = discover();
    let s = st();
    s.hw = Some(hw);
    // Dischi con manopole (NVMe, AHCI): identità nell'impronta, manopole prima del caricamento.
    s.fp = blkdev::fingerprint(hw.fingerprint());
    s.grant = cpu_mhz as u64 * 1_000_000 / 50;
    s.t.grant(s.grant);
    // Varianti vettoriali non eseguibili su questa macchina: 3 (SSE2) e 4 (AVX).
    let missing = if !s.sse { 0b1_1000 } else if !s.avx { 0b1_0000 } else { 0 };
    if f.is_some_and(|f| f.std32()) {
        s.blit = s.t.add("blit", 5).ok();
    }
    s.fill = s.t.add("fill", 5).ok();
    for id in [s.blit, s.fill].into_iter().flatten() {
        s.t.unavailable(id, missing);
    }
    self_test(&mut s.t, s.blit, s.fill);
    blkdev::knobs(&mut s.t);
    puts("[profilo] impronta ");
    put_hex16((s.fp >> 16) as u16);
    put_hex16(s.fp as u16);
    puts("\n");

    let mut buf = [0u8; 512];
    let n = PROFILE.load(&mut buf);
    let loaded = match text::load(&mut s.t, s.fp, &buf[..n]) {
        Ok(k) => {
            puts("[profilo] caricato: ");
            put_dec(k as u32);
            puts(" manopole, calibrazione saltata");
            puts(if s.t.frozen() { ", congelato\n" } else { "\n" });
            true
        }
        Err(text::LoadError::Stale) => {
            puts("[profilo] hardware cambiato: ricalibro\n");
            false
        }
        Err(text::LoadError::Format) => {
            puts("[profilo] nessun profilo: calibro\n");
            false
        }
    };
    if !loaded {
        // Budget di calibrazione: 250 ms di CPU per manopola (sotto emulazione una copia dello schermo costa decine di ms).
        let budget = cpu_mhz as u64 * 1000 * 250;
        if let (Some(id), Some(f)) = (s.blit, f) {
            let base = core::cell::Cell::new(0u64);
            let c = s.t.calibrate(id, budget, |v| measure(&base, || blit_check(f, v)));
            log_calib("blit", c, &BLIT_NAMES);
        }
        if let Some(id) = s.fill {
            let base = core::cell::Cell::new(0u64);
            let c = s.t.calibrate(id, budget, |v| measure(&base, || fill_check(v)));
            log_calib("fill", c, &FILL_NAMES);
        }
        // Storage: 1 s di letture verificate per manopola, solo nell'area di prova.
        blkdev::calibrate(&mut s.t, 1_000_000);
        save(s);
    }
    blkdev::apply(&s.t);
    let p = place(Intent::Interactive, &hw, false);
    puts("[profilo] intento interattivo: core ");
    puts(match p.class {
        haiku_profile::hw::CoreClass::Performance => "veloce",
        haiku_profile::hw::CoreClass::Efficiency => "a basso consumo",
    });
    puts(", ");
    put_dec(p.threads as u32);
    puts(" thread\n");
}

/// Misura una variante tre volte e tiene la migliore. `None` se sbaglia o supera il limite
/// (LIMIT_X volte la base). La prima variante misurata è la base.
fn measure(base: &core::cell::Cell<u64>, mut run: impl FnMut() -> Option<u64>) -> Option<u32> {
    let mut best = u64::MAX;
    for _ in 0..3 {
        best = best.min(run()?);
    }
    if base.get() == 0 {
        base.set(best.max(1));
    } else if best > base.get() * LIMIT_X {
        return None;
    }
    Some(best.min(u32::MAX as u64) as u32)
}

fn log_calib(name: &str, c: haiku_profile::tune::Calib, names: &[&str]) {
    puts("[profilo] calibrazione ");
    puts(name);
    puts(": ");
    put_dec(c.tested as u32);
    puts(" varianti provate, scelta ");
    put_dec(c.chosen as u32);
    puts(" (");
    puts(names.get(c.chosen as usize).copied().unwrap_or("?"));
    puts("), scartate ");
    put_dec(c.discarded as u32);
    puts("\n");
}

fn save(s: &mut State) {
    let mut buf = [0u8; 512];
    let ids = [s.blit, s.fill];
    for (k, id) in ids.iter().enumerate() {
        s.saved[k] = id.map_or(0, |i| s.t.chosen(i));
    }
    let ok = !crate::mem::live() && text::write(&s.t, s.fp, &mut buf).is_some_and(|n| { let mut a = PROFILE; a.save(&buf[..n]) });
    puts(if ok { "[profilo] salvato su disco\n" } else { "[avviso] profilo non salvato\n" });
}

/// Copia tutto il buffer di lavoro sulla scheda con la variante `v` e verifica tre righe.
/// Righe dello schermo usate per misurare `blit`: abbastanza per una misura stabile, poche
/// abbastanza da provare tutte le varianti nel budget anche sotto emulazione.
const BLIT_ROWS: usize = 64;

/// Copia una striscia del buffer di lavoro sulla scheda con la variante `v` e la verifica.
fn blit_check(f: &fb::Fb, v: u8) -> Option<u64> {
    let t0 = timer::cycles();
    f.flush_rows(v, BLIT_ROWS);
    let dt = timer::cycles() - t0;
    f.rows_match(BLIT_ROWS).then_some(dt)
}

/// Autotest delle varianti in RAM, prima di ogni misura: lunghezze 0..=40 e 1003, destinazione
/// spostata di 0..=7 pixel (allineamenti diversi). Una variante che sbaglia si scarta.
fn self_test(t: &mut Tuner, blit: Option<KnobId>, fill: Option<KnobId>) {
    let mut src = alloc::vec![0u32; 1024];
    for (i, x) in src.iter_mut().enumerate() {
        *x = (i as u32).wrapping_mul(0x9E37_79B9);
    }
    let mut dst = alloc::vec![0u32; 1024 + 16];
    let lens = (0..=40).chain([1003]);
    for (id, is_blit) in [(blit, true), (fill, false)] {
        let Some(id) = id else { continue };
        let (mut ok, mut tried) = (0, 0);
        for v in 0..t.variants(id) {
            if t.dead(id) & (1 << v) != 0 {
                continue;
            }
            tried += 1;
            let good = lens.clone().all(|n| {
                (0..8).all(|off| {
                    dst.fill(0xDEAD_BEEF);
                    let inside = {
                        let d = &mut dst[off..off + n];
                        if is_blit {
                            unsafe { blit_row(v, d.as_mut_ptr(), src.as_ptr(), n) };
                            *d == src[..n]
                        } else {
                            fill_with(v, d, 0x0102_0304);
                            d.iter().all(|x| *x == 0x0102_0304)
                        }
                    };
                    // Nessuna scrittura fuori dal tratto.
                    inside && dst[..off].iter().chain(&dst[off + n..]).all(|x| *x == 0xDEAD_BEEF)
                })
            });
            if good {
                ok += 1;
            } else {
                t.report(id, v, None);
            }
        }
        puts("[profilo] autotest ");
        puts(t.name(id));
        puts(": ");
        put_dec(ok);
        puts(" su ");
        put_dec(tried);
        puts(" varianti corrette\n");
    }
}

/// Riempie 64 KB con la variante `v` e verifica ogni valore.
fn fill_check(v: u8) -> Option<u64> {
    let mut buf = alloc::vec![0u32; 16 * 1024];
    let t0 = timer::cycles();
    fill_with(v, &mut buf, 0x1234_5678);
    let dt = timer::cycles() - t0;
    buf.iter().all(|x| *x == 0x1234_5678).then_some(dt)
}

/// Variante di `blit` da usare per il prossimo quadro (`None`: nessuna manopola, usa la base).
pub fn blit_pick() -> Option<u8> {
    let s = st();
    s.blit.map(|id| s.t.pick(id))
}

/// Costo misurato di un quadro con la variante `v`. Ogni GRANT_FRAMES il monolite rinnova i
/// gettoni; ogni SAVE_FRAMES, se una scelta è cambiata, il profilo si salva.
pub fn blit_report(v: u8, cycles: u64) {
    let s = st();
    let Some(id) = s.blit else { return };
    let before = s.t.chosen(id);
    s.t.report(id, v, Some(cycles.min(u32::MAX as u64) as u32));
    let after = s.t.chosen(id);
    if after != before {
        puts("[profilo] adattamento: blit ");
        put_dec(before as u32);
        puts(" -> ");
        put_dec(after as u32);
        puts("\n");
    }
    s.frames = s.frames.wrapping_add(1);
    if s.frames % GRANT_FRAMES == 0 {
        s.t.revoke();
        s.t.grant(s.grant);
    }
    if s.frames % SAVE_FRAMES == 0 && s.saved[0] != after {
        save(s);
    }
}

const BLIT_NAMES: [&str; 5] = ["copy", "rep movsd", "rep movsq", "sse2 nt", "avx nt"];
const FILL_NAMES: [&str; 5] = ["slice fill", "rep stosd", "rep stosq", "sse2", "avx"];

/// Riempie `p` con la variante scelta per `fill`.
pub fn fill(p: &mut [u32], c: u32) {
    let s = st();
    let v = s.fill.map_or(0, |id| s.t.chosen(id));
    fill_with(v, p, c);
}

fn fill_with(v: u8, p: &mut [u32], c: u32) {
    let n = p.len();
    let d = p.as_mut_ptr();
    unsafe {
        match v {
            1 => asm!("rep stosd", inout("rcx") n => _, inout("rdi") d => _, in("eax") c, options(nostack, preserves_flags)),
            2 => {
                let q = c as u64 | (c as u64) << 32;
                asm!("rep stosq", inout("rcx") n / 2 => _, inout("rdi") d => _, in("rax") q, options(nostack, preserves_flags));
                if n % 2 == 1 {
                    *d.add(n - 1) = c;
                }
            }
            // Blocchi da 16 pixel (64 byte) con registri vettoriali, poi il resto uno a uno.
            3 | 4 => {
                let blocks = n / 16;
                if blocks > 0 && v == 3 {
                    asm!(
                        "movd xmm0, eax",
                        "pshufd xmm0, xmm0, 0",
                        "2:",
                        "movdqu [rdi], xmm0",
                        "movdqu [rdi + 16], xmm0",
                        "movdqu [rdi + 32], xmm0",
                        "movdqu [rdi + 48], xmm0",
                        "add rdi, 64",
                        "dec rcx",
                        "jnz 2b",
                        inout("rcx") blocks => _, inout("rdi") d => _, in("eax") c, options(nostack),
                    );
                } else if blocks > 0 {
                    asm!(
                        "vmovd xmm0, eax",
                        "vpshufd xmm0, xmm0, 0",
                        "vinsertf128 ymm0, ymm0, xmm0, 1",
                        "2:",
                        "vmovdqu [rdi], ymm0",
                        "vmovdqu [rdi + 32], ymm0",
                        "add rdi, 64",
                        "dec rcx",
                        "jnz 2b",
                        "vzeroupper",
                        inout("rcx") blocks => _, inout("rdi") d => _, in("eax") c, options(nostack),
                    );
                }
                p[blocks * 16..].fill(c);
            }
            _ => p.fill(c),
        }
    }
}

/// Copia `n` pixel da `src` a `dst` (scheda video) con la variante `v`.
///
/// # Safety
/// `src` e `dst` validi per `n` pixel e non sovrapposti.
pub unsafe fn blit_row(v: u8, dst: *mut u32, src: *const u32, n: usize) {
    match v {
        1 => asm!("rep movsd", inout("rcx") n => _, inout("rsi") src => _, inout("rdi") dst => _, options(nostack, preserves_flags)),
        2 => {
            asm!("rep movsq", inout("rcx") n / 2 => _, inout("rsi") src => _, inout("rdi") dst => _, options(nostack, preserves_flags));
            if n % 2 == 1 {
                core::ptr::write_volatile(dst.add(n - 1), core::ptr::read(src.add(n - 1)));
            }
        }
        // Scritture non temporali: vanno dritte alla memoria della scheda senza sporcare la cache.
        // Testa fino all'allineamento (16 o 32 byte), blocchi da 64 byte, poi la coda.
        3 | 4 => {
            let align = if v == 3 { 16 } else { 32 };
            let mut i = 0;
            while i < n && (dst.add(i) as usize) % align != 0 {
                core::ptr::write_volatile(dst.add(i), core::ptr::read(src.add(i)));
                i += 1;
            }
            let blocks = (n - i) / 16;
            if blocks > 0 && v == 3 {
                asm!(
                    "2:",
                    "movdqu xmm0, [rsi]",
                    "movdqu xmm1, [rsi + 16]",
                    "movdqu xmm2, [rsi + 32]",
                    "movdqu xmm3, [rsi + 48]",
                    "movntdq [rdi], xmm0",
                    "movntdq [rdi + 16], xmm1",
                    "movntdq [rdi + 32], xmm2",
                    "movntdq [rdi + 48], xmm3",
                    "add rsi, 64",
                    "add rdi, 64",
                    "dec rcx",
                    "jnz 2b",
                    inout("rcx") blocks => _, inout("rsi") src.add(i) => _, inout("rdi") dst.add(i) => _, options(nostack),
                );
            } else if blocks > 0 {
                asm!(
                    "2:",
                    "vmovdqu ymm0, [rsi]",
                    "vmovdqu ymm1, [rsi + 32]",
                    "vmovntdq [rdi], ymm0",
                    "vmovntdq [rdi + 32], ymm1",
                    "add rsi, 64",
                    "add rdi, 64",
                    "dec rcx",
                    "jnz 2b",
                    "vzeroupper",
                    inout("rcx") blocks => _, inout("rsi") src.add(i) => _, inout("rdi") dst.add(i) => _, options(nostack),
                );
            }
            i += blocks * 16;
            while i < n {
                core::ptr::write_volatile(dst.add(i), core::ptr::read(src.add(i)));
                i += 1;
            }
            // Le scritture non temporali diventano visibili in ordine prima di proseguire.
            asm!("sfence", options(nostack, preserves_flags));
        }
        _ => core::ptr::copy_nonoverlapping(src, dst, n),
    }
}
