//! GPU NVIDIA, passi (a) e (b) di docs/gpu-nvidia.md: microkernel `gpu-nvidia`.
//!
//! (a) Trova le schede video NVIDIA sul PCI, legge da BAR0 chip, VRAM, temperatura e firma della
//! VBIOS, e dalla configurazione PCI il collegamento PCIe. Niente clock: lo schermo resta GOP.
//! (b) Sul primo Pascal: motore di copia senza firmware (MMU, BAR1, canale GPFIFO, in polling),
//! prova RAM→VRAM→RAM e poi flush dello schermo GOP se sta su questa scheda.
//! (c) Solo `nv-ce`, in `nvgpu/acr.rs`: firmware firmato, ACR su SEC2, FECS e GPCCS.
//! Registri e flusso ripresi da nouveau (Linux, licenza MIT).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{addr_of_mut, read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering};

use haiku_mk::{Arch, Kind, Manifest};

use crate::blkdev::{mapped, Dma};
use crate::console::puts;
use crate::{fb, paging, pci, timer};

#[cfg(feature = "nv-ce")]
mod acr;
#[cfg(feature = "nv-ce")]
mod gr;

pub const MANIFEST: Manifest = Manifest {
    name: "gpu-nvidia",
    kind: Kind::Gpu,
    archs: &[Arch::X86_64],
    required: false,
    // RAM del canale (GPFIFO, comandi, semaforo) e della prova di copia.
    bytes: 2 << 20,
    queue_depth: 0,
    deps: &[Kind::Memory],
};

/// BAR0 (registri) è di 16 MB fino a Pascal (nouveau mappa tutta la risorsa PRI).
const BAR0_LEN: u64 = 16 << 20;
/// Finestra PROM in BAR0: la ROM della scheda, 1 MB (nouveau `shadowrom.c`).
const PROM: usize = 0x30_0000;
const PROM_LEN: u32 = 0x10_0000;

/// VRAM della prima scheda Pascal provata, in KB (0 = nessuna).
static VRAM_KB: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct Bar0(usize);

impl Bar0 {
    fn rd(self, o: usize) -> u32 {
        // SAFETY: `o` < 16 MB, BAR0 mappato non in cache da `probe`.
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn wr(self, o: usize, v: u32) {
        // SAFETY: come `rd`; scritture solo nei registri citati da nouveau.
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
    fn mask(self, o: usize, m: u32, v: u32) {
        self.wr(o, self.rd(o) & !m | v)
    }
}

fn log(s: &str) {
    puts(s);
    puts("\n");
}

/// Valori 0xbadXXXXX: registro di un'unità spenta o senza clock (**da verificare** su Pascal).
fn bad(v: u32) -> bool {
    v >> 20 == 0xbad
}

/// Nome dei chip Pascal discreti (nouveau `engine/device/base.c`).
fn pascal(chipset: u32) -> Option<&'static str> {
    Some(match chipset {
        0x130 => "GP100",
        0x132 => "GP102",
        0x134 => "GP104",
        0x136 => "GP106",
        0x137 => "GP107",
        0x138 => "GP108",
        _ => return None,
    })
}

/// Famiglia dal chipset (nouveau `nvkm_device_ctor`).
fn family(chipset: u32) -> &'static str {
    match chipset & 0x1f0 {
        0x0c0 | 0x0d0 => "Fermi",
        0x0e0 | 0x0f0 | 0x100 => "Kepler",
        0x110 | 0x120 => "Maxwell",
        0x130 => "Pascal",
        0x140 => "Volta",
        0x160 => "Turing",
        0x170 => "Ampere",
        0x180 => "Hopper",
        0x190 => "Ada",
        0x1a0 | 0x1b0 => "Blackwell",
        _ => "sconosciuta",
    }
}

/// VRAM in MB da 0x100ce0 (nouveau `gp102_fb_vidmem_size`): mantissa << (scala + 20) byte.
fn vram_mb(r: Bar0) -> Result<u32, u32> {
    let d = r.rd(0x10_0ce0);
    let mb = (d >> 4 & 0x3f) << (d & 0xf);
    match (bad(d), d & 1 << 30 != 0) {
        (true, _) => Err(d),
        (_, true) => Ok(mb / 16 * 15),
        _ => Ok(mb),
    }
}

/// Temperatura in °C dal sensore interno 0x020460 (nouveau `gp100_temp_get`): bit 29 = valida.
fn temp_c(r: Bar0) -> Result<u32, u32> {
    let t = r.rd(0x02_0460);
    if bad(t) || t & 1 << 29 == 0 {
        return Err(t);
    }
    Ok((t & 0x1_fff8) >> 8)
}

/// Inizio dell'immagine PCI nella PROM, saltando l'intestazione IFR se c'è (nouveau `nvbios_prom_init`).
fn rom_offset(r: Bar0) -> Result<u32, &'static str> {
    let at = |o: u32| if o <= PROM_LEN - 4 { Ok(r.rd(PROM + o as usize)) } else { Err("IFR: puntatore fuori dalla PROM") };
    if at(0)? != 0x4947_564e {
        return Ok(0); // niente "NVGI": la ROM PCI parte da 0
    }
    let f1 = at(4)?;
    match f1 >> 8 & 0xff {
        1 | 2 => at((f1 >> 16 & 0x7fff) + 4),
        3 => {
            let dir = at(at(8)? & 0xf_ffff)?.saturating_add(4096);
            if at(dir)? != 0x4452_4652 {
                return Err("IFR: directory ROM \"RFRD\" assente");
            }
            at(dir.saturating_add(8))
        }
        _ => Err("IFR: versione sconosciuta"),
    }
}

/// Firma 0x55AA della VBIOS nella PROM; ritorna la misura in KB. Per leggere la PROM va spenta
/// l'ombra della ROM (bit 0 di 0x088050, copia della config PCI 0x50, nouveau `nvkm_pci_rom_shadow`):
/// è l'unica scrittura del passo (a), e il valore di prima torna subito.
fn vbios_kb(r: Bar0) -> Result<u32, &'static str> {
    let shadow = r.rd(0x08_8050);
    if bad(shadow) {
        return Err("registro ombra ROM non leggibile");
    }
    r.wr(0x08_8050, shadow & !1);
    let head = rom_offset(r).and_then(|o| if o <= PROM_LEN - 4 { Ok(r.rd(PROM + o as usize)) } else { Err("offset ROM oltre 1 MB") });
    r.wr(0x08_8050, shadow);
    match head? {
        // Byte 2: misura della prima immagine in blocchi da 512 byte.
        h if h & 0xffff == 0xaa55 => Ok((h >> 16 & 0xff) / 2),
        _ => Err("firma 0x55AA assente nella PROM"),
    }
}

/// Collegamento PCIe dalla capacità standard 0x10: (gen attuale, linee, gen massima, linee massime).
fn pcie(d: pci::Dev) -> Option<[u32; 4]> {
    let rd = |o: u32| pci::read(d.bus, d.dev, d.func, o as u8);
    if rd(0x04) >> 16 & 0x10 == 0 {
        return None;
    }
    let mut p = rd(0x34) & 0xfc;
    for _ in 0..48 {
        if !(0x40..=0xec).contains(&p) {
            return None;
        }
        let h = rd(p);
        if h & 0xff == 0x10 {
            let (cap, st) = (rd(p + 0x0c), rd(p + 0x10) >> 16);
            return Some([st & 0xf, st >> 4 & 0x3f, cap & 0xf, cap >> 4 & 0x3f]);
        }
        p = h >> 8 & 0xfc;
    }
    None
}

/// Prova una scheda. `true` solo se è un Pascal letto per intero.
fn probe(d: pci::Dev) -> bool {
    let id = pci::read(d.bus, d.dev, d.func, 0) >> 16;
    let at = format!("[nv] {:02x}:{:02x}.{} 10de:{:04x}", d.bus, d.dev, d.func, id);
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04) & 0xffff;
    if cmd & 2 == 0 {
        log(&format!("{}: decodifica memoria spenta (comando PCI {:#06x}), non la accendo", at, cmd));
        return false;
    }
    let raw = pci::read(d.bus, d.dev, d.func, 0x10);
    let hi = if raw & 6 == 4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
    let base = (hi as u64) << 32 | (raw & 0xffff_fff0) as u64;
    if raw & 1 != 0 || base == 0 {
        log(&format!("{}: BAR0 non valido ({:#x})", at, raw));
        return false;
    }
    if !mapped(base, BAR0_LEN) && !paging::map_mmio(base, BAR0_LEN) {
        log(&format!("{}: BAR0 {:#x} non mappabile", at, base));
        return false;
    }
    let r = Bar0(base as usize);
    let (boot0, boot1) = (r.rd(0), r.rd(4));
    if boot0 == 0xffff_ffff || boot0 & 0x1f00_0000 == 0 {
        log(&format!("{}: PMC_BOOT_0 {:#010x}, scheda spenta o fuori dal bus", at, boot0));
        return false;
    }
    // PMC_BOOT_1 0x01000001 = registri in big endian (nouveau `nvkm_device_endianness`).
    if boot1 == 0x0100_0001 {
        log(&format!("{}: registri in big endian (PMC_BOOT_1), non li cambio", at));
        return false;
    }
    let chipset = boot0 >> 20 & 0x1ff;
    let link = match pcie(d) {
        Some([g, w, mg, mw]) => format!("PCIe Gen{} x{} (max Gen{} x{})", g, w, mg, mw),
        None => "PCIe: capacita' non trovata".into(),
    };
    log(&format!("{}: PMC_BOOT_0 {:#010x}, chipset {:#x} ({}), rev {:#04x}, {}", at, boot0, chipset, family(chipset), boot0 & 0xff, link));
    let Some(name) = pascal(chipset) else {
        log(&format!("{}: non Pascal, solo identificata", at));
        return false;
    };
    if chipset == 0x130 {
        log(&format!("{}: GP100 (HBM2): VRAM con altri registri, non letta", at));
        return false;
    }
    let vram = vram_mb(r);
    let temp = temp_c(r);
    let rom = vbios_kb(r);
    match vram {
        // Al monolite va la VRAM della prima scheda letta.
        Ok(mb) => _ = VRAM_KB.compare_exchange(0, mb << 10, Ordering::Relaxed, Ordering::Relaxed),
        Err(v) => log(&format!("{}: VRAM non leggibile, 0x100ce0 = {:#010x}", at, v)),
    }
    if let Err(v) = temp {
        log(&format!("{}: temperatura non valida, 0x020460 = {:#010x}", at, v));
    }
    if let Err(e) = rom {
        log(&format!("{}: VBIOS: {}", at, e));
    }
    match (vram, temp, rom) {
        (Ok(mb), Ok(t), Ok(kb)) => {
            log(&format!("[ok] NVIDIA {}: VRAM {} MB, {} C, VBIOS ok ({} KB)", name, mb, t, kb));
            // Passo (b) solo nell'immagine di prova (`nv-ce`): scrive sulla scheda, se si blocca
            // all'avvio l'immagine normale deve restare usabile.
            if cfg!(feature = "nv-ce") && ce().is_none() {
                start(d, r, mb);
            }
            true
        }
        _ => false,
    }
}

/// Prova tutte le schede video NVIDIA (classe PCI 0x03). Senza schede: nessuna riga.
pub fn init() -> bool {
    // Immagine di prova: firmware della sandbox controllato all'avvio, anche senza scheda.
    #[cfg(feature = "nv-ce")]
    match crate::fwbox::check(MANIFEST.name) {
        Some(Ok((n, b))) => log(&format!("[ok] firmware NVIDIA: {} file verificati (BLAKE2s), {} KB, modulo nvfw", n, b >> 10)),
        Some(Err(e)) => log(&format!("[nv] firmware: {}", e)),
        None => {}
    }
    #[cfg(feature = "nv-ce")]
    if crate::mem::fw_module().is_some() {
        log(&gr::load().map_or_else(|e| format!("[nv] {}", e), |l| gr::summary(&l)));
    }
    let mut found = Vec::new();
    pci::scan(|d| {
        if d.vendor == 0x10de && d.class == 0x03 {
            found.push(d);
        }
    });
    found.into_iter().fold(false, |ok, d| probe(d) | ok)
}

/// VRAM della scheda NVIDIA per il registro del monolite, se letta.
pub fn vram_kb() -> Option<u32> {
    Some(VRAM_KB.load(Ordering::Relaxed)).filter(|&k| k > 0)
}

// ---- Passo (b): motore di copia senza firmware (nouveau: fifo gk104/gp100, mmu gp100, bar gf100) ----

/// Classe del motore di copia su GP102-GP108: PASCAL_DMA_COPY_B (`ce/gp102.c`).
const COPY_CLASS: u32 = 0xc1b5;
/// Canale e gruppo (TSG): il primo id. Che la VBIOS non ne usi è **da verificare**.
const CHID: usize = 0;
const CGID: u32 = 0;
/// Finestra PRAMIN in BAR0: 1 MB di VRAM dalla base scritta in 0x001700 (`instmem/nv50.c`).
const PRAMIN: usize = 0x70_0000;
const MB2: u64 = 2 << 20;
/// Spazio GPU: VRAM in identità sui primi 256 MB (lo stesso per BAR1), RAM sopra.
const IDENT: u64 = 256 << 20;
/// Zona privata in VRAM: gli ultimi 2 MB dell'identità, lontano dal framebuffer GOP (che stia
/// libera è **da verificare**). Primo MB: tabelle; secondo: buffer di prova.
const AREA: u64 = IDENT - MB2;
/// I 2 MB sotto la zona privata: WPR del passo (c) (ombra + regione). Lo schermo GOP deve stare sotto.
const LOW: u64 = AREA - MB2;
const IB_BAR1: u64 = 0x0000;
const IB_CHAN: u64 = 0x1000;
/// PD3, PD2, PD1, PD0 (formato GP100: 2+9+9+8 bit, poi 9 bit di pagine da 4 KB).
const PD: u64 = 0x2000;
const PD0: u64 = PD + 0x3000;
const RUNL: u64 = 0x6000;
const USERD: u64 = 0x7000;
const MMU_WR: u64 = 0x8000;
const MMU_RD: u64 = 0x9000;
/// Tabelle da 4 KB per le pagine di RAM: una ogni 2 MB (0 = RAM del canale, 1.. = `fb::BACK`).
const SPT: u64 = 0xa000;
const TEST_VRAM: u64 = 0x10_0000;
/// RAM del canale (2 MB): pagina di flush della MMU, GPFIFO, comandi, semaforo, prova.
const FLUSH_PG: u64 = 0;
const GPFIFO: u64 = 0x1000;
const GP_N: u32 = 512;
const PUSH: u64 = 0x2000;
const SEM: u64 = 0x3000;
const TEST: u64 = 512 << 10;
const TSRC: u64 = 0x10_0000;
const TDST: u64 = 0x18_0000;
const SYS_VA: u64 = IDENT;
const BACK_VA: u64 = IDENT + MB2;
const BACK_N: u64 = (fb::BACK_MAX as u64).div_ceil(MB2);
/// Attesa massima di ogni passo in polling.
const WAIT_US: u64 = 500_000;
/// Registri salvati e rimessi allo stop: finestra PRAMIN, BAR1, pagine della MMU (`fb/gm200.c`).
const SAVED: [usize; 6] = [0x00_1700, 0x00_1704, 0x10_0c10, 0x10_0cc4, 0x10_0cc8, 0x10_0ccc];

struct Ce {
    r: Bar0,
    d: pci::Dev,
    cmd: u32,
    old: [u32; 6],
    /// Base fisica di BAR1 (VRAM vista dalla CPU).
    bar1: u64,
    runl: u32,
    pbdma: u32,
    sys: Dma,
    /// Offset VRAM del framebuffer GOP, se sta su questa scheda (flush col motore di copia).
    screen: Option<u64>,
    bound: bool,
    ring: Ring,
}

/// Coda di comandi di un canale nella RAM del canale: GPFIFO, comandi, semaforo (offset in `sys`).
#[derive(Clone, Copy)]
struct Ring {
    chid: usize,
    gp: u64,
    push: u64,
    sem: u64,
    put: u32,
    seq: u32,
}

const CE_RING: Ring = Ring { chid: CHID, gp: GPFIFO, push: PUSH, sem: SEM, put: 0, seq: 0 };

static mut CE: Option<Ce> = None;

fn ce() -> Option<&'static mut Ce> {
    // SAFETY: kernel a un solo core; il motore si usa solo dal ciclo principale.
    unsafe { (*addr_of_mut!(CE)).as_mut() }
}

fn poll(mut f: impl FnMut() -> bool) -> bool {
    let t0 = timer::now_us();
    while !f() {
        if timer::now_us() - t0 > WAIT_US {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}

/// Intestazione di metodo incrementale (`push906f.h`: SEC_OP 1, conteggio, sottocanale, metodo).
fn hdr(subc: u32, mthd: u32, n: u32) -> u32 {
    1 << 29 | n << 16 | subc << 13 | mthd >> 2
}

/// PDE GP100 verso una tabella in VRAM (`gp100_vmm_pde`: apertura 1 = VRAM).
fn pde(a: u64) -> u64 {
    a >> 4 | 1 << 1
}

/// PTE GP100 (`gp100_vmm_valid`): valida, kind 0; RAM = apertura 2 (coerente) + volatile.
fn pte(a: u64, ram: bool) -> u64 {
    a >> 4 | 1 | if ram { 2 << 1 | 1 << 3 } else { 0 }
}

/// Runlist e bit di reset del primo motore di copia fuori dalla runlist di GR, che senza
/// firmware non gira (`gk104_top_parse`, `nvif_fifo_runlist_ce`).
fn runlists(r: Bar0) -> (u32, Vec<(u32, u32)>) {
    let (mut gr, mut ces) = (0u32, Vec::new());
    let (mut ty, mut rl, mut rst) = (!0u32, None, 0u32);
    for i in 0..64 {
        let d = r.rd(0x02_2700 + i * 4);
        match d & 3 {
            0 => continue,
            2 => {
                if d & 0x10 != 0 {
                    rl = Some(d >> 21 & 0xf);
                }
                if d & 4 != 0 {
                    rst = 1 << (d >> 9 & 0x1f);
                }
            }
            3 => ty = d >> 2 & 0x1fff_ffff,
            _ => {}
        }
        if d & 1 << 31 != 0 {
            continue;
        }
        match (ty, rl) {
            (0, Some(l)) => gr |= 1 << l,
            (1..=3 | 0x13, Some(l)) => ces.push((l, rst)),
            _ => {}
        }
        (ty, rl, rst) = (!0, None, 0);
    }
    (gr, ces)
}

fn ce_runlist(r: Bar0) -> Option<(u32, u32)> {
    let (gr, ces) = runlists(r);
    ces.into_iter().find(|&(l, _)| gr & 1 << l == 0)
}

/// Base fisica di BAR1: il BAR PCI dopo BAR0 (a 32 o 64 bit).
fn bar1_base(d: pci::Dev) -> u64 {
    let rd = |o: u8| pci::read(d.bus, d.dev, d.func, o);
    let o = if rd(0x10) & 6 == 4 { 0x18 } else { 0x14 };
    let lo = rd(o);
    let hi = if lo & 6 == 4 { rd(o + 4) } else { 0 };
    (hi as u64) << 32 | (lo & 0xffff_fff0) as u64
}

impl Ce {
    /// Scrittura in VRAM dalla finestra PRAMIN (posta sulla zona privata).
    fn pw(&self, o: u64, v: u32) {
        self.r.wr(PRAMIN + o as usize, v)
    }
    fn pw64(&self, o: u64, v: u64) {
        self.pw(o, v as u32);
        self.pw(o + 4, (v >> 32) as u32);
    }
    /// USERD del canale `chid` in BAR1 (0x200 byte per canale, `gk104_fifo_userd`).
    fn userd(&self, chid: usize, o: u64) -> *mut u32 {
        (self.bar1 + AREA + USERD + chid as u64 * 0x200 + o) as *mut u32
    }

    /// Guasti e stato del canale, per la riga di errore (`gk104_fifo_intr` e seguenti).
    fn why(&self) -> String {
        let r = self.r;
        let i = r.rd(0x00_2100);
        // SAFETY: USERD in BAR1, mappato da `start`.
        let get = unsafe { read_volatile(self.userd(CHID, 0x88)) };
        let mut s = format!("PFIFO_INTR {:#010x}, GP_GET {} PUT {}", i, get, self.ring.put);
        if i & 1 != 0 {
            s += &format!(", BIND_ERROR {:#x}", r.rd(0x00_252c) & 0xff);
        }
        if i & 1 << 28 != 0 {
            let u = r.rd(0x00_259c).trailing_zeros() as usize;
            let a = |o: usize| r.rd(0x00_2800 + o + u * 0x10);
            s += &format!(", guasto MMU unita' {} ind. {:#x}{:08x} tipo {:#010x}", u, a(8), a(4), a(0xc));
        }
        if i & 1 << 29 != 0 {
            let p = self.pbdma as usize * 0x2000;
            s += &format!(", PBDMA{} {:#010x}/{:#010x}", self.pbdma, r.rd(0x04_0108 + p), r.rd(0x04_0148 + p));
        }
        s
    }

    /// Accoda comandi + rilascio del semaforo host con attesa del motore, e aspetta il semaforo.
    fn submit(&mut self, cmds: &[u32]) -> Result<(), String> {
        let mut g = self.ring;
        let res = self.submit_on(&mut g, cmds);
        self.ring = g;
        res
    }

    fn submit_on(&self, g: &mut Ring, cmds: &[u32]) -> Result<(), String> {
        g.seq = g.seq.wrapping_add(1);
        let (seq, sem, push) = (g.seq, SYS_VA + g.sem, SYS_VA + g.push);
        // SEMAPHORED: RELEASE, WFI, 16 byte (`nvc0_fence_emit32`).
        let tail = [hdr(0, 0x10, 4), (sem >> 32) as u32 & 0xff, sem as u32, seq, 2];
        let p = (self.sys.phys + g.push) as *mut u32;
        let n = cmds.len() + tail.len();
        let e = (self.sys.phys + g.gp + (g.put % GP_N) as u64 * 8) as *mut u32;
        g.put = (g.put + 1) % GP_N;
        // SAFETY: pagine del canale in `sys`; il lavoro precedente è finito (semaforo letto).
        unsafe {
            for (i, w) in cmds.iter().chain(&tail).enumerate() {
                write_volatile(p.add(i), *w);
            }
            // Voce GPFIFO: indirizzo e lunghezza in parole (`nvif_chan506f_gpfifo_push`).
            write_volatile(e, push as u32);
            write_volatile(e.add(1), (push >> 32) as u32 | (n as u32) << 10);
            core::arch::x86_64::_mm_sfence();
            write_volatile(self.userd(g.chid, 0x8c), g.put);
        }
        let s = (self.sys.phys + g.sem) as *const u32;
        // SAFETY: semaforo nella RAM del canale.
        poll(|| unsafe { read_volatile(s) } == seq).then_some(()).ok_or_else(|| self.why())
    }

    /// Copia a righe tra indirizzi GPU (`nve0_bo_move_copy`): NON_PIPELINED, FLUSH, PITCH, MULTI_LINE.
    fn copy(&mut self, src: u64, dst: u64, line: u32, rows: u32, pin: u32, pout: u32) -> Result<(), String> {
        let (s, d) = (src >> 32, dst >> 32);
        self.submit(&[hdr(4, 0x400, 8), s as u32, src as u32, d as u32, dst as u32, pin, pout, line, rows, hdr(4, 0x300, 1), 0x386])
    }

    /// Indirizzo GPU di un tratto di RAM, se è mappato.
    fn sys_va(&self, phys: u64, len: u64) -> Option<u64> {
        let back = (fb::BACK as u64, BACK_VA, if self.screen.is_some() { BACK_N * MB2 } else { 0 });
        [(self.sys.phys, SYS_VA, MB2), back]
            .into_iter()
            .find(|&(p, _, n)| phys >= p && phys + len <= p + n)
            .map(|(p, va, _)| va + phys - p)
    }

    /// Tabelle, BAR1, FIFO e canale, nell'ordine di nouveau. Ogni guasto torna con la riga.
    fn up(&mut self, vram_mb: u32) -> Result<(), String> {
        let r = self.r;
        if self.old[1] & 1 << 31 != 0 {
            return Err(format!("BAR1 gia' in modo virtuale (0x001704 = {:#010x}), non lo tocco", self.old[1]));
        }
        if (vram_mb as u64) << 20 < IDENT {
            return Err(format!("VRAM {} MB, ne servono almeno 256", vram_mb));
        }
        let (runl, rst) = ce_runlist(r).ok_or("nessun motore di copia fuori dalla runlist di GR")?;
        let pbs = (r.rd(0x00_2004) & 0xff).min(16);
        self.pbdma = (0..pbs).find(|&p| r.rd(0x00_2390 + p as usize * 4) & 1 << runl != 0).ok_or(format!("nessun PBDMA per la runlist {}", runl))?;
        self.runl = runl;
        let pd = AREA + PD;

        // FIFO da capo (`nvkm_fifo_preinit` → `nvkm_mc_reset`, bit 8) e motore di copia acceso.
        r.mask(0x00_0200, 0x100, 0);
        r.mask(0x00_0200, 0x100 | rst, 0x100 | rst);
        r.rd(0x00_0200);
        // Pagina di flush in RAM e pagine di guasto della MMU (`gf100_fb_sysmem_flush_page_init`, `gm200_fb_init`).
        r.wr(0x10_0c10, ((self.sys.phys + FLUSH_PG) >> 8) as u32);
        r.wr(0x10_0cc8, ((AREA + MMU_WR) >> 8) as u32);
        r.wr(0x10_0ccc, ((AREA + MMU_RD) >> 8) as u32);
        r.mask(0x10_0cc4, 0x6_0000, 0);

        // Tabelle: tutto a zero, poi PD3→PD2→PD1→PD0, VRAM a pagine da 2 MB, RAM a pagine da 4 KB.
        r.wr(0x00_1700, (AREA >> 16) as u32);
        for o in (0..SPT).step_by(4) {
            self.pw(o, 0);
        }
        for l in 0..3 {
            self.pw64(PD + l * 0x1000, pde(pd + (l + 1) * 0x1000));
        }
        for i in 0..IDENT / MB2 {
            self.pw64(PD0 + i * 16, pte(i * MB2, false));
        }
        let mut ram = Vec::from([self.sys.phys]);
        if self.screen.is_some() {
            ram.extend((0..BACK_N).map(|k| fb::BACK as u64 + k * MB2));
        }
        for (k, &base) in ram.iter().enumerate() {
            let t = SPT + k as u64 * 0x1000;
            self.pw64(PD0 + (IDENT / MB2 + k as u64) * 16 + 8, pde(AREA + t));
            for j in 0..512 {
                self.pw64(t + j * 8, pte(base + j * 4096, true));
            }
        }
        // Blocchi d'istanza: PDB a 0x200 con VER2 e pagine grandi da 64 KB, limite a 0x208 (`gp100_vmm_join`).
        for (ib, lim) in [(IB_BAR1, IDENT), (IB_CHAN, 2 * IDENT)] {
            self.pw64(ib + 0x200, pd | 1 << 10 | 1 << 11);
            self.pw64(ib + 0x208, lim - 1);
        }
        // Invalidazione dei TLB (`gf100_vmm_invalidate`, `gp100_vmm_invalidate_pdb`).
        poll(|| r.rd(0x10_0c80) & 0xff_0000 != 0);
        let pdb = (pd >> 12) << 4;
        r.wr(0x10_0cb8, pdb as u32);
        r.wr(0x10_0cec, (pdb >> 32) as u32);
        r.wr(0x10_0cbc, 0x8000_0001);
        if !poll(|| r.rd(0x10_0c80) & 0x8000 != 0) {
            return Err(format!("MMU: invalidazione ferma (0x100c80 = {:#010x})", r.rd(0x10_0c80)));
        }

        // BAR1 in modo virtuale sulla mappa identità (`gf100_bar_bar1_init`, `gm107_bar_bar1_wait`),
        // poi un valore scritto da PRAMIN deve tornare uguale da BAR1.
        r.wr(0x00_1704, 0x8000_0000 | ((AREA + IB_BAR1) >> 12) as u32);
        if !poll(|| r.rd(0x00_1710) & 3 == 0) {
            return Err(format!("BAR1: attesa ferma (0x001710 = {:#010x})", r.rd(0x00_1710)));
        }
        let mark = 0x5a17_c0de ^ timer::now_us() as u32;
        self.pw(RUNL + 0x800, mark);
        let _ = r.rd(PRAMIN + (RUNL + 0x800) as usize);
        // SAFETY: zona privata in BAR1, mappata da `start`.
        let back = unsafe { read_volatile((self.bar1 + AREA + RUNL + 0x800) as *const u32) };
        if back != mark {
            return Err(format!("BAR1: mappa identita' non letta ({:#010x} invece di {:#010x})", back, mark));
        }

        // PBDMA e FIFO (`gk104_fifo_init_pbdmas`, `gk208_runq_init`, `gk104_fifo_init`).
        r.wr(0x00_0204, (1u32 << pbs) - 1);
        r.mask(0x00_2a04, 0xbfff_ffff, 0xbfff_ffff);
        for p in (0..pbs as usize).map(|p| p * 0x2000) {
            r.mask(0x04_013c + p, 0x1000_0100, 0);
            r.wr(0x04_0108 + p, 0xffff_ffff);
            r.wr(0x04_010c + p, 0xffff_feff);
            r.wr(0x04_0148 + p, 0xffff_ffff);
            r.wr(0x04_014c + p, 0xffff_ffff);
            r.wr(0x04_012c + p, 0x000f_4240);
        }
        r.wr(0x00_2254, 0x1000_0000 | ((AREA + USERD) >> 12) as u32);
        r.wr(0x00_2100, 0xffff_ffff);
        r.wr(0x00_2140, 0x7fff_ffff);

        self.ramfc(IB_CHAN, &self.ring);
        // Runlist: gruppo con un canale, poi il canale sul primo PBDMA (`gk110_runl_insert_cgrp`, `gp100_runl_insert_chan`).
        let inst = ((AREA + IB_CHAN) >> 12) as u32;
        self.runlist(RUNL, CGID, CHID, inst);
        // Lega, accendi, inserisci (`nvkm_uchan_init`: bind_inst, start, runlist).
        r.wr(0x80_0000 + CHID * 8, 0x8000_0000 | inst);
        self.bound = true;
        r.mask(0x80_0004 + CHID * 8, 0x400, 0x400);
        self.commit(self.runl, RUNL, 2)?;
        // Oggetto del motore di copia sul sottocanale 4 (`nve0_bo_move_init`).
        self.submit(&[hdr(4, 0, 1), COPY_CLASS]).map_err(|e| format!("canale: SET_OBJECT senza risposta ({})", e))
    }

    /// RAMFC (`gk104_chan_ramfc_write`): USERD, GPFIFO di 512 voci, devm BIT(0), canale privilegiato.
    fn ramfc(&self, ib: u64, g: &Ring) {
        let (gp, userd) = (SYS_VA + g.gp, AREA + USERD + g.chid as u64 * 0x200);
        for (o, v) in [
            (0x08, userd as u32),
            (0x0c, (userd >> 32) as u32),
            (0x10, 0x0000_face),
            (0x30, 0xffff_f902),
            (0x48, gp as u32),
            (0x4c, (gp >> 32) as u32 | GP_N.trailing_zeros() << 16),
            (0x84, 0x2040_0000),
            (0x94, 0x3000_0001),
            (0x9c, 0x0000_0100),
            (0xac, 0x0000_001f),
            (0xe4, 0x0000_0020),
            (0xe8, g.chid as u32),
            (0xb8, 0xf800_0000),
            (0xf8, 0x1000_3080),
            (0xfc, 0x1000_0010),
        ] {
            self.pw(ib + o, v);
        }
    }

    /// Runlist con un gruppo (TSG) di un canale (`gk110_runl_insert_cgrp`, `gp100_runl_insert_chan`).
    fn runlist(&self, at: u64, cgid: u32, chid: usize, inst: u32) {
        for (i, v) in [1 << 26 | 128 << 18 | 3 << 14 | 0x2000 | cgid, 0, chid as u32, inst].into_iter().enumerate() {
            self.pw(at + i as u64 * 4, v);
        }
    }

    /// Invia la runlist (`gk104_runl_commit`, VRAM) e aspetta che l'host la prenda (`gk104_runl_pending`).
    fn commit(&self, runl: u32, list: u64, n: u32) -> Result<(), String> {
        let r = self.r;
        r.wr(0x00_2270, ((AREA + list) >> 12) as u32);
        r.wr(0x00_2274, runl << 20 | n);
        let at = 0x00_2284 + runl as usize * 8;
        poll(|| r.rd(at) & 0x10_0000 == 0).then_some(()).ok_or_else(|| format!("runlist {}: aggiornamento fermo ({})", runl, self.why()))
    }

    /// Prova RAM→VRAM→RAM su 512 KB; ritorna i MB/s.
    fn selftest(&mut self) -> Result<u64, String> {
        let (src, dst) = ((self.sys.phys + TSRC) as *mut u32, (self.sys.phys + TDST) as *mut u32);
        let n = (TEST / 4) as usize;
        let pat = |i: usize| (i as u32).wrapping_mul(0x9e37_79b9) ^ 0xa5a5_0f0f;
        // SAFETY: buffer di prova nella RAM del canale.
        unsafe {
            for i in 0..n {
                write_volatile(src.add(i), pat(i));
                write_volatile(dst.add(i), 0);
            }
        }
        let (vram, t, line) = (AREA + TEST_VRAM, timer::now_us(), TEST as u32);
        self.copy(SYS_VA + TSRC, vram, line, 1, line, line).map_err(|e| format!("copia RAM->VRAM: {}", e))?;
        self.copy(vram, SYS_VA + TDST, line, 1, line, line).map_err(|e| format!("copia VRAM->RAM: {}", e))?;
        let us = (timer::now_us() - t).max(1);
        // SAFETY: come sopra.
        if let Some(i) = (0..n).find(|&i| unsafe { read_volatile(dst.add(i)) } != pat(i)) {
            // Prima parola in VRAM letta da PRAMIN: dice quale delle due copie ha sbagliato.
            self.r.wr(0x00_1700, (vram >> 16) as u32);
            let v = self.r.rd(PRAMIN);
            self.r.wr(0x00_1700, (AREA >> 16) as u32);
            return Err(format!("prova: dati diversi alla parola {} (VRAM {})", i, if v == pat(0) { "giusta: sbaglia VRAM->RAM" } else { "sbagliata: sbaglia RAM->VRAM" }));
        }
        Ok(2 * TEST / us)
    }

    /// Ferma il canale e rimette i registri di prima: lo schermo torna su BAR1 fisico.
    /// Se l'host non conferma, la RAM del canale resta alla scheda (mai liberata).
    fn stop(self) {
        let r = self.r;
        let mut clean = true;
        if self.bound {
            // `gk104_chan_stop`, `gk110_cgrp_preempt`, runlist vuota, `gk104_chan_unbind`.
            r.mask(0x80_0004 + CHID * 8, 0x800, 0x800);
            r.wr(0x00_2634, 0x0100_0000 | CGID);
            clean = poll(|| r.rd(0x00_2634) & 0x10_0000 == 0) && self.commit(self.runl, RUNL, 0).is_ok();
            r.wr(0x80_0000 + CHID * 8, 0);
            // Interruzioni FIFO spente prima di ridare INTx (maschera 0x002140).
            r.wr(0x00_2140, 0);
            r.wr(0x00_2100, 0xffff_ffff);
        }
        for (&o, &v) in SAVED.iter().zip(&self.old).rev() {
            r.wr(o, v);
        }
        poll(|| r.rd(0x00_1710) & 3 == 0);
        pci::write(self.d.bus, self.d.dev, self.d.func, 0x04, self.cmd);
        if !clean {
            core::mem::forget(self.sys);
        }
    }
}

/// Passo (b) sulla prima scheda Pascal letta: motore di copia, prova, poi flush dello schermo.
/// Ogni guasto ferma il canale e rimette BAR1 come prima: lo schermo GOP resta.
fn start(d: pci::Dev, r: Bar0, vram_mb: u32) {
    let bar1 = bar1_base(d);
    // Framebuffer GOP dentro BAR1 di questa scheda: deve stare sotto le zone private, che con
    // BAR1 virtuale resta in identità. Il flush lo copia il motore solo a 32 bit standard.
    let on = fb::span().filter(|&(b, _)| bar1 != 0 && b >= bar1 && b < bar1 + ((vram_mb as u64) << 20)).map(|(b, n)| (b - bar1, n));
    if let Some((o, n)) = on.filter(|&(o, n)| o + n > LOW) {
        return log(&format!("[nv] framebuffer GOP a {:#x}+{:#x} in BAR1, oltre la zona privata: motore di copia non avviato", o, n));
    }
    let screen = on.filter(|_| fb::init().is_some_and(|f| f.std32())).map(|s| s.0);
    if bar1 == 0 || (!mapped(bar1 + AREA, MB2) && !paging::map_mmio(bar1 + AREA, MB2)) {
        return log(&format!("[nv] BAR1 {:#x} non mappabile: motore di copia non avviato", bar1));
    }
    let Some(sys) = Dma::new(9) else { return log("[nv] RAM: 2 MB contigui per il canale non disponibili") };
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04) & 0xffff;
    // Bus master per il DMA in RAM; INTx spento: si lavora in polling.
    pci::write(d.bus, d.dev, d.func, 0x04, cmd | 1 << 2 | 1 << 10);
    let mut c = Ce { r, d, cmd, old: SAVED.map(|o| r.rd(o)), bar1, runl: 0, pbdma: 0, sys, screen, bound: false, ring: CE_RING };
    match c.up(vram_mb).and_then(|_| c.selftest()) {
        Ok(mbs) => {
            log(&format!("[ok] NVIDIA: motore di copia, {} MB/s", mbs));
            #[cfg(feature = "nv-ce")]
            acr::run(&mut c);
            if c.screen.is_none() {
                log("[nv] schermo GOP non su questa scheda (o non a 32 bit): motore di copia spento");
                return c.stop();
            }
            log(&format!("[ok] NVIDIA: flush dello schermo col motore di copia (runlist {})", c.runl));
            // SAFETY: kernel a un solo core, nessun altro riferimento a CE.
            unsafe { *addr_of_mut!(CE) = Some(c) };
        }
        Err(e) => {
            log(&format!("[nv] {}", e));
            c.stop();
            log("[nv] motore di copia spento, schermo GOP com'era");
        }
    }
}

/// Offset VRAM del framebuffer GOP, se il motore di copia è attivo e lo schermo sta sulla scheda.
pub fn screen() -> Option<u64> {
    ce().and_then(|c| c.screen)
}

/// Copia `len` byte dalla RAM (solo zone mappate: `fb::BACK`) alla VRAM, e aspetta la fine.
pub fn copy(src_phys: u64, dst_vram_off: u64, len: u32) -> bool {
    copy_rect(src_phys, len, dst_vram_off, len, len, 1)
}

/// Come `copy`, a righe: `rows` righe di `line` byte, passi `sp` (RAM) e `dp` (VRAM).
/// Un errore ferma il motore: il chiamante copia allora con la CPU.
pub fn copy_rect(src_phys: u64, sp: u32, dst_vram_off: u64, dp: u32, line: u32, rows: u32) -> bool {
    let Some(c) = ce() else { return false };
    let span = |p: u32| rows.saturating_sub(1) as u64 * p as u64 + line as u64;
    let Some(src) = c.sys_va(src_phys, span(sp)) else { return false };
    // Solo VRAM sotto le zone private (il framebuffer GOP).
    if rows == 0 || dst_vram_off + span(dp) > LOW {
        return false;
    }
    let Err(e) = c.copy(src, dst_vram_off, line, rows, sp, dp) else { return true };
    log(&format!("[nv] copia: {}", e));
    // SAFETY: come `ce`; dopo il take nessuno usa più `c`.
    if let Some(c) = unsafe { (*addr_of_mut!(CE)).take() } {
        c.stop();
    }
    log("[nv] motore di copia fermo, ripiego sulla CPU");
    false
}
