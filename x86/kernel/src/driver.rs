//! Un driver in un processo a sé (docs/driver-processo.md): vede solo la sua scheda PCI, i suoi
//! registri e la sua memoria DMA. Il kernel lo chiama e lui torna: niente fili suoi.
use core::alloc::Layout;

use crate::processo::{Processo, FINESTRA, REGISTRI};
use crate::{console, paging, pci, timer, user};

#[path = "../../../drv/abi.rs"]
pub mod abi;
use abi::{Concessione, Zona};

/// Numero del processo (`paging::big_space`).
pub const QUALE: usize = 1;
/// Memoria DMA di un driver.
const DMA: usize = 4 << 20;
/// Spazio in `abi::ALTO` per il codice di un driver chiuso (codice, costanti, dati).
const ALTO: usize = 16 << 20;
/// Scostamento di `dati` nella finestra del processo.
const DATI: usize = 8 << 20;

struct Driver {
    p: Processo,
    d: pci::Dev,
    info: Concessione,
    /// Registri di configurazione di MSI e MSI-X: scriverli farebbe scrivere la scheda dove vuole.
    vietati: [core::ops::Range<u8>; 2],
    sigillato: bool,
}

static mut DRIVER: Option<Driver> = None;

fn driver() -> Option<&'static mut Driver> {
    // SAFETY: un driver solo, chiamato dal core 0; le sue trappole arrivano sullo stesso core.
    unsafe { (*core::ptr::addr_of_mut!(DRIVER)).as_mut() }
}

/// Carica `elf` e gli concede la scheda `d`. Ogni scheda resta spenta (niente DMA) finché non c'è.
///
/// Senza IOMMU il DMA del driver arriva ovunque: parte solo se la persona l'ha accettato (`rischio`).
pub fn avvia(elf: &[u8], d: pci::Dev, rischio: bool) -> Option<()> {
    avvia_con(elf, d, None, rischio)
}

/// Come `avvia`, dando al driver anche `dati` e la memoria dove caricarli come codice.
pub fn avvia_con(elf: &[u8], d: pci::Dev, dati: Option<&[u8]>, rischio: bool) -> Option<()> {
    // Le BAR di memoria, in fila nella finestra dei registri.
    let (mut bar, mut reg, mut n, mut at) = ([Zona::default(); 6], [(0u64, 0usize); 6], 0, 0usize);
    let mut i = 0;
    while i < 6 {
        let lo = pci::read(d.bus, d.dev, d.func, 0x10 + 4 * i);
        let (pa, len) = if lo & 1 == 0 { pci::bar(d, i) } else { (0, 0) };
        let len = len as usize;
        // Sotto una pagina la finestra mostrerebbe i registri dei vicini.
        if pa != 0 && len >= 4096 && at + len <= paging::FINESTRE {
            bar[i as usize] = Zona { va: paging::USER_BASE + (REGISTRI + at) as u64, pa, len: len as u64 };
            reg[n] = (pa, len);
            (n, at) = (n + 1, at + len.next_multiple_of(4096));
        }
        i += if lo & 7 == 4 { 2 } else { 1 };
    }
    // SAFETY: misura non nulla.
    let dma = unsafe { alloc::alloc::alloc_zeroed(Layout::from_size_align(DMA, 2 << 20).ok()?) };
    if dma.is_null() {
        return None;
    }
    let (mut copia, mut alto) = (Zona::default(), Zona::default());
    if let Some(x) = dati {
        let size = x.len().next_multiple_of(2 << 20);
        // SAFETY: misure non nulle.
        let (c, a) = unsafe {
            let l = |n| Layout::from_size_align(n, 2 << 20).ok();
            (alloc::alloc::alloc_zeroed(l(size.max(2 << 20))?), alloc::alloc::alloc_zeroed(l(ALTO)?))
        };
        if c.is_null() || a.is_null() {
            return None;
        }
        // SAFETY: `c` ha almeno `x.len()` byte appena dati.
        unsafe { core::ptr::copy_nonoverlapping(x.as_ptr(), c, x.len()) };
        copia = Zona { va: paging::USER_BASE + (FINESTRA + DATI) as u64, pa: c as u64, len: x.len() as u64 };
        alto = Zona { va: abi::ALTO, pa: a as u64, len: ALTO as u64 };
    }
    let p = Processo::carica(QUALE, elf, (dma as u64, DMA), &[(FINESTRA + DATI, copia.pa, (copia.len as usize).next_multiple_of(2 << 20), false)], &reg[..n])?;
    if alto.len != 0 && !paging::big_high(1, alto.pa, ALTO) {
        return None;
    }
    let mut vietati = [0..0, 0..0];
    let mut c = (pci::read(d.bus, d.dev, d.func, 0x34) & 0xFC) as u8;
    for _ in 0..48 {
        if c == 0 {
            break;
        }
        let head = pci::read(d.bus, d.dev, d.func, c);
        match head as u8 {
            0x05 => vietati[0] = c..c.saturating_add(24),
            0x11 => vietati[1] = c..c.saturating_add(12),
            _ => {}
        }
        c = (head >> 8) as u8 & 0xFC;
    }
    // Spenta mentre cambia il suo dominio.
    pci::write(d.bus, d.dev, d.func, 4, pci::read(d.bus, d.dev, d.func, 4) & !4);
    let confinato = crate::iommu::confine(d.bus, d.dev, d.func, dma as u64, DMA as u64);
    console::puts(if confinato { "[driver] IOMMU: la scheda vede solo la sua memoria\n" } else { "[driver] niente IOMMU: DMA non confinato\n" });
    if !confinato && !rischio {
        return None;
    }
    let info = Concessione {
        op: 0,
        arg: 0,
        bar,
        dma: Zona { va: paging::USER_BASE + FINESTRA as u64, pa: dma as u64, len: DMA as u64 },
        confinato: confinato as u64,
        dati: copia,
        alto,
    };
    // Registri e DMA accesi.
    pci::write(d.bus, d.dev, d.func, 4, pci::read(d.bus, d.dev, d.func, 4) | 6);
    // SAFETY: nessun driver in corso.
    unsafe { *core::ptr::addr_of_mut!(DRIVER) = Some(Driver { p, d, info, vietati, sigillato: false }) };
    Some(())
}

pub fn acceso() -> bool {
    driver().is_some()
}

/// Chiede `op` al driver e aspetta. `None` se non c'è, se si è guastato o se non è tornato in tempo:
/// allora è fermato e la scheda non fa più DMA.
pub fn chiama(op: u64, arg: u64) -> Option<u64> {
    let _t = crate::misure::qui(crate::misure::MK_DRIVER);
    let dr = driver()?;
    (dr.info.op, dr.info.arg) = (op, arg);
    // La concessione sta in cima allo stack, rifatta a ogni chiamata.
    let size = core::mem::size_of::<Concessione>() as u64;
    let at = (dr.p.rsp + 8 - size) & !15;
    let dst = dr.p.bytes(at, size)?.as_ptr() as *mut u8;
    // SAFETY: memoria del processo, fermo.
    unsafe { core::ptr::copy_nonoverlapping((&dr.info as *const Concessione).cast::<u8>(), dst, size as usize) };
    let esito = user::run_driver(&dr.p, at - 8, at, 1000);
    if esito.is_none() {
        let d = dr.d;
        pci::write(d.bus, d.dev, d.func, 4, pci::read(d.bus, d.dev, d.func, 4) & !4);
        console::puts("[driver] fermato: scheda senza DMA\n");
        // SAFETY: il processo non gira più.
        unsafe { *core::ptr::addr_of_mut!(DRIVER) = None };
    }
    esito
}

/// Le chiamate del driver, tranne `RITORNA` (la gestisce `user`).
pub fn call(nr: u64, a: u64, b: u64) -> u64 {
    let Some(dr) = driver() else { return u64::MAX };
    let d = dr.d;
    match nr {
        abi::CFG_LEGGI if a < 256 => pci::read(d.bus, d.dev, d.func, a as u8 & !3) as u64,
        abi::CFG_SCRIVI if a < 256 => {
            let r = a as u8 & !3;
            // Le BAR e la ROM restano dove il kernel le ha date.
            if matches!(r, 0x10..=0x27 | 0x30) || dr.vietati.iter().any(|v| v.start < r.saturating_add(4) && r < v.end) {
                return 0;
            }
            pci::write(d.bus, d.dev, d.func, r, b as u32);
            1
        }
        abi::SIGILLA => {
            const MB2: u64 = 2 << 20;
            if dr.sigillato || dr.info.alto.len == 0 || a % MB2 != 0 || b % MB2 != 0 || a.saturating_add(b) > dr.info.alto.len {
                return 0;
            }
            dr.sigillato = true;
            paging::big_seal(1, (a / MB2) as usize, (b / MB2) as usize);
            1
        }
        abi::ORA_US => timer::now_us(),
        abi::SCRIVI => {
            if let Some(t) = dr.p.bytes(a, b.min(512)).and_then(|t| core::str::from_utf8(t).ok()) {
                console::puts(t);
            }
            0
        }
        _ => u64::MAX,
    }
}

/// Prova in QEMU (`scripts/test-driver.sh`): il programma arriva da `fw_cfg`.
#[cfg(feature = "driver-prova")]
pub fn prova() {
    let Some((_, elf)) = crate::fwcfg::file("driver").into_iter().next() else { return };
    let mut edu = None;
    pci::scan(|d| {
        if (d.vendor, pci::read(d.bus, d.dev, d.func, 0) >> 16) == (0x1234, 0x11e8) {
            edu = Some(d);
        }
    });
    if edu.and_then(|d| avvia(&elf, d, false)).is_none() {
        console::puts("[driver] non si avvia\n[driver] prova finita\n");
        return;
    }
    let r = chiama(1, 0);
    console::puts(if r == Some(15) { "[driver] registri, PCI e DMA ok\n" } else { "[driver] ERRORE nella prova\n" });
    if r != Some(15) {
        console::put_dec(r.unwrap_or(99) as u32);
    }
    // Il driver ordina alla scheda di scrivere in una pagina del kernel: l'IOMMU la ferma.
    static mut SPIA: [u64; 512] = [7; 512];
    while crate::iommu::take_fault().is_some() {}
    let spia = core::ptr::addr_of!(SPIA) as u64;
    chiama(3, spia);
    // SAFETY: solo la prova la tocca.
    let intatta = unsafe { core::ptr::read_volatile(spia as *const u64) } == 7;
    // L'unità AMD di QEMU 8.2 non registra i guasti: lì vale la pagina intatta.
    console::puts(if intatta && (crate::iommu::take_fault().is_some() || crate::amdvi::on()) { "[driver] DMA fuori zona bloccato\n" } else { "[driver] ERRORE: DMA fuori zona passato\n" });
    console::puts(if chiama(2, 0).is_none() && chiama(1, 0).is_none() { "[driver] fuori dal suo spazio: fermato\n" } else { "[driver] ERRORE: non fermato\n" });
    console::puts("[driver] prova finita\n");
}

/// Prova in QEMU (`scripts/test-wl.sh`): il programma e il driver Broadcom arrivano da `fw_cfg`; nessun
/// emulatore ha la scheda, al suo posto c'è `edu`. Il driver vero deve girare nel recinto e arrendersi.
#[cfg(feature = "wl-prova")]
pub fn prova_wl() {
    let file = |n| crate::fwcfg::file(n).into_iter().next();
    let (Some((_, elf)), Some((_, blob))) = (file("prog-wl"), file("blob-wl")) else { return };
    let mut edu = None;
    pci::scan(|d| {
        if (d.vendor, pci::read(d.bus, d.dev, d.func, 0) >> 16) == (0x1234, 0x11e8) {
            edu = Some(d);
        }
    });
    if edu.and_then(|d| avvia_con(&elf, d, Some(&blob), true)).is_none() {
        console::puts("[wl] non si avvia\n[wl] prova finita\n");
        return;
    }
    match chiama(1, 0x14E4_43A0) {
        Some(e) => {
            console::puts("[wl] wlc_attach: esito ");
            console::put_dec(e as u32);
            console::puts("\n");
        }
        None => console::puts("[wl] driver fermato\n"),
    }
    console::puts("[wl] prova finita\n");
}
