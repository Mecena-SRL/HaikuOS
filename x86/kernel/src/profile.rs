//! Profilo macchina sul kernel x86-64 (docs/machine-profile.md). Qui solo l'I/O: leggere CPUID e
//! PCI, misurare le varianti con il TSC, salvare il profilo su disco. Le decisioni stanno nel crate
//! puro `haiku-profile`, testato sull'host.
//!
//! Manopole:
//! - `blit`: copia di una riga dal buffer di lavoro alla scheda video (ogni quadro).
//!   0 = `copy_nonoverlapping` (base), 1 = `rep movsd`, 2 = `rep movsq`.
//! - `fill`: riempimento di pixel nel buffer di lavoro.
//!   0 = `slice::fill` (base), 1 = `rep stosd`, 2 = `rep stosq`.
use core::arch::asm;
use core::cell::UnsafeCell;

use haiku_profile::hw::{cpuid, pci as pcid, Arch, Gpu, Hw};
use haiku_profile::intent::{place, Intent};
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
}));

fn st() -> &'static mut State {
    unsafe { &mut *S.0.get() }
}

fn cpuid(leaf: u32, sub: u32) -> (u32, u32, u32, u32) {
    #[allow(unused_unsafe)]
    let r = unsafe { core::arch::x86_64::__cpuid_count(leaf, sub) };
    (r.eax, r.ebx, r.ecx, r.edx)
}

/// Scoperta: CPU da CPUID, RAM dal loader, GPU dal bus PCI 0.
pub fn discover() -> Hw {
    let mut hw = Hw::new(Arch::X86_64);
    let (max, vb, vc, vd) = cpuid(0, 0);
    let (_, b1, c1, d1) = cpuid(1, 0);
    let (_, b7, _, d7) = if max >= 7 { cpuid(7, 0) } else { (0, 0, 0, 0) };
    hw.simd = cpuid::simd(c1, d1, b7);
    hw.perf_cores = cpuid::logical(b1, d1);
    // Cache: foglia 4 (Intel) o 0x8000_001D (AMD), stesso formato.
    let amd = (vb, vd, vc) == (0x6874_7541, 0x6974_6E65, 0x444D_4163);
    let (ext_max, ..) = cpuid(0x8000_0000, 0);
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
    if cpuid::hybrid(d7) {
        // Senza avvio degli altri core si conosce solo il tipo del core di avvio.
        puts("[profilo] CPU ibrida: tipi dei core da verificare (serve SMP)\n");
    }
    for g in hw.gpus() {
        puts("[profilo] gpu ");
        puts(pcid::vendor_name(g.vendor));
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
    let rd = |reg: u8| pci::read(0, d.dev, d.func, reg);
    let device = (rd(0) >> 16) as u16;
    // Misura delle BAR: decodifica spenta durante la prova, poi tutto come prima.
    let cmd = rd(0x04);
    pci::write(d.dev, d.func, 0x04, cmd & !0x3);
    let mut bar_bytes = 0u64;
    let mut i = 0u8;
    while i < 6 {
        let reg = 0x10 + 4 * i;
        let orig = rd(reg);
        if orig & 1 != 0 {
            i += 1;
            continue;
        }
        pci::write(d.dev, d.func, reg, 0xFFFF_FFFF);
        let lo = rd(reg);
        pci::write(d.dev, d.func, reg, orig);
        let hi = if pcid::bar_is_64(orig) && i < 5 {
            let o = rd(reg + 4);
            pci::write(d.dev, d.func, reg + 4, 0xFFFF_FFFF);
            let h = rd(reg + 4);
            pci::write(d.dev, d.func, reg + 4, o);
            i += 1;
            Some(h)
        } else {
            None
        };
        bar_bytes += pcid::bar_size(lo, hi);
        i += 1;
    }
    pci::write(d.dev, d.func, 0x04, cmd);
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
    Gpu { vendor: d.vendor, device, bar_bytes, link_gen, link_width }
}

fn put_hex16(v: u16) {
    let mut b = [0u8; 4];
    for (i, c) in b.iter_mut().enumerate() {
        *c = b"0123456789abcdef"[(v >> (12 - 4 * i) & 0xF) as usize];
    }
    puts(core::str::from_utf8(&b).unwrap_or("?"));
}

/// Avvio: scoperta, poi profilo salvato se l'hardware è lo stesso, altrimenti calibrazione.
pub fn init(f: Option<&fb::Fb>, cpu_mhz: u32) {
    let hw = discover();
    let s = st();
    // Dischi con manopole (NVMe, AHCI): identità nell'impronta, manopole prima del caricamento.
    s.fp = blkdev::fingerprint(hw.fingerprint());
    s.grant = cpu_mhz as u64 * 1_000_000 / 50;
    s.t.grant(s.grant);
    if f.is_some_and(|f| f.std32()) {
        s.blit = s.t.add("blit", 3).ok();
    }
    s.fill = s.t.add("fill", 3).ok();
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
            log_calib("blit", c, &["copy", "rep movsd", "rep movsq"]);
        }
        if let Some(id) = s.fill {
            let base = core::cell::Cell::new(0u64);
            let c = s.t.calibrate(id, budget, |v| measure(&base, || fill_check(v)));
            log_calib("fill", c, &["slice fill", "rep stosd", "rep stosq"]);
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
    let ok = text::write(&s.t, s.fp, &mut buf).is_some_and(|n| { let mut a = PROFILE; a.save(&buf[..n]) });
    puts(if ok { "[profilo] salvato su disco\n" } else { "[avviso] profilo non salvato\n" });
}

/// Copia tutto il buffer di lavoro sulla scheda con la variante `v` e verifica tre righe.
fn blit_check(f: &fb::Fb, v: u8) -> Option<u64> {
    let t0 = timer::cycles();
    f.flush_with(v);
    let dt = timer::cycles() - t0;
    f.rows_match().then_some(dt)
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
        _ => core::ptr::copy_nonoverlapping(src, dst, n),
    }
}
