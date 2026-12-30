//! IOMMU AMD-Vi: ciò che `iommu.rs` fa con VT-d, sui PC AMD. Qui registri e memoria; i formati stanno in
//! `haiku_mk::amdvi`, la tabella IVRS in `haiku_discovery::acpi`.
//!
//! - Una tabella dei dispositivi per tutte le unità del segmento 0. Le voci degli interni restano a
//!   zero: passano com'erano, interrupt compresi.
//! - Un esterno ha una voce sua: nessuna memoria finché non riceve una finestra, e mai interrupt.
//!
//! Provata solo in QEMU, che non registra i guasti: su hardware vero è **da verificare**.
use alloc::vec::Vec;

use haiku_discovery::acpi as tables;
use haiku_mk::amdvi::{self as fmt, R, W};
use haiku_mk::vtd::Pages;

use crate::iommu::{flush, r64, w64, wait, Phys};
use crate::{mem, pci};

const TABLE: usize = 0x00;
const CMD_BASE: usize = 0x08;
const LOG_BASE: usize = 0x10;
const CONTROL: usize = 0x18;
const EXCLUSION: usize = 0x20;
const FEATURES: usize = 0x30;
const CMD_HEAD: usize = 0x2000;
const CMD_TAIL: usize = 0x2008;
const LOG_HEAD: usize = 0x2010;
const LOG_TAIL: usize = 0x2018;
const STATUS: usize = 0x2020;
const SPAN: u64 = 0x4000;

const ON: u64 = 1;
const LOG_ON: u64 = 1 << 2;
const COHERENT: u64 = 1 << 10;
const CMD_ON: u64 = 1 << 12;
/// Tutto ciò che il firmware può aver acceso e che punta a memoria sua: traduzione, registro ed interrupt,
/// comandi, richieste di pagina, tabelle degli ospiti, registro degli ospiti.
const OFF: u64 = ON | LOG_ON | 1 << 3 | 1 << 4 | CMD_ON | 0x1F << 13 | 3 << 28;
/// Coda dei comandi e registro dei guasti: 256 voci, una pagina (il numero 8 va nei bit 56-59).
const RING: usize = 256;
const RING_LEN: u64 = 8 << 56;

/// Dominio di chi non ha finestre.
const DENIED: u16 = 1;

struct Unit {
    base: usize,
    /// Dove sta nella configurazione PCI (rid, capacità): lì il firmware accende i registri.
    at: (u16, u16),
    /// Coda dei comandi; la pagina dopo riceve il segno di fine, quella dopo ancora il registro dei guasti.
    queue: u64,
    tail: usize,
    mark: u64,
    /// L'unità sa dimenticare tutto con un comando.
    all: bool,
}

struct State {
    units: Vec<Unit>,
    table: u64,
}

static mut STATE: Option<State> = None;
static mut FAILED: bool = false;
/// Domini in uso (bit = numero): 0 riservato, 1 negati, 2 della prova sul disco.
static mut DIDS: u64 = 0b111;

fn state() -> Option<&'static mut State> {
    // SAFETY: solo il core 0 tocca l'IOMMU (avvio e ciclo principale).
    unsafe { (*core::ptr::addr_of_mut!(STATE)).as_mut() }
}

fn ivrs() -> Option<&'static [u8]> {
    tables::table(crate::acpi::bytes(crate::acpi::table(b"IVRS")?), b"IVRS").ok()
}

pub fn on() -> bool {
    state().is_some()
}

impl Unit {
    /// Esegue i comandi e aspetta che l'unità dica di aver finito.
    fn run(&mut self, commands: impl Iterator<Item = [u64; 2]>) -> bool {
        let mut n = 0;
        for c in commands {
            self.push(c);
            n += 1;
            if n == RING - 8 {
                if !self.done() {
                    return false;
                }
                n = 0;
            }
        }
        self.done()
    }

    fn push(&mut self, c: [u64; 2]) {
        // SAFETY: pagina della coda, `tail` < RING.
        unsafe { core::ptr::write_volatile((self.queue + self.tail as u64 * 16) as *mut [u64; 2], c) };
        self.tail = (self.tail + 1) % RING;
    }

    fn done(&mut self) -> bool {
        self.mark += 1;
        let at = self.queue + 4096;
        self.push(fmt::wait(at, self.mark));
        flush(self.queue);
        w64(self.base, CMD_TAIL, self.tail as u64 * 16);
        // SAFETY: pagina del segno, la scrive l'unità.
        wait(|| unsafe { core::ptr::read_volatile(at as *const u64) } == self.mark)
    }

    /// Accende l'unità con la tabella `table`, da qualunque stato l'abbia lasciata il firmware.
    fn start(&mut self, table: u64) -> bool {
        // Dopo S3 il firmware può non aver riacceso i registri dell'unità.
        let (rid, cap) = self.at;
        let (bus, dev, func) = ((rid >> 8) as u8, (rid >> 3) as u8 & 31, rid as u8 & 7);
        if (0x40..0xF8).contains(&cap) && pci::read(bus, dev, func, cap as u8 + 4) & 1 == 0 {
            pci::write(bus, dev, func, cap as u8 + 8, (self.base as u64 >> 32) as u32);
            pci::write(bus, dev, func, cap as u8 + 4, self.base as u32 | 1);
        }
        let keep = r64(self.base, CONTROL) & !OFF;
        w64(self.base, CONTROL, keep);
        // Coda e registro del firmware fermi davvero, prima di cambiarne l'indirizzo.
        if !wait(|| r64(self.base, STATUS) & (1 << 3 | 1 << 4) == 0) {
            return false;
        }
        self.tail = 0;
        w64(self.base, TABLE, table | (fmt::DEVICE_PAGES as u64 - 1));
        w64(self.base, CMD_BASE, self.queue | RING_LEN);
        w64(self.base, LOG_BASE, self.queue + 8192 | RING_LEN);
        for r in [CMD_HEAD, CMD_TAIL, LOG_HEAD, LOG_TAIL, EXCLUSION] {
            w64(self.base, r, 0);
        }
        w64(self.base, STATUS, r64(self.base, STATUS));
        let on = keep | COHERENT | CMD_ON | LOG_ON;
        w64(self.base, CONTROL, on);
        w64(self.base, CONTROL, on | ON);
        self.forget_all()
    }

    fn forget_all(&mut self) -> bool {
        if self.all {
            return self.run([fmt::FORGET_ALL].into_iter());
        }
        self.run((0..=u16::MAX).flat_map(|i| [fmt::forget_device(i), fmt::forget_irqs(i), fmt::forget_pages(i)]))
    }

    fn stop(&self) {
        w64(self.base, CONTROL, r64(self.base, CONTROL) & !OFF);
    }
}

/// Accende tutte le unità. `false` = nessuna, o una non parte: allora restano spente tutte.
pub fn turn_on() -> bool {
    // SAFETY: un solo core.
    unsafe {
        if !on() && !FAILED {
            STATE = build();
            FAILED = !on();
        }
    }
    on()
}

fn build() -> Option<State> {
    let t = ivrs()?;
    let mut units = Vec::new();
    for h in tables::amd_units(t) {
        if h.base == 0 || h.base & (SPAN - 1) != 0 || !crate::blkdev::mapped(h.base, SPAN) {
            return None;
        }
        let queue = mem::alloc_pages(2)?;
        // SAFETY: quattro pagine appena prese, in identità.
        unsafe { core::ptr::write_bytes(queue as *mut u8, 0, 4 * 4096) };
        let base = h.base as usize;
        units.push(Unit { base, at: (h.device, h.cap_offset), queue, tail: 0, mark: 0, all: r64(base, FEATURES) >> 6 & 1 != 0 });
    }
    if units.is_empty() {
        return None;
    }
    let table = mem::alloc_pages(fmt::DEVICE_PAGES.trailing_zeros() as usize)?;
    // SAFETY: pagine appena prese, in identità. Voci a zero: tutti passano, come con l'unità spenta.
    unsafe { core::ptr::write_bytes(table as *mut u8, 0, fmt::DEVICE_PAGES * 4096) };
    (0..fmt::DEVICE_PAGES as u64).for_each(|i| flush(table + i * 4096));
    let mut s = State { units, table };
    if !start(&mut s) {
        crate::console::puts("[avviso] IOMMU: un'unità AMD-Vi non parte, protezione spenta\n");
        return None;
    }
    crate::console::puts(&alloc::format!("[ok] IOMMU: {} unità AMD-Vi accese, interni a passaggio diretto, interrupt degli esterni scartati\n", s.units.len()));
    Some(s)
}

fn start(s: &mut State) -> bool {
    let table = s.table;
    let ok = s.units.iter_mut().all(|u| u.start(table));
    if !ok {
        s.units.iter().for_each(|u| u.stop());
    }
    ok
}

/// Dopo S3. Falso: non riparte, e da qui gli esterni restano bloccati.
pub fn wake() -> bool {
    let Some(s) = state() else { return false };
    let ok = start(s);
    if !ok {
        // SAFETY: un solo core.
        unsafe {
            STATE = None;
            FAILED = true;
        }
    }
    ok
}

/// La porta `rid` e i bus sotto di lei passano da un'unità accesa.
pub fn covers(rid: u16, first: u8, last: u8) -> bool {
    let base = ivrs().and_then(|t| tables::amd_unit_below(t, rid, first, last));
    state().is_some_and(|s| s.units.iter().any(|u| base == Some(u.base as u64)))
}

fn entry(s: &State, rid: u16) -> *mut u64 {
    (s.table + rid as u64 * 32) as *mut u64
}

fn first(s: &State, rid: u16) -> u64 {
    // SAFETY: la tabella ha una voce per ogni rid.
    unsafe { entry(s, rid).read_volatile() }
}

/// Scrive la voce di `rid`. L'unità può leggerla a metà: finché non è intera non dà memoria.
fn put(s: &State, rid: u16, e: [u64; 4]) {
    let p = entry(s, rid);
    // SAFETY: la tabella ha una voce per ogni rid.
    unsafe {
        p.write_volatile(fmt::deny(0)[0]);
        for i in [1, 2, 3, 0] {
            core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
            p.add(i).write_volatile(e[i]);
        }
    }
}

/// Le voci dei bus `[first, last]`, o di un dispositivo solo, sono cambiate.
fn forget(s: &mut State, rids: core::ops::RangeInclusive<u16>, did: u16) -> bool {
    for page in rids.start() / 128..=rids.end() / 128 {
        flush(s.table + page as u64 * 4096);
    }
    s.units.iter_mut().fold(true, |ok, u| {
        let done = if u.all && rids.len() > 1 {
            u.forget_all()
        } else {
            u.run(rids.clone().flat_map(|r| [fmt::forget_device(r), fmt::forget_irqs(r)]).chain([fmt::forget_pages(did)]))
        };
        done && ok
    })
}

pub fn deny_buses(first: u8, last: u8) -> bool {
    let Some(s) = state() else { return false };
    let rids = (first as u16) << 8..=(last as u16) << 8 | 0xFF;
    rids.clone().for_each(|r| put(s, r, fmt::deny(DENIED)));
    forget(s, rids, DENIED)
}

fn take_did() -> Option<u16> {
    // SAFETY: un solo core.
    unsafe {
        let d = DIDS.trailing_ones();
        (d < 64).then(|| {
            DIDS |= 1 << d;
            d as u16
        })
    }
}

/// Tabelle nuove con dentro solo `[phys, phys + len)`, e il loro dominio.
fn tables_for(phys: u64, len: u64, perm: u64) -> Option<(u64, u16)> {
    let mut p = Phys;
    let top = p.alloc()?;
    let did = fmt::map(&mut p, top, phys, phys + len, perm, false).and_then(|_| take_did());
    match did {
        Some(_) => flush_tree(&mut p, top, fmt::LEVELS),
        None => free(&mut p, top, fmt::LEVELS),
    }
    did.map(|d| (top, d))
}

pub fn grant(rid: u16, phys: u64, len: u64, write: bool) -> bool {
    let Some(s) = state() else { return false };
    let e = first(s, rid);
    if e & 1 == 0 {
        return false; // interno: niente finestre qui
    }
    let perm = if write { R | W } else { R };
    let did = if let Some(top) = fmt::top(e) {
        let mut p = Phys;
        if fmt::map(&mut p, top, phys, phys + len, perm, false).is_none() {
            return false;
        }
        flush_tree(&mut p, top, fmt::LEVELS);
        did_of(s, rid)
    } else {
        let Some((top, did)) = tables_for(phys, len, perm) else { return false };
        put(s, rid, fmt::window(top, did));
        did
    };
    forget(s, rid..=rid, did)
}

fn did_of(s: &State, rid: u16) -> u16 {
    // SAFETY: seconda parola della voce, dentro la tabella.
    unsafe { entry(s, rid).add(1).read_volatile() as u16 }
}

pub fn revoke(rid: u16) -> bool {
    let Some(s) = state() else { return true };
    let Some(top) = fmt::top(first(s, rid)) else { return true };
    let did = did_of(s, rid);
    put(s, rid, fmt::deny(DENIED));
    if !forget(s, rid..=rid, did) {
        return false; // potrebbe ancora usare le tabelle: meglio perderle che riusarle
    }
    // SAFETY: un solo core.
    unsafe { DIDS &= !(1 << did) };
    free(&mut Phys, top, fmt::LEVELS);
    true
}

/// La scheda interna `rid` vede solo `[phys, phys + len)` e non manda interrupt: il suo driver non ne usa.
pub fn confine(rid: u16, phys: u64, len: u64) -> bool {
    let Some(base) = ivrs().and_then(|t| tables::amd_unit_of(t, rid)) else { return false };
    if !turn_on() {
        return false;
    }
    let Some(s) = state().filter(|s| s.units.iter().any(|u| u.base as u64 == base)) else { return false };
    let Some((top, did)) = tables_for(phys, len, R | W) else { return false };
    put(s, rid, fmt::window(top, did));
    forget(s, rid..=rid, did)
}

/// Tutto fino a 4 GB tranne `[hole, hole + len)`, per la prova sul disco; con `len == 0` torna libero.
pub fn isolate(rid: u16, hole: u64, len: u64) -> bool {
    let Some(s) = state() else { return false };
    let mut p = Phys;
    if len == 0 {
        put(s, rid, [0; 4]);
        return forget(s, rid..=rid, 2);
    }
    let Some(top) = p.alloc() else { return false };
    if fmt::map(&mut p, top, 0, hole, R | W, true).is_none() || fmt::map(&mut p, top, hole + len, 4 << 30, R | W, true).is_none() {
        return false;
    }
    flush_tree(&mut p, top, fmt::LEVELS);
    put(s, rid, fmt::window_irq(top, 2));
    forget(s, rid..=rid, 2)
}

/// Primo accesso rifiutato nel registro (rid, 0, indirizzo, scrittura), che poi si cancella.
pub fn take_fault() -> Option<(u16, u8, u64, bool)> {
    for u in &state()?.units {
        for _ in 0..RING {
            let head = r64(u.base, LOG_HEAD) & 0xFF0;
            if head == r64(u.base, LOG_TAIL) & 0xFF0 {
                break;
            }
            // SAFETY: registro dei guasti dell'unità, `head` dentro la pagina.
            let e = unsafe { core::ptr::read_volatile((u.queue + 8192 + head) as *const [u64; 2]) };
            w64(u.base, LOG_HEAD, (head + 16) & 0xFF0);
            if let Some(f) = fmt::fault(e) {
                return Some(f);
            }
        }
        if r64(u.base, STATUS) & 1 != 0 {
            // Registro pieno: si ferma da solo, e riparte così.
            let c = r64(u.base, CONTROL);
            w64(u.base, CONTROL, c & !LOG_ON);
            wait(|| r64(u.base, STATUS) & 1 << 3 == 0);
            w64(u.base, STATUS, 1);
            w64(u.base, LOG_HEAD, 0);
            w64(u.base, LOG_TAIL, 0);
            w64(u.base, CONTROL, c);
        }
    }
    None
}

fn flush_tree(p: &mut Phys, t: u64, lvl: u8) {
    for i in 0..if lvl > 1 { 512 } else { 0 } {
        if let Some(n) = fmt::below(p.table(t)[i]) {
            flush_tree(p, n, lvl - 1);
        }
    }
    flush(t);
}

fn free(p: &mut Phys, t: u64, lvl: u8) {
    for i in 0..if lvl > 1 { 512 } else { 0 } {
        if let Some(n) = fmt::below(p.table(t)[i]) {
            free(p, n, lvl - 1);
        }
    }
    *p.table(t) = [0; 512];
    mem::free_pages(t, 0);
}
