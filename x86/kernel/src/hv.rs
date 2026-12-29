//! Macchina virtuale (docs/macchina-virtuale.md): nel kernel solo entrare e uscire dall'ospite (AMD-V in
//! `hv/svm.rs`, VT-x in `hv/vmx.rs`) e la sua memoria. L'hardware finto lo fa il gestore in ring 3
//! (`apps/vm`), che non tocca le strutture della CPU: scrive uno `Stato`, qui lo si copia.
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::arch::asm;
use core::net::{IpAddr, Ipv4Addr};

use haiku_cushion::net::Net;
use haiku_desk::apps::macchina::{Immagine, Tratti};
use haiku_cushion::Fpu;

use crate::processo::Processo;
use crate::{console, linuxnet, paging, timer, unimem, user};

#[path = "../../../vm/src/abi.rs"]
pub mod abi;
use abi::*;

mod svm;
mod vmx;

/// Spazio del processo del gestore fra quelli grandi (`paging::big_space`).
const QUALE: usize = 3;
const EFER: u32 = 0xC000_0080;
/// Il gestore in ring 3 (`apps/vm`, rifatto da `apps/build.sh`).
const GESTORE: &[u8] = include_bytes!("../../../apps/bin/vm-x86_64.elf");

#[repr(C, align(4096))]
struct Pagina([u64; 512]);

/// MSR che l'ospite usa diritti: SYSENTER, syscall, FS e GS.
fn msr_liberi() -> [u32; 10] {
    [0x174, 0x175, 0x176, 0xC000_0081, 0xC000_0082, 0xC000_0083, 0xC000_0084, 0xC000_0100, 0xC000_0101, 0xC000_0102]
}

fn pa<T>(p: *const T) -> u64 {
    unimem::phys(p as u64)
}

fn rdmsr(n: u32) -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: MSR che la CPU ha (controllato da `svm`).
    unsafe { asm!("rdmsr", in("ecx") n, out("eax") lo, out("edx") hi, options(nostack)) };
    u64::from(hi) << 32 | u64::from(lo)
}

fn wrmsr(n: u32, v: u64) {
    // SAFETY: come `rdmsr`; EFER.SVME e l'area dell'ospite non cambiano il resto del kernel.
    unsafe { asm!("wrmsr", in("ecx") n, in("eax") v as u32, in("edx") (v >> 32) as u32, options(nostack)) };
}

/// La metà che dipende dal processore.
enum Cpu {
    Niente,
    Amd(svm::Cpu),
    Intel(vmx::Cpu),
}

/// Una macchina virtuale col suo gestore.
/// Da dove si legge l'immagine.
enum Disco {
    /// Copiata nelle prime pagine della macchina (un file che stava già in memoria): quanti byte.
    Memoria(u64),
    /// Resta dov'è (disco di casa o chiavetta) e si legge quando l'ospite la chiede.
    Tratti(Tratti),
}

impl Disco {
    fn lungo(&self) -> u64 {
        match self {
            Disco::Memoria(n) => *n,
            Disco::Tratti(t) => t.len,
        }
    }
}

struct Vm {
    p: Processo,
    cpu: Cpu,
    fpu: Box<Fpu>,
    info: Concessione,
    /// Le connessioni dell'ospite, coi permessi di rete di «Macchina virtuale».
    rete: Box<dyn Net>,
    disco: Disco,
    /// Memoria dell'ospite e file, pagine sparse, e tabelle: vivono con la macchina.
    _pagine: Vec<Box<Pagina>>,
    _tabelle: Vec<Box<paging::Table>>,
    _annidate: Vec<Box<Pagina>>,
}

static mut VM: Option<Box<Vm>> = None;
static ATTIVA: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn vm() -> Option<&'static mut Vm> {
    // SAFETY: una macchina sola, chiamata dal core 0; le sue trappole arrivano sullo stesso core.
    unsafe { (*core::ptr::addr_of_mut!(VM)).as_deref_mut() }
}

/// Il processo in ring 3 che sta girando è il gestore.
pub fn attivo() -> bool {
    ATTIVA.load(core::sync::atomic::Ordering::Relaxed)
}

/// Tabelle annidate: l'indirizzo `i * 4096` dell'ospite è la pagina `pagine[i]`. Torna radice e tabelle.
fn annida(pagine: &[u64], foglia: u64) -> (u64, Vec<Box<Pagina>>) {
    let mut tutte = Vec::new();
    let mut piano: Vec<u64> = pagine.to_vec();
    let mut radice = 0;
    for livello in 0..4 {
        // Sopra le foglie bastano i tre bit dei permessi, uguali per AMD (P, W, U) e Intel (R, W, X).
        let bit = if livello == 0 { foglia } else { 7 };
        let su: Vec<u64> = piano
            .chunks(512)
            .map(|c| {
                let mut t = Box::new(Pagina([0; 512]));
                t.0.iter_mut().zip(c).for_each(|(e, &a)| *e = a | bit);
                radice = pa(&*t as *const Pagina);
                tutte.push(t);
                radice
            })
            .collect();
        piano = su;
    }
    (radice, tutte)
}

/// `n` pagine a zero, sparse: vengono dalla riserva dei programmi Linux e dalla memoria unificata
/// (l'allocatore del kernel, a pagina intera), e ci tornano quando la macchina si spegne.
fn prendi(n: usize, pagine: &mut Vec<Box<Pagina>>) -> Option<Vec<u64>> {
    (0..n)
        .map(|_| {
            // SAFETY: misura non nulla; `alloc_zeroed` dà una `Pagina` valida o nulla.
            let p = unsafe { alloc::alloc::alloc_zeroed(core::alloc::Layout::new::<Pagina>()) }.cast::<Pagina>();
            if p.is_null() {
                return None;
            }
            // SAFETY: appena allocata con la disposizione di `Pagina`.
            pagine.push(unsafe { Box::from_raw(p) });
            Some(pa(p))
        })
        .collect()
}

/// Prepara una macchina con `mb` di memoria che parte dall'immagine `iso`.
pub fn avvia(iso: Immagine, mb: usize) -> Result<(), &'static str> {
    const POCA: &str = "memoria insufficiente";
    let amd = svm::c_e();
    if !amd && !vmx::c_e() {
        return Err("il processore non ha AMD-V o VT-x con tabelle annidate (o è spento nel firmware)");
    }
    let p = Processo::carica(QUALE, GESTORE, (0, 0), &[], &[]).ok_or("il gestore non si carica")?;
    // Le tabelle si sanno solo dopo aver preso la memoria: la CPU si prepara in fondo.
    let cpu = Cpu::Niente;
    // SAFETY: stato di partenza valido per `xrstor`.
    let fpu = Box::new(unsafe { core::mem::transmute::<[u8; 832], Fpu>(clean()) });
    let rete = linuxnet::new("Macchina virtuale");
    let mut v = Box::new(Vm { p, cpu, fpu, info: Concessione::default(), rete, disco: Disco::Memoria(0), _pagine: Vec::new(), _tabelle: Vec::new(), _annidate: Vec::new() });
    let byte: &[u8] = match iso {
        Immagine::Byte(b) => b,
        Immagine::Tratti(_) => &[],
    };
    // 16 MB restano agli altri.
    let quante = byte.len().div_ceil(4096);
    if crate::mem::frames_free() < quante + (mb << 8) + 4096 {
        return Err(POCA);
    }
    prendi(quante, &mut v._pagine).ok_or(POCA)?;
    for (k, pezzo) in byte.chunks(4096).enumerate() {
        let dst = v._pagine[k].0.as_mut_ptr().cast::<u8>();
        // SAFETY: pagina intera, `pezzo` non la supera.
        unsafe { core::ptr::copy_nonoverlapping(pezzo.as_ptr(), dst, pezzo.len()) };
    }
    v.disco = match iso {
        Immagine::Byte(b) => Disco::Memoria(b.len() as u64),
        Immagine::Tratti(t) => Disco::Tratti(t),
    };
    let ram = prendi(mb << 8, &mut v._pagine).ok_or(POCA)?;
    let su_ram = paging::USER_BASE + (1 << 30);
    v._tabelle = paging::big_lent(QUALE, 1, &ram, true).ok_or(POCA)?;
    let (radice, annidate) = annida(&ram, if amd { svm::FOGLIA } else { vmx::FOGLIA });
    v._annidate = annidate;
    v.info = Concessione { op: 0, tasto: u64::MAX, ram: (su_ram, (mb as u64) << 20), disco: v.disco.lungo() };

    v.cpu = if amd { Cpu::Amd(svm::Cpu::new(radice)) } else { Cpu::Intel(vmx::Cpu::new(radice).ok_or("VT-x non si accende")?) };
    // SAFETY: nessuna macchina in corso.
    unsafe { *core::ptr::addr_of_mut!(VM) = Some(v) };
    Ok(())
}

fn clean() -> [u8; 832] {
    let mut b = [0u8; 832];
    (b[0], b[1], b[24], b[25]) = (0x7F, 0x03, 0x80, 0x1F);
    b
}

/// Spegne la macchina e rende la memoria.
pub fn spegni() {
    // SAFETY: il gestore non sta girando.
    unsafe { *core::ptr::addr_of_mut!(VM) = None };
}

/// Un giro della macchina (circa 10 ms); `tasto` come `Concessione::tasto`. `None` = non c'è o si è
/// spenta, e non c'è più.
pub fn passo(tasto: Option<u64>) -> Option<u64> {
    let v = vm()?;
    v.info.tasto = tasto.unwrap_or(u64::MAX);
    let size = core::mem::size_of::<Concessione>() as u64;
    let at = (v.p.rsp + 8 - size) & !15;
    let dst = v.p.bytes(at, size)?.as_ptr() as *mut Concessione;
    // SAFETY: memoria del processo, fermo, allineata a 16.
    unsafe { dst.write(v.info) };
    ATTIVA.store(true, core::sync::atomic::Ordering::Relaxed);
    let esito = user::run_driver(v.p.cr3, v.p.entry, at - 8, at, 2000);
    ATTIVA.store(false, core::sync::atomic::Ordering::Relaxed);
    v.info.op = 1;
    let esito = esito.filter(|&e| e != SPENTO);
    if esito.is_none() {
        spegni();
    }
    esito
}

/// Copia lo schermo dell'ospite (`FB_W` × `FB_H`) in `dst`; vero se è cambiato.
pub fn schermo(dst: &mut [u32]) -> bool {
    let Some(v) = vm() else { return false };
    // La memoria dell'ospite sono le ultime pagine prese.
    let ram = (v.info.ram.1 >> 12) as usize;
    let da = v._pagine.len() - ram + (ram - (FB_SPAZIO >> 12));
    let mut cambiato = false;
    for (pagina, pezzo) in v._pagine[da..].iter().zip(dst.chunks_mut(1024)) {
        // SAFETY: una pagina intera, letta come pixel.
        let px = unsafe { core::slice::from_raw_parts(pagina.0.as_ptr().cast::<u32>(), pezzo.len()) };
        // L'ospite scrive XRGB: alla scrivania serve l'opacità piena.
        for (d, &s) in pezzo.iter_mut().zip(px) {
            cambiato |= *d != s | 0xFF00_0000;
            *d = s | 0xFF00_0000;
        }
    }
    cambiato
}

/// La scrivania apre un'immagine: tutta la memoria che si può, fino a 512 MB.
fn apri(iso: Immagine) -> Result<(), &'static str> {
    spegni();
    let copia = match iso {
        Immagine::Byte(b) => b.len() / 4096,
        Immagine::Tratti(_) => 0,
    };
    let libere = crate::mem::frames_free().saturating_sub(copia + 8192) >> 8;
    avvia(iso, libere.clamp(96, 512))
}

/// Ciò che la finestra «Macchina virtuale» chiede al kernel.
pub static GANCI: haiku_desk::apps::macchina::Ganci = haiku_desk::apps::macchina::Ganci { apri, giro: |t| passo(t).is_some(), schermo, chiudi: spegni };

/// Le chiamate del gestore, tranne `RITORNA` (la gestisce `user`).
pub fn call(nr: u64, a: u64, b: u64) -> u64 {
    let Some(v) = vm() else { return u64::MAX };
    match nr {
        GIRA => gira(v, a) as u64,
        ORA_US => timer::now_us(),
        SCRIVI => {
            if let Some(t) = v.p.bytes(a, b.min(512)).and_then(|t| core::str::from_utf8(t).ok()) {
                console::puts("[vm] ");
                console::puts(t);
            }
            0
        }
        DISCO_LEGGI => disco_leggi(v, a & ((1 << 40) - 1), (a >> 40) as usize, b).into(),
        RETE_APRI => v.rete.connect((Ipv4Addr::from(a as u32), (a >> 32) as u16).into()).map_or(NIENTE, u64::from),
        RETE_STATO => v.rete.ready(a as u32),
        RETE_LEGGI => {
            let n = (a >> 32).min(4096);
            let Some(dst) = v.p.scrivibile(b, n) else { return NIENTE };
            // SAFETY: dentro i dati del gestore, fermo nella trappola.
            let dst = unsafe { core::slice::from_raw_parts_mut(dst, n as usize) };
            v.rete.recv(a as u32, dst).map_or(NIENTE, |n| n as u64)
        }
        RETE_SCRIVI => v.p.bytes(b, (a >> 32).min(4096)).and_then(|d| v.rete.send(a as u32, d)).unwrap_or(0) as u64,
        RETE_CHIUDI => {
            if b == 1 { v.rete.shut(a as u32) } else { v.rete.close(a as u32) }
            0
        }
        RETE_NOME => {
            let nome = v.p.bytes(a, b.min(255)).and_then(|t| core::str::from_utf8(t).ok());
            let ip = nome.and_then(|n| v.rete.resolve(n, false));
            ip.and_then(|v| v.into_iter().find_map(|ip| match ip { IpAddr::V4(a) => Some(u32::from(a).into()), _ => None })).unwrap_or(NIENTE)
        }
        _ => u64::MAX,
    }
}

/// `n` byte dell'immagine dal byte `da`, nel buffer `va` del gestore.
fn disco_leggi(v: &mut Vm, da: u64, n: usize, va: u64) -> bool {
    if n > TRATTO || da + n as u64 > v.disco.lungo() {
        return false;
    }
    // Il buffer sta nei dati del gestore o (kernel e initrd) nella memoria dell'ospite, che vede lì.
    let (ram, lunga) = v.info.ram;
    let nell_ospite = va.checked_sub(ram).is_some_and(|da| da + n as u64 <= lunga);
    let dst = if nell_ospite { Some(va as *mut u8) } else { v.p.scrivibile(va, n as u64) };
    let Some(dst) = dst else { return false };
    // SAFETY: dentro i dati del gestore o la sua concessione, mappati nel processo fermo nella trappola.
    let dst = unsafe { core::slice::from_raw_parts_mut(dst, n) };
    match &v.disco {
        Disco::Tratti(t) => (t.leggi)(t.h, da, dst).is_ok(),
        Disco::Memoria(_) => {
            let mut fatti = 0;
            while fatti < n {
                let at = da as usize + fatti;
                let k = (4096 - at % 4096).min(n - fatti);
                // SAFETY: una pagina intera, letta a byte; `k` non ne esce.
                let p = unsafe { core::slice::from_raw_parts(v._pagine[at / 4096].0.as_ptr().cast::<u8>().add(at % 4096), k) };
                dst[fatti..fatti + k].copy_from_slice(p);
                fatti += k;
            }
            true
        }
    }
}

/// Fa girare l'ospite con lo `Stato` del gestore e glielo restituisce.
fn gira(v: &mut Vm, va: u64) -> bool {
    let size = core::mem::size_of::<Stato>() as u64;
    if va % 8 != 0 {
        return false;
    }
    let Some(dst) = v.p.scrivibile(va, size) else { return false };
    let dst = dst.cast::<Stato>();
    // SAFETY: dentro i dati del gestore, fermo nella trappola; ogni valore di `Stato` è valido.
    let mut s = unsafe { dst.read() };
    match &mut v.cpu {
        Cpu::Amd(c) => c.gira(&mut s, &mut v.fpu),
        Cpu::Intel(c) => c.gira(&mut s, &mut v.fpu),
        Cpu::Niente => return false,
    }
    // SAFETY: come la lettura.
    unsafe { dst.write(s) };
    true
}

/// Dove non c'è `fw_cfg` (Bochs): i due file sul secondo disco ATA, dopo un settore con «HVDISCO1» e le
/// lunghezze.
#[cfg(feature = "vm-prova")]
fn dal_disco() -> Vec<Vec<u8>> {
    let mut testa = [0u8; 512];
    if !crate::ata::read_sector_on(true, 0, &mut testa) || &testa[..8] != b"HVDISCO1" {
        return Vec::new();
    }
    let mut lba = 1;
    (0..2)
        .map(|i| {
            let n = u32::from_le_bytes(core::array::from_fn(|k| testa[8 + 4 * i + k])) as usize;
            let mut f = alloc::vec![0; n.next_multiple_of(512)];
            for pezzo in f.chunks_mut(512) {
                let mut s = [0u8; 512];
                crate::ata::read_sector_on(true, lba, &mut s);
                pezzo.copy_from_slice(&s);
                lba += 1;
            }
            f.truncate(n);
            f
        })
        .collect()
}

#[cfg(feature = "vm-prova")]
static mut ISO_PROVA: Vec<u8> = Vec::new();

/// Prova (`scripts/test-vm.sh`): immagine ISO e comando arrivano da `fw_cfg` o dal secondo disco; quando l'ospite
/// ha la shell le si scrive un comando.
#[cfg(feature = "vm-prova")]
pub fn prova() {
    let mut disco = dal_disco();
    let mut file = |i: usize, n| crate::fwcfg::file(n).into_iter().next().map(|f| f.1).or_else(|| disco.get_mut(i).map(core::mem::take).filter(|f| !f.is_empty()));
    let Some(iso) = file(0, "vm-iso") else { return };
    // Si legge a tratti, come un file sul disco.
    let n = iso.len() as u64;
    // SAFETY: prima di `avvia`, un filo solo; poi solo letta.
    unsafe { *core::ptr::addr_of_mut!(ISO_PROVA) = iso };
    let leggi = |_, at: u64, o: &mut [u8]| {
        // SAFETY: nessuno la scrive più.
        let iso = unsafe { &*core::ptr::addr_of!(ISO_PROVA) };
        o.copy_from_slice(&iso[at as usize..][..o.len()]);
        Ok(())
    };
    if let Err(e) = avvia(Immagine::Tratti(Tratti { h: 0, len: n, leggi }), 256) {
        console::puts("[vm] non parte: ");
        console::puts(e);
        console::puts("\n[vm] prova finita\n");
        return;
    }
    let comando = file(1, "vm-comando").unwrap_or_default();
    let (mut scritti, inizio) = (0, timer::now_us());
    let mut dopo = 0;
    while timer::now_us() - inizio < 240_000_000 {
        // La shell è pronta quando l'ospite aspetta per un po'.
        let tasto = comando.get(scritti).map(|&b| SERIALE | u64::from(b)).filter(|_| dopo > 50);
        match passo(tasto) {
            Some(e) => {
                scritti += usize::from(tasto.is_some());
                dopo = if e == FERMO && timer::now_us() - inizio > 2_000_000 { dopo + 1 } else { dopo };
                if e == FERMO {
                    // SAFETY: aspetta il prossimo tick.
                    unsafe { asm!("sti", "hlt", "cli", options(nomem, nostack)) };
                }
            }
            None => {
                console::puts("[vm] spenta\n");
                break;
            }
        }
    }
    console::puts("[vm] secondi: ");
    console::put_dec(((timer::now_us() - inizio) / 1_000_000) as u32);
    spegni();
    console::puts("\n[vm] prova finita\n");
}
