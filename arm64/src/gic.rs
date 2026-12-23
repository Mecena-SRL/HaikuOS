//! Controller degli interrupt ARM, GICv2 o GICv3/v4, all'indirizzo dato dal device tree (senza: GICv2 di QEMU virt).
//! Registri dalle specifiche ARM IHI 0048 e IHI 0069. Tutti gli interrupt condivisi vanno al core di avvio.
use core::arch::asm;
use core::ptr::{read_volatile as rd, write_volatile as wr};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use haiku_mk::fdt::Gic;

static V3: AtomicBool = AtomicBool::new(false);
static GICD: AtomicUsize = AtomicUsize::new(0x0800_0000);
static GICC: AtomicUsize = AtomicUsize::new(0x0801_0000);
/// GICv3: zone dei redistributori (inizio, byte) e passo.
static GICR: [[AtomicUsize; 2]; 4] = [const { [const { AtomicUsize::new(0) }; 2] }; 4];
static STRIDE: AtomicUsize = AtomicUsize::new(0);

/// Priorità di ogni interrupt usato.
const PRIO: u8 = 0x80;

fn r32(a: usize) -> u32 {
    // SAFETY: registro del GIC, nel primo GB mappato come device (`init` lo controlla).
    unsafe { rd(a as *const u32) }
}

fn w32(a: usize, v: u32) {
    // SAFETY: come `r32`.
    unsafe { wr(a as *mut u32, v) }
}

fn w8(a: usize, v: u8) {
    // SAFETY: come `r32`.
    unsafe { wr(a as *mut u8, v) }
}

fn dist() -> usize {
    GICD.load(Relaxed)
}

fn wait(a: usize, bit: u32) {
    for _ in 0..1_000_000 {
        if r32(a) & bit == 0 {
            return;
        }
        core::hint::spin_loop();
    }
}

/// Prende il controller dal device tree e lo accende, col core che chiama. `true`: GICv3.
pub fn init(g: Option<Gic>) -> bool {
    // Fuori dal primo GB (device in `mmu.rs`) non è raggiungibile: resta quello di QEMU virt.
    let g = g.filter(|g| core::iter::once(&g.dist).chain(&g.cpu).all(|(a, n)| a.saturating_add(*n) <= 1 << 30));
    if let Some(g) = g {
        V3.store(g.v3, Relaxed);
        GICD.store(g.dist.0 as usize, Relaxed);
        GICC.store(g.cpu[0].0 as usize, Relaxed);
        for (z, c) in GICR.iter().zip(&g.cpu) {
            z[0].store(c.0 as usize, Relaxed);
            z[1].store(c.1 as usize, Relaxed);
        }
        STRIDE.store(g.stride as usize, Relaxed);
    }
    let v3 = V3.load(Relaxed);
    if v3 {
        w32(dist(), 0);
        wait(dist(), 1 << 31);
        // ARE_NS e gruppo 1, nelle due forme (con e senza stato sicuro).
        w32(dist(), 1 << 4 | 1 << 1 | 1);
        wait(dist(), 1 << 31);
    } else {
        w32(dist(), 1);
    }
    cpu_on();
    v3
}

/// Indirizzo di affinità del core: Aff3 in 39:32, Aff2..0 in 23:0.
pub fn affinity() -> u64 {
    let m: u64;
    // SAFETY: registro ID.
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) m, options(nomem, nostack)) };
    m & 0xFF_00FF_FFFF
}

/// GICv3: il redistributore di questo core, cercato per affinità in tutte le zone.
fn redist() -> Option<usize> {
    let a = affinity();
    let want = (a >> 32 << 24 | a & 0xFF_FFFF) as u32;
    for z in &GICR {
        let (base, len) = (z[0].load(Relaxed), z[1].load(Relaxed));
        let mut o = 0;
        while o + 0x2_0000 <= len {
            let r = base + o;
            let ty = r32(r + 8);
            if r32(r + 12) == want {
                return Some(r);
            }
            if ty & 1 << 4 != 0 {
                break;
            }
            // Con gli interrupt virtuali diretti (GICv4) il pezzo di un core è doppio.
            o += match STRIDE.load(Relaxed) {
                0 if ty & 1 << 1 != 0 => 0x4_0000,
                0 => 0x2_0000,
                s => s,
            };
        }
    }
    None
}

/// Interfaccia CPU del core che chiama: accetta tutte le priorità.
fn cpu_on() {
    if !V3.load(Relaxed) {
        let c = GICC.load(Relaxed);
        w32(c, 1);
        w32(c + 4, 0xFF);
        return;
    }
    if let Some(r) = redist() {
        w32(r + 0x14, r32(r + 0x14) & !(1 << 1)); // WAKER: sveglio
        wait(r + 0x14, 1 << 2);
        w32(r + 0x1_0080, !0); // IGROUPR0: gruppo 1
    }
    // SAFETY: registri dell'interfaccia CPU, presenti con un GICv3: SRE, PMR, CTLR, IGRPEN1.
    unsafe {
        let sre: u64;
        asm!("mrs {}, S3_0_C12_C12_5", out(reg) sre);
        asm!("msr S3_0_C12_C12_5, {}", "isb", in(reg) sre | 1);
        asm!("msr S3_0_C4_C6_0, {}", "msr S3_0_C12_C12_4, xzr", "msr S3_0_C12_C12_7, {}", "isb", in(reg) 0xFFu64, in(reg) 1u64);
    }
}

/// Abilita l'interrupt `id`: privato di questo core (meno di 32) o condiviso, verso questo core.
pub fn enable_irq(id: u32) {
    let (n, bit) = (4 * (id as usize / 32), 1 << (id % 32));
    if !V3.load(Relaxed) {
        w8(dist() + 0x400 + id as usize, PRIO);
        w8(dist() + 0x800 + id as usize, 1); // ITARGETSR: CPU 0 (gli interrupt privati lo ignorano)
        return w32(dist() + 0x100 + n, bit);
    }
    if id >= 32 {
        let d = dist();
        w32(d + 0x80 + n, r32(d + 0x80 + n) | bit); // IGROUPR
        w8(d + 0x400 + id as usize, PRIO);
        // SAFETY: IROUTER, 64 bit.
        unsafe { wr((d + 0x6000 + 8 * id as usize) as *mut u64, affinity()) };
        w32(d + 0x100 + n, bit);
        wait(d, 1 << 31);
    } else if let Some(r) = redist() {
        w8(r + 0x1_0400 + id as usize, PRIO);
        w32(r + 0x1_0100, bit);
        wait(r, 1 << 3); // CTLR.RWP
    }
}

/// Interfaccia CPU di un core secondario e un suo interrupt privato (PPI): serve al timer che ferma
/// le app in EL0 su quel core.
pub fn cpu_init(ppi: u32) {
    cpu_on();
    enable_irq(ppi);
}

/// Legge l'interrupt attivo (IAR). Va chiuso con `eoi`.
pub fn ack() -> u32 {
    if !V3.load(Relaxed) {
        return r32(GICC.load(Relaxed) + 0x0C);
    }
    let v: u64;
    // SAFETY: ICC_IAR1_EL1.
    unsafe { asm!("mrs {}, S3_0_C12_C12_0", "dsb sy", out(reg) v) };
    v as u32
}

/// Numero dell'interrupt in `iar`.
pub fn id(iar: u32) -> u32 {
    // GICv2: sopra il bit 9 c'è il core che ha mandato l'interrupt.
    iar & if V3.load(Relaxed) { 0xFF_FFFF } else { 0x3FF }
}

pub fn eoi(iar: u32) {
    if (1020..1024).contains(&id(iar)) {
        return; // nessun interrupt vero da chiudere
    }
    if !V3.load(Relaxed) {
        return w32(GICC.load(Relaxed) + 0x10, iar);
    }
    // SAFETY: ICC_EOIR1_EL1.
    unsafe { asm!("msr S3_0_C12_C12_1, {}", "isb", in(reg) iar as u64) };
}
