//! Driver virtio-gpu 2D (docs/virtio-gpu.md): microkernel di risorsa `gpu-virtio`.
//!
//! Registri qui, logica nel crate `haiku-virtio`. Una sola coda (controlq), comandi con fence,
//! attesa in polling con budget (il kernel non ha ancora APIC né MSI-X). Lo schermo è una
//! risorsa 2D appoggiata **direttamente** sul buffer di lavoro (`fb::BACK`): un flush manda al
//! dispositivo solo il rettangolo cambiato, la CPU non copia pixel. Memoria presa all'avvio:
//! nessuna allocazione nel percorso dei comandi. Provato solo in QEMU; hardware vero: non esiste
//! (virtio è solo virtuale).

use core::ptr::{read_volatile, write_volatile};

use haiku_fusion::{unit_value, Backend, DevClass, DeviceSpec, FromDevice, Measure, ToDevice};
use haiku_mk::{Error as MkError, Kind, Manifest, Microkernel, Queue as MkQueue, Stats, Status};
use haiku_virtio::gpu::{self, Cmd, Rect};
use haiku_virtio::{common as cc, negotiate, status as st, Caps, Error, Mem, Queue, Seg};

use crate::blkdev::{mapped, Dma};
use crate::console::{put_dec, puts};
use crate::{fb, pci, timer};

/// Voci della coda (QEMU ne offre 256: ne bastano poche, i comandi sono sincroni).
const QN: usize = 16;
/// Comandi al massimo in un gruppo (uno slot da 1 KB a testa in una pagina).
const SLOTS: usize = 4;
/// Budget di attesa di un gruppo di comandi, in µs (polling).
const WAIT_US: u64 = 200_000;
const SCREEN: u32 = 1;
const SCRATCH: u32 = 2;
/// Risorsa di prova per fusion: 256×256 a 32 bit (256 KB, 2^6 pagine).
const SCR_W: u32 = 256;
const SCR_BYTES: usize = (SCR_W * SCR_W * 4) as usize;

/// Coda, comandi e risorsa di prova: 4 KB + 4 KB + 256 KB presi all'avvio.
pub const MANIFEST: Manifest = Manifest {
    name: "gpu-virtio",
    kind: Kind::Gpu,
    archs: &[haiku_mk::Arch::X86_64],
    required: false,
    bytes: 8192 + SCR_BYTES,
    queue_depth: QN,
    deps: &[Kind::Memory],
};

struct Phys;

impl Mem for Phys {
    fn r16(&self, a: u64) -> u16 {
        unsafe { read_volatile(a as *const u16) }
    }
    fn r32(&self, a: u64) -> u32 {
        unsafe { read_volatile(a as *const u32) }
    }
    fn w16(&mut self, a: u64, v: u16) {
        unsafe { write_volatile(a as *mut u16, v) }
    }
    fn w32(&mut self, a: u64, v: u32) {
        unsafe { write_volatile(a as *mut u32, v) }
    }
    fn w64(&mut self, a: u64, v: u64) {
        unsafe { write_volatile(a as *mut u64, v) }
    }
}

/// Registri a 8, 16 e 32 bit della struttura comune.
#[derive(Clone, Copy)]
struct Regs(usize);

impl Regs {
    fn r8(self, o: usize) -> u8 {
        unsafe { read_volatile((self.0 + o) as *const u8) }
    }
    fn w8(self, o: usize, v: u8) {
        unsafe { write_volatile((self.0 + o) as *mut u8, v) }
    }
    fn r16(self, o: usize) -> u16 {
        unsafe { read_volatile((self.0 + o) as *const u16) }
    }
    fn w16(self, o: usize, v: u16) {
        unsafe { write_volatile((self.0 + o) as *mut u16, v) }
    }
    fn r32(self, o: usize) -> u32 {
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn w32(self, o: usize, v: u32) {
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
    fn w64(self, o: usize, v: u64) {
        self.w32(o, v as u32);
        self.w32(o + 4, (v >> 32) as u32);
    }
}

pub struct Gpu {
    regs: Regs,
    bell: usize,
    q: Queue<QN>,
    _qmem: Dma,
    cmd: Dma,
    scratch: Dma,
    fence: u64,
    /// Gruppo in volo: comando e fence per slot, quanti, quanti già tornati.
    pend: [(Cmd, u64); SLOTS],
    npend: usize,
    got: usize,
    scanout: u32,
    pub display: Rect,
    /// Risorsa dello schermo legata al buffer di lavoro: (larghezza, altezza).
    screen: Option<(u32, u32)>,
    running: bool,
    stats: Stats,
}

static mut GPU: Option<Gpu> = None;

fn gpu() -> Option<&'static mut Gpu> {
    // SAFETY: kernel a un solo core; il driver si usa solo dal ciclo principale.
    unsafe { (*core::ptr::addr_of_mut!(GPU)).as_mut().filter(|g| g.running) }
}

/// Indirizzo fisico di una BAR di memoria (32 o 64 bit).
fn bar(d: pci::Dev, n: u8) -> u64 {
    let reg = 0x10 + 4 * n;
    let lo = pci::read(0, d.dev, d.func, reg);
    let hi = if lo & 0x6 == 0x4 { pci::read(0, d.dev, d.func, reg + 4) } else { 0 };
    (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64
}

impl Gpu {
    fn probe() -> Result<Gpu, Error> {
        let mut found = None;
        pci::scan(|d| {
            if d.vendor == haiku_virtio::VENDOR && pci::read(0, d.dev, d.func, 0) >> 16 == haiku_virtio::DEV_GPU as u32 {
                found.get_or_insert(d);
            }
        });
        let d = found.ok_or(Error::NoCaps)?;
        let mut cfg = [0u8; 256];
        for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&pci::read(0, d.dev, d.func, 4 * i as u8).to_le_bytes());
        }
        let caps = Caps::parse(&cfg)?;
        if caps.msix {
            puts("[vgpu] MSI-X offerto, non usato: il kernel non ha APIC, resto in polling\n");
        }
        let at = |c: haiku_virtio::Cap, len: u64| {
            let a = bar(d, c.bar) + c.offset as u64;
            (c.bar < 6 && a > c.offset as u64 && mapped(a, len)).then_some(a as usize)
        };
        let common = at(caps.common, 0x38).ok_or(Error::NoCaps)?;
        let notify = at(caps.notify, caps.notify.length as u64).ok_or(Error::NoCaps)?;
        // Memoria e bus master accesi.
        pci::write(d.dev, d.func, 0x04, pci::read(0, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
        let r = Regs(common);
        r.w8(cc::STATUS, 0);
        if !crate::blkdev::wait_until(WAIT_US, || r.r8(cc::STATUS) == 0) {
            return Err(Error::Timeout);
        }
        r.w8(cc::STATUS, st::ACK | st::DRIVER);
        let feat = |sel: u32| {
            r.w32(cc::DF_SELECT, sel);
            r.r32(cc::DF) as u64
        };
        let ok = negotiate(feat(0) | feat(1) << 32, 0).inspect_err(|_| r.w8(cc::STATUS, st::FAILED))?;
        for sel in 0..2 {
            r.w32(cc::GF_SELECT, sel);
            r.w32(cc::GF, (ok >> (32 * sel)) as u32);
        }
        r.w8(cc::STATUS, st::ACK | st::DRIVER | st::FEATURES_OK);
        if r.r8(cc::STATUS) & st::FEATURES_OK == 0 {
            r.w8(cc::STATUS, st::FAILED);
            return Err(Error::Features);
        }
        // Coda 0 (controlq), ridotta a QN voci.
        r.w16(cc::Q_SELECT, 0);
        let size = r.r16(cc::Q_SIZE).min(QN as u16);
        let qmem = Dma::new(0).ok_or(Error::QueueSize)?;
        let q = Queue::<QN>::new(size, qmem.phys, &mut Phys)?;
        r.w16(cc::Q_SIZE, size);
        r.w16(cc::Q_MSIX, 0xFFFF);
        let (de, av, us) = q.addrs();
        r.w64(cc::Q_DESC, de);
        r.w64(cc::Q_DRIVER, av);
        r.w64(cc::Q_DEVICE, us);
        let bell = notify + (caps.notify_at(r.r16(cc::Q_NOTIFY_OFF)) - caps.notify.offset) as usize;
        r.w16(cc::Q_ENABLE, 1);
        r.w8(cc::STATUS, st::ACK | st::DRIVER | st::FEATURES_OK | st::DRIVER_OK);
        let mut g = Gpu {
            regs: r,
            bell,
            q,
            _qmem: qmem,
            cmd: Dma::new(0).ok_or(Error::QueueSize)?,
            scratch: Dma::new(6).ok_or(Error::QueueSize)?,
            fence: 0,
            pend: [(Cmd::DisplayInfo, 0); SLOTS],
            npend: 0,
            got: 0,
            scanout: 0,
            display: Rect::default(),
            screen: None,
            running: true,
            stats: Stats::default(),
        };
        g.run(&[Cmd::DisplayInfo])?;
        let (s, d) = gpu::first_display(g.reply(0)).ok_or(Error::Reply(gpu::OK_DISPLAY_INFO))?;
        (g.scanout, g.display) = (s, d);
        let scr = Rect { x: 0, y: 0, w: SCR_W, h: SCR_W };
        let a = g.scratch.phys;
        g.run(&[Cmd::Create2d { id: SCRATCH, w: SCR_W, h: SCR_W }, Cmd::Attach { id: SCRATCH, addr: a, len: SCR_BYTES as u32 }])?;
        g.run(&[Cmd::Transfer { id: SCRATCH, r: scr, offset: 0 }])?;
        Ok(g)
    }

    fn reply(&self, slot: usize) -> &[u8] {
        let at = self.cmd.phys as usize + slot * 1024 + 512;
        unsafe { core::slice::from_raw_parts(at as *const u8, gpu::DISPLAY_INFO_LEN) }
    }

    /// Mette in coda un gruppo di comandi (al massimo `SLOTS`), ognuno con la sua fence, e suona
    /// il campanello una volta. Non aspetta: le risposte le raccoglie `wait`.
    fn submit(&mut self, cmds: &[Cmd]) -> Result<(), Error> {
        self.wait()?;
        if cmds.len() > SLOTS || !self.running {
            self.stats.rejected += 1;
            return Err(Error::Full);
        }
        let base = self.cmd.phys;
        for (i, c) in cmds.iter().enumerate() {
            self.fence += 1;
            let at = base + i as u64 * 1024;
            let buf = unsafe { core::slice::from_raw_parts_mut(at as *mut u8, 1024) };
            let n = c.encode(self.fence, buf);
            buf[512..512 + gpu::HDR].fill(0);
            let segs = [Seg { addr: at, len: n as u32, write: false }, Seg { addr: at + 512, len: c.reply_len() as u32, write: true }];
            self.q.push(&mut Phys, &segs)?;
            self.pend[i] = (*c, self.fence);
            self.npend = i + 1;
            self.stats.accepted += 1;
        }
        unsafe { write_volatile(self.bell as *mut u16, 0) };
        Ok(())
    }

    /// Aspetta (polling, al massimo `WAIT_US`) le risposte del gruppo in volo e le controlla.
    fn wait(&mut self) -> Result<(), Error> {
        if self.npend == 0 {
            return Ok(());
        }
        let mut left = self.npend - self.got;
        let end = timer::now_us() + WAIT_US;
        while left > 0 {
            match self.q.pop(&Phys)? {
                Some(_) => {
                    left -= 1;
                    self.got += 1;
                }
                None if timer::now_us() > end => return Err(Error::Timeout),
                None => core::hint::spin_loop(),
            }
        }
        let n = core::mem::take(&mut self.npend);
        self.got = 0;
        self.stats.completed += n as u32;
        for i in 0..n {
            let (c, f) = self.pend[i];
            c.check(f, self.reply(i))?;
        }
        Ok(())
    }

    /// Gruppo sincrono: invio e attesa.
    fn run(&mut self, cmds: &[Cmd]) -> Result<(), Error> {
        self.submit(cmds)?;
        self.wait()
    }

    /// Manda all'host il rettangolo (in pixel della risorsa) e lo mostra: due comandi, un
    /// campanello, senza attesa (come il driver Linux). L'attesa la fa `sync` prima del disegno.
    fn present(&mut self, id: u32, r: Rect, pitch: u32) -> Result<(), Error> {
        self.submit(&[Cmd::Transfer { id, r, offset: r.offset(pitch) }, Cmd::Flush { id, r }])
    }

    fn stop(&mut self) {
        self.regs.w8(cc::STATUS, 0);
        self.running = false;
        self.screen = None;
        self.npend = 0;
    }
}

impl Microkernel for Gpu {
    fn manifest(&self) -> Manifest {
        MANIFEST
    }
    fn status(&self) -> Status {
        if self.running { Status::Ready } else { Status::Stopped }
    }
    fn stats(&self) -> Stats {
        self.stats
    }
}

fn fail(what: &str, e: Error) {
    puts("[vgpu] ");
    puts(what);
    puts(": errore ");
    puts(match e {
        Error::NoCaps => "capability o BAR non valide",
        Error::NoVersion1 => "solo virtio legacy",
        Error::Features => "feature rifiutate",
        Error::QueueSize => "coda o memoria",
        Error::Full => "coda piena",
        Error::BadUsed => "risposta fuori coda",
        Error::Reply(_) => "risposta del dispositivo",
        Error::Timeout => "nessuna risposta entro il budget",
    });
    puts("\n");
}

/// Attivazione del microkernel: trova il dispositivo, negozia, legge lo schermo.
pub fn init() -> bool {
    match Gpu::probe() {
        Ok(g) => {
            puts("[ok] virtio-gpu: schermo ");
            put_dec(g.display.w);
            puts("x");
            put_dec(g.display.h);
            puts(", coda ");
            put_dec(g.q.size() as u32);
            puts(" voci, polling con budget ");
            put_dec((WAIT_US / 1000) as u32);
            puts(" ms\n");
            unsafe { *core::ptr::addr_of_mut!(GPU) = Some(g) };
            true
        }
        Err(Error::NoCaps) if !present() => false,
        Err(e) => {
            fail("avvio", e);
            false
        }
    }
}

/// C'è un dispositivo virtio-gpu sul bus (anche se non è partito)?
fn present() -> bool {
    let mut p = false;
    pci::scan(|d| p |= d.vendor == haiku_virtio::VENDOR && pci::read(0, d.dev, d.func, 0) >> 16 == haiku_virtio::DEV_GPU as u32);
    p
}

pub fn active() -> bool {
    gpu().is_some()
}

/// Lega lo schermo al buffer di lavoro. Con VBE: stessa misura dello schermo VBE. Senza: misura
/// del dispositivo. Se un comando fallisce il driver si ferma e resta lo schermo VBE.
pub fn bind(vbe: Option<fb::Fb>) -> Option<fb::Fb> {
    let Some(g) = gpu() else { return vbe };
    let f = match vbe {
        Some(f) => f,
        None => match fb::Fb::gpu_only(g.display.w as i32, g.display.h as i32) {
            Some(f) => f,
            None => return None,
        },
    };
    let (w, h) = (f.w as u32, f.h as u32);
    let r = Rect { x: 0, y: 0, w, h };
    let ok = g
        .run(&[
            Cmd::Create2d { id: SCREEN, w, h },
            Cmd::Attach { id: SCREEN, addr: fb::BACK as u64, len: w * h * 4 },
            Cmd::Scanout { scanout: g.scanout, id: SCREEN, r },
        ])
        .and_then(|_| g.present(SCREEN, r, w * 4))
        .and_then(|_| g.wait());
    match ok {
        Ok(()) => {
            g.screen = Some((w, h));
            puts("[ok] virtio-gpu: schermo legato al buffer di lavoro ");
            put_dec(w);
            puts("x");
            put_dec(h);
            puts(if f.has_vram() { ", VBE resta di riserva\n" } else { ", senza VBE\n" });
            Some(f)
        }
        Err(e) => {
            fail("schermo", e);
            g.stop();
            puts("[mk] gpu-virtio: fermo, resta lo schermo VBE\n");
            f.has_vram().then_some(f)
        }
    }
}

/// Flush di un rettangolo del buffer di lavoro sullo schermo virtio. Falso se il driver non è
/// attivo (il chiamante copia allora sulla VRAM VBE). Un errore ferma il driver: ripiego su VBE.
pub fn flush(x: i32, y: i32, w: i32, h: i32) -> bool {
    let Some(g) = gpu() else { return false };
    let Some((sw, sh)) = g.screen else { return false };
    let Some(r) = Rect::clip(x, y, w, h, sw, sh) else { return true };
    if let Err(e) = g.present(SCREEN, r, sw * 4) {
        fail("flush", e);
        g.stop();
        puts("[mk] gpu-virtio: fermo, ripiego su VBE\n");
        return false;
    }
    true
}

/// Aspetta che il dispositivo abbia letto l'ultimo flush: va chiamata prima di ridisegnare il
/// buffer di lavoro (lo fa `Fb::back_px`). Senza flush in volo non costa nulla.
pub fn sync() {
    let Some(g) = gpu() else { return };
    if let Err(e) = g.wait() {
        fail("attesa", e);
        g.stop();
        puts("[mk] gpu-virtio: fermo, ripiego su VBE\n");
    }
}

/// Stato e contatori per il monolite (quote e permessi, niente scelte).
pub fn status() -> (Status, Stats) {
    match unsafe { (*core::ptr::addr_of!(GPU)).as_ref() } {
        Some(g) => (g.status(), g.stats()),
        None => (Status::Stopped, Stats::default()),
    }
}

/// Riga di stato del microkernel nel log di avvio.
pub fn report() {
    let (s, st) = status();
    puts(if s == Status::Ready { "[mk] gpu-virtio pronto: comandi accettati " } else { "[mk] gpu-virtio fermo: comandi accettati " });
    put_dec(st.accepted);
    puts(", completati ");
    put_dec(st.completed);
    puts(", rifiutati ");
    put_dec(st.rejected);
    puts("\n");
}

/// Media in µs su 16 prove: (tempo fino allo schermo, tempo di CPU per l'invio).
fn avg_us(mut send: impl FnMut()) -> (u32, u32) {
    let (mut all, mut cpu) = (0, 0);
    for _ in 0..16 {
        let t0 = timer::now_ns();
        send();
        let t1 = timer::now_ns();
        sync();
        all += timer::now_ns() - t0;
        cpu += t1 - t0;
    }
    ((all / 16_000) as u32, (cpu / 16_000) as u32)
}

fn line(what: &str, w: i32, h: i32, full: (u32, u32), small: (u32, u32)) {
    puts("[profilo] flush ");
    puts(what);
    puts(" ");
    put_dec(w as u32);
    puts("x");
    put_dec(h as u32);
    for (name, (all, cpu)) in [(": pieno ", full), (", 64x64 ", small)] {
        puts(name);
        put_dec(all);
        puts(" us (CPU ");
        put_dec(cpu);
        puts(" us)");
    }
    puts(", media di 16, misurato\n");
}

/// Misure per il profilo macchina: flush a schermo pieno e di un rettangolo 64×64, virtio-gpu
/// contro copia nella VRAM VBE (se c'è). Per virtio "CPU" è il solo invio: il resto lo fa l'host
/// mentre la CPU disegna il fotogramma dopo.
pub fn bench(f: &fb::Fb) {
    if gpu().and_then(|g| g.screen).is_none() {
        return;
    }
    let (w, h) = (f.w, f.h);
    let full = avg_us(|| {
        flush(0, 0, w, h);
    });
    let small = avg_us(|| {
        flush(w / 2, h / 2, 64, 64);
    });
    line("virtio-gpu", w, h, full, small);
    if f.has_vram() {
        let full = avg_us(|| f.flush_with(0));
        let small = avg_us(|| f.vram_rect(w / 2, h / 2, 64, 64));
        line("VBE", w, h, full, small);
    }
}

// ---------------------------------------------------------------- backend fusion

/// Il dispositivo come lo vede il coordinatore fusion. Niente 3D: non calcola. Sa solo
/// **riempire e copiare** risorse 2D: la CPU riempie la memoria di appoggio, il dispositivo la
/// copia sull'host (TRANSFER_TO_HOST_2D) con fence. La somma di controllo la fa la CPU sui
/// valori che manda.
pub const SPEC: DeviceSpec =
    DeviceSpec { name: "virtio-gpu", class: DevClass::Integrated, compute_units: 1, vram_mb: 0, copy_engine: false };

pub struct FusionDev {
    out: MkQueue<(u64, FromDevice), 8>,
}

impl FusionDev {
    pub fn new() -> FusionDev {
        FusionDev { out: MkQueue::new(8) }
    }
}

/// Riempie la risorsa di prova con le unità `start..end` (`bpu` byte ciascuna) a blocchi e la
/// manda all'host. Ritorna la somma dei valori.
fn fill_copy(g: &mut Gpu, seed: u64, start: u64, end: u64, bpu: usize) -> Result<u64, Error> {
    let bpu = bpu.clamp(8, SCR_BYTES) & !7;
    let per = (SCR_BYTES / bpu) as u64;
    let buf = unsafe { core::slice::from_raw_parts_mut(g.scratch.phys as *mut u64, SCR_BYTES / 8) };
    let (mut u, mut sum) = (start, 0u64);
    while u < end {
        let n = per.min(end - u);
        for k in 0..n {
            let v = unit_value(seed, u + k);
            sum = sum.wrapping_add(v);
            let at = k as usize * bpu / 8;
            buf[at..at + bpu / 8].fill(v);
        }
        let rows = ((n as usize * bpu).div_ceil(SCR_W as usize * 4)) as u32;
        g.run(&[Cmd::Transfer { id: SCRATCH, r: Rect { x: 0, y: 0, w: SCR_W, h: rows }, offset: 0 }])?;
        u += n;
    }
    Ok(sum)
}

impl Backend for FusionDev {
    fn send(&mut self, now: u64, msg: ToDevice) -> Result<(), MkError> {
        let g = gpu().ok_or(MkError::Stopped)?;
        if self.out.is_full() {
            return Err(MkError::Full);
        }
        let t0 = timer::now_ns();
        let ev = match msg {
            ToDevice::Probe => {
                // Lancio: un comando minimo con fence. Banda: risorsa intera. Unità di
                // riferimento: il lavoro vero (riempi e copia) con 8 byte per unità.
                let units = (SCR_BYTES / 8) as u64;
                let a = timer::now_ns();
                let one = g.run(&[Cmd::Flush { id: SCRATCH, r: Rect { x: 0, y: 0, w: 1, h: 1 } }]);
                let b = timer::now_ns();
                let all = g.run(&[Cmd::Transfer { id: SCRATCH, r: Rect { x: 0, y: 0, w: SCR_W, h: SCR_W }, offset: 0 }]);
                let c = timer::now_ns();
                let work = fill_copy(g, 1, 0, units, 8);
                let d = timer::now_ns();
                if one.is_err() || all.is_err() || work.is_err() {
                    return Err(MkError::Stopped);
                }
                FromDevice::Measured(Measure {
                    ps_per_unit: ((d - c) * 1000 / units).max(1),
                    launch_ns: b - a,
                    // Banda con il lancio incluso: stima prudente.
                    link_mb_s: (SCR_BYTES as u64 * 1000 / (c - b).max(1)).clamp(1, u32::MAX as u64) as u32,
                    local_gb_s: (SCR_BYTES as u64 / (d - c).max(1)) as u32,
                    // Potenza: non misurabile in una VM (da verificare su hardware vero).
                    power_mw: 0,
                })
            }
            ToDevice::Run { seq, seed, start, end, bytes_per_unit } => {
                match fill_copy(g, seed, start, end, bytes_per_unit as usize) {
                    Ok(sum) => FromDevice::Done { seq, sum, start_ns: now, end_ns: now + (timer::now_ns() - t0) },
                    Err(_) => FromDevice::Failed { seq },
                }
            }
        };
        // Tempo del coordinatore: quello misurato davvero.
        self.out.push((now + (timer::now_ns() - t0), ev))
    }

    fn poll(&mut self, now: u64) -> Option<FromDevice> {
        let &(at, ev) = self.out.peek()?;
        (at <= now).then(|| {
            self.out.pop();
            ev
        })
    }

    fn next_event(&self) -> Option<u64> {
        self.out.peek().map(|e| e.0)
    }
}

/// Prova all'avvio: il coordinatore fusion sonda il dispositivo e gli fa fare un lavoro di
/// riempimento e copia; la somma deve tornare.
pub fn fusion_selftest() {
    use haiku_fusion::{range_sum, Coordinator, FusionError, Grant, Job};
    if !active() {
        return;
    }
    let mut dev = FusionDev::new();
    let mut c = alloc::boxed::Box::new(Coordinator::new());
    let _ = c.attach(0, SPEC);
    c.set_grant(Grant::all(u32::MAX));
    if c.probe(&mut [&mut dev]) != 1 {
        puts("[fusion] virtio-gpu: sonda fallita\n");
        return;
    }
    let m = c.measure(0).unwrap_or_default();
    puts("[fusion] virtio-gpu sondato: lancio ");
    put_dec((m.launch_ns / 1000) as u32);
    puts(" us, copia verso l'host ");
    put_dec(m.link_mb_s);
    puts(" MB/s (misurato)\n");
    let mut job = Job::new(65536, 64);
    job.seed = 7;
    let _ = c.submit(job);
    match c.run_next(&mut [&mut dev]) {
        Some(Ok(r)) => {
            puts("[fusion] virtio-gpu: 65536 unita' da 64 byte riempite e copiate in ");
            put_dec((r.makespan_ns / 1000) as u32);
            puts(if r.sum == range_sum(7, 0, 65536) { " us, somma corretta\n" } else { " us, somma ERRATA\n" });
        }
        Some(Err(e)) => {
            puts("[fusion] virtio-gpu: lavoro fallito: ");
            puts(match e {
                FusionError::Plan(_) => "piano\n",
                FusionError::AllDown { .. } => "dispositivo guasto o in ritardo\n",
                _ => "altro\n",
            });
        }
        None => puts("[fusion] virtio-gpu: nessun lavoro\n"),
    }
}
