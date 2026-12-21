//! Driver virtio-gpu 2D (docs/virtio-gpu.md): microkernel di risorsa `gpu-virtio`.
//!
//! Registri qui, logica nel crate `haiku-virtio`. Una sola coda (controlq), comandi con fence,
//! attesa in polling con budget (il kernel non ha ancora APIC né MSI-X). Lo schermo è una
//! risorsa 2D appoggiata **direttamente** sul buffer di lavoro (`fb::BACK`): un flush manda al
//! dispositivo solo il rettangolo cambiato, la CPU non copia pixel. Memoria presa all'avvio:
//! nessuna allocazione nel percorso dei comandi. Provato solo in QEMU; hardware vero: non esiste
//! (virtio è solo virtuale).

use haiku_gpu::{rgba32::Premul, rgba32_hybrid::{self as hybrid, DeviceError}, surface::{View, ViewMut}};
use core::ptr::{read_volatile, write_volatile};

#[cfg(feature = "virgl-resize-test")]
use haiku_fusion::resize::{FrameSize, Resize};
use haiku_fusion::{unit_value, Backend, DevClass, DeviceSpec, FromDevice, Measure, ToDevice};
use haiku_mk::{Error as MkError, Kind, Manifest, Microkernel, Queue as MkQueue, Stats, Status};
use haiku_virtio::gpu::{self, Cmd, Rect};
use haiku_desk::art_gpu;
use haiku_gpu::{kernels, tgsi, Program};
use haiku_virtio::virgl::Stream;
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

/// Memoria del contesto 3D: flusso di comandi (64 KB) e buffer dei risultati (64 KB).
struct Three {
    stream: Dma,
    out: Dma,
    #[cfg(feature = "virgl-resize-test")]
    resize: Option<ResizeBuffers>,
}

#[cfg(feature = "virgl-resize-test")]
struct ResizeBuffers {
    source: Dma,
    stripe: Dma,
    ready: bool,
    uploaded: Option<FrameSize>,
}

#[cfg(feature = "virgl-resize-test")]
const RESIZE_SHADER: u32 = 3;
#[cfg(feature = "virgl-resize-test")]
const RESIZE_SRC: u32 = 5;
#[cfg(feature = "virgl-resize-test")]
const RESIZE_DST: u32 = 6;
#[cfg(feature = "virgl-resize-test")]
const RESIZE_BYTES: u32 = 64 * 1024;


/// Fili per blocco dello shader di calcolo.
const SUM_BLOCK: u32 = 64;
const CTX: u32 = 1;
const OUT: u32 = 3;
const OUT_BYTES: u32 = 64 * 1024;
const SHADER: u32 = 1;
/// Shader dello sfondo e risorsa temporanea dei suoi pixel.
const WALL: u32 = 2;
const WALL_RES: u32 = 4;
/// Attesa massima per un lancio di calcolo lungo (lo sfondo intero).
const WAIT_LONG_US: u64 = 10_000_000;
/// Fili al massimo per lancio: uno slot da 8 byte ciascuno nel buffer dei risultati.
const MAX_THREADS: u64 = (OUT_BYTES / 8) as u64;

const FP32_ORDER: usize = 4;
const FP32_BYTES: u32 = 4096 << FP32_ORDER;
const FP32_PIXELS: u32 = FP32_BYTES / haiku_gpu::rgba32::BYTES_PER_PIXEL;
const FP32_IDS: [u32; 3] = [7, 8, 9];
const FP32_SHADER: u32 = 4;

struct Fp32 {
    buffers: [Dma; 3],
    ready: bool,
    pending: Option<haiku_gpu::rgba32::Dispatch>,
}

pub struct Gpu {
    regs: Regs,
    bell: usize,
    q: Queue<QN>,
    _qmem: Dma,
    cmd: Dma,
    scratch: Dma,
    /// Contesto 3D virgl, se l'host lo offre: comandi Gallium e buffer dei risultati.
    three: Option<Three>,
    // Independent of the optional 3D context: failure may remove Three
    // while host-owned resources can still reference attached staging.
    fp32: Option<Fp32>,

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
    /// Attesa massima del gruppo in volo.
    wait_us: u64,
}

static mut GPU: Option<Gpu> = None;

fn gpu() -> Option<&'static mut Gpu> {
    // SAFETY: kernel a un solo core; il driver si usa solo dal ciclo principale.
    unsafe { (*core::ptr::addr_of_mut!(GPU)).as_mut().filter(|g| g.running) }
}

/// Indirizzo fisico di una BAR di memoria (32 o 64 bit).
fn bar(d: pci::Dev, n: u8) -> u64 {
    let reg = 0x10 + 4 * n;
    let lo = pci::read(d.bus, d.dev, d.func, reg);
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, reg + 4) } else { 0 };
    (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64
}

impl Gpu {
    fn probe() -> Result<Gpu, Error> {
        let mut found = None;
        pci::scan(|d| {
            if d.vendor == haiku_virtio::VENDOR && pci::read(d.bus, d.dev, d.func, 0) >> 16 == haiku_virtio::DEV_GPU as u32 {
                found.get_or_insert(d);
            }
        });
        let d = found.ok_or(Error::NoCaps)?;
        let mut cfg = [0u8; 256];
        for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&pci::read(d.bus, d.dev, d.func, 4 * i as u8).to_le_bytes());
        }
        let caps = Caps::parse(&cfg)?;
        if caps.msix {
            puts("[vgpu] MSI-X offerto, non usato: il kernel non ha APIC, resto in polling\n");
        }
        let at = |c: haiku_virtio::Cap, len: u64| {
            let a = bar(d, c.bar) + c.offset as u64;
            (c.bar < 6 && a > c.offset as u64 && (mapped(a, len) || crate::paging::map_mmio(a, len))).then_some(a as usize)
        };
        let common = at(caps.common, 0x38).ok_or(Error::NoCaps)?;
        let notify = at(caps.notify, caps.notify.length as u64).ok_or(Error::NoCaps)?;
        // Memoria e bus master accesi.
        pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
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
        let ok = negotiate(feat(0) | feat(1) << 32, gpu::F_VIRGL).inspect_err(|_| r.w8(cc::STATUS, st::FAILED))?;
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
            three: None,
            fp32: None,
            fence: 0,
            pend: [(Cmd::DisplayInfo, 0); SLOTS],
            npend: 0,
            got: 0,
            scanout: 0,
            display: Rect::default(),
            screen: None,
            running: true,
            stats: Stats::default(),
            wait_us: WAIT_US,
        };
        g.run(&[Cmd::DisplayInfo])?;
        let (s, d) = gpu::first_display(g.reply(0)).ok_or(Error::Reply(gpu::OK_DISPLAY_INFO))?;
        (g.scanout, g.display) = (s, d);
        let scr = Rect { x: 0, y: 0, w: SCR_W, h: SCR_W };
        let a = g.scratch.phys;
        g.run(&[Cmd::Create2d { id: SCRATCH, w: SCR_W, h: SCR_W }, Cmd::Attach { id: SCRATCH, addr: a, len: SCR_BYTES as u32 }])?;
        g.run(&[Cmd::Transfer { id: SCRATCH, r: scr, offset: 0 }])?;
        if ok & gpu::F_VIRGL != 0 {
            match g.init_3d() {
                Ok(()) => puts("[ok] virtio-gpu 3D: contesto virgl, shader di calcolo compilato dall'host\n"),
                Err(e) => {
                    g.three = None;
                    fail("3D", e);
                }
            }
        }
        Ok(g)
    }

    /// Contesto virgl, buffer dei risultati e shader di calcolo (compilato una volta sola).
    fn init_3d(&mut self) -> Result<(), Error> {
        let t = Three {
            stream: Dma::new(4).ok_or(Error::QueueSize)?,
            out: Dma::new(4).ok_or(Error::QueueSize)?,
            #[cfg(feature = "virgl-resize-test")]
            resize: None,
        };
        let out = t.out.phys;
        self.three = Some(t);
        self.run(&[
            Cmd::CtxCreate { ctx: CTX },
            Cmd::Buffer3d { id: OUT, bytes: OUT_BYTES },
            Cmd::Attach { id: OUT, addr: out, len: OUT_BYTES },
            Cmd::CtxAttach { ctx: CTX, id: OUT },
        ])?;
        // Gli shader sono scritti nella lingua GPU nostra (`haiku_gpu`) e tradotti in TGSI qui, all'avvio.
        let mut text = alloc::vec![0u8; 60 * 1024];
        let mut p = Program::<128>::new();
        p.block = SUM_BLOCK;
        kernels::splitmix_sum(&mut p);
        self.compile(SHADER, &p, &mut text)?;
        let mut p = alloc::boxed::Box::new(Program::<{ art_gpu::OPS }>::new());
        art_gpu::program(&mut p);
        self.compile(WALL, &p, &mut text)
    }

    fn compile<const N: usize>(&mut self, handle: u32, p: &Program<N>, text: &mut [u8]) -> Result<(), Error> {
        let len = p.code().and_then(|c| tgsi::emit(c, text)).map_err(|_| Error::Full)?;
        let text = core::str::from_utf8(&text[..len]).map_err(|_| Error::Full)?;
        let mut s = self.stream();
        let n = s.compute_shader(handle, text, p.group * 4).ok_or(Error::Full)?.bytes();
        self.run(&[Cmd::Submit { ctx: CTX, bytes: n }])
    }

    #[cfg(feature = "virgl-resize-test")]
    fn init_resize(&mut self) -> Result<(), Error> {
        let t = self.three.as_mut().ok_or(Error::NoCaps)?;
        if let Some(b) = &t.resize {
            return if b.ready { Ok(()) } else { Err(Error::NoCaps) };
        }
        let source = Dma::new(4).ok_or(Error::QueueSize)?;
        let stripe = Dma::new(4).ok_or(Error::QueueSize)?;
        let addrs = [source.phys, stripe.phys];
        // Dopo Attach non si restituiscono le pagine all'allocatore in caso di
        // timeout: il dispositivo potrebbe ancora usarle. Restano al contesto.
        t.resize = Some(ResizeBuffers { source, stripe, ready: false, uploaded: None });
        for (id, addr) in [RESIZE_SRC, RESIZE_DST].into_iter().zip(addrs) {
            self.run(&[
                Cmd::Buffer3d { id, bytes: RESIZE_BYTES },
                Cmd::Attach { id, addr, len: RESIZE_BYTES },
                Cmd::CtxAttach { ctx: CTX, id },
            ])?;
        }
        self.compile(RESIZE_SHADER, &haiku_gpu::resize::program(), &mut [0u8; 4096])?;
        self.resize_buffers()?.ready = true;
        Ok(())
    }

    #[cfg(feature = "virgl-resize-test")]
    fn resize_buffers(&mut self) -> Result<&mut ResizeBuffers, Error> {
        self.three.as_mut().and_then(|t| t.resize.as_mut()).ok_or(Error::NoCaps)
    }

    /// Staging persistente: carica la sorgente una volta, anche con più fasce.
    /// Non associa direttamente alla GPU memoria posseduta dall'app.
    #[cfg(feature = "virgl-resize-test")]
    fn stage_resize_source(&mut self, size: FrameSize, source: &[u32]) -> Result<(), Error> {
        if source.len() != size.pixels() || source.len() > RESIZE_BYTES as usize / 4 {
            return Err(Error::Full);
        }
        let bytes = (source.len() * 4) as u32;
        let b = self.resize_buffers()?;
        if !b.ready { return Err(Error::NoCaps); }
        b.uploaded = None;
        for (raw, &pixel) in b.source.bytes()[..bytes as usize].chunks_exact_mut(4).zip(source) {
            raw.copy_from_slice(&pixel.to_le_bytes());
        }
        if let Err(e) = self.run(&[Cmd::ToHost3d { ctx: CTX, id: RESIZE_SRC, bytes }]) {
            self.resize_buffers()?.ready = false;
            return Err(e);
        }
        self.resize_buffers()?.uploaded = Some(size);
        Ok(())
    }

    /// Backend virgl sul buffer sorgente già caricato; una chiamata sincrona per fascia.
    #[cfg(feature = "virgl-resize-test")]
    fn resize_rgba8(&mut self, r: Resize, output: &mut [u32],
                    from: u16, to: u16) -> Result<(), Error> {
        let p = haiku_gpu::resize::Dispatch::new(
            r.src.width(), r.src.height(), r.dst.width(), r.dst.height(), from, to,
        ).ok_or(Error::Full)?;
        if output.len() != p.pixels() as usize || p.pixels() > RESIZE_BYTES / 4 {
            return Err(Error::Full);
        }
        let b = self.resize_buffers()?;
        if !b.ready || b.uploaded != Some(r.src) { return Err(Error::NoCaps); }
        let (src_bytes, dst_bytes) = ((r.src.pixels() * 4) as u32, p.pixels() * 4);
        let mut constants = [0u32; 8];
        constants[..p.params().len()].copy_from_slice(p.params());
        let block = 64; // corrisponde al Program::block del resize
        let mut s = self.stream();
        let bytes = s.bind_shader(RESIZE_SHADER)
            .and_then(|s| s.constants(&constants))
            .and_then(|s| s.shader_buffer(0, RESIZE_SRC, 0, src_bytes))
            .and_then(|s| s.shader_buffer(1, RESIZE_DST, 0, dst_bytes))
            .and_then(|s| s.launch([block, 1, 1], [p.pixels().div_ceil(block), 1, 1]))
            .and_then(|s| s.barrier())
            .ok_or(Error::Full)?.bytes();
        let transfer = self.run(&[
            Cmd::Submit { ctx: CTX, bytes },
            Cmd::FromHost3d { ctx: CTX, id: RESIZE_DST, bytes: dst_bytes },
        ]);
        if let Err(e) = transfer {
            // Non riutilizzare i buffer se una fence non è tornata.
            self.resize_buffers()?.ready = false;
            return Err(e);
        }
        for (pixel, raw) in output.iter_mut().zip(self.resize_buffers()?.stripe.bytes()[..dst_bytes as usize].chunks_exact(4)) {
            *pixel = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        }
        Ok(())
    }

    fn fp32_init(&mut self) -> Result<(), Error> {
        if self.three.is_none() || !self.running { return Err(Error::NoCaps); }
        if let Some(fp) = &self.fp32 {
            return if fp.ready { Ok(()) } else { Err(Error::NoCaps) };
        }
        let buffers = [
            Dma::new(FP32_ORDER).ok_or(Error::QueueSize)?,
            Dma::new(FP32_ORDER).ok_or(Error::QueueSize)?,
            Dma::new(FP32_ORDER).ok_or(Error::QueueSize)?,
        ];
        let addrs = [buffers[0].phys, buffers[1].phys, buffers[2].phys];
        self.fp32 = Some(Fp32 { buffers, ready: false, pending: None });
        for (id, addr) in FP32_IDS.into_iter().zip(addrs) {
            self.run(&[
                Cmd::Buffer3d { id, bytes: FP32_BYTES },
                Cmd::Attach { id, addr, len: FP32_BYTES },
                Cmd::CtxAttach { ctx: CTX, id },
            ])?;
        }
        self.compile(FP32_SHADER, &haiku_gpu::rgba32::program(), &mut [0u8; 4096])?;
        self.fp32.as_mut().unwrap().ready = true;
        Ok(())
    }

    fn fp32_begin(&mut self, fg: &[Premul], bg: &[Premul]) -> Result<(), Error> {
        let d = hybrid::batch(fg, bg, FP32_PIXELS).map_err(|_| Error::Full)?;
        self.fp32_init()?;
        if self.fp32.as_ref().unwrap().pending.is_some() {
            return Err(Error::Full);
        }
        self.wait()?; // don't overwrite the virtio command stream with an older job in flight
        let bytes = d.buffer_bytes();
        let storage = self.fp32.as_mut().unwrap();
        for (input, buffer) in [fg, bg].into_iter().zip(&mut storage.buffers[..2]) {
            for (dst, px) in buffer.bytes()[..bytes as usize].chunks_exact_mut(16).zip(input) {
                for (word, value) in dst.chunks_exact_mut(4).zip(px.0) {
                    word.copy_from_slice(&value.to_le_bytes());
                }
            }
        }
        let mut constants = [0; 8];
        constants[0] = d.params()[0];
        let block = 64;
        let mut s = self.stream();
        let submit_bytes = s.bind_shader(FP32_SHADER)
            .and_then(|s| s.constants(&constants))
            .and_then(|s| s.shader_buffer(0, FP32_IDS[0], 0, bytes))
            .and_then(|s| s.shader_buffer(1, FP32_IDS[1], 0, bytes))
            .and_then(|s| s.shader_buffer(2, FP32_IDS[2], 0, bytes))
            .and_then(|s| s.launch([block, 1, 1], [d.pixels().div_ceil(block), 1, 1]))
            .and_then(|s| s.barrier()).ok_or(Error::Full)?.bytes();
        self.submit(&[
            Cmd::ToHost3d { ctx: CTX, id: FP32_IDS[0], bytes },
            Cmd::ToHost3d { ctx: CTX, id: FP32_IDS[1], bytes },
            Cmd::Submit { ctx: CTX, bytes: submit_bytes },
            Cmd::FromHost3d { ctx: CTX, id: FP32_IDS[2], bytes },
        ])?;
        self.fp32.as_mut().unwrap().pending = Some(d);
        Ok(())
    }

    fn fp32_finish(&mut self, out: &mut [Premul]) -> Result<(), Error> {
        let d = self.fp32.as_mut().and_then(|fp| fp.pending.take()).ok_or(Error::NoCaps)?;
        self.wait()?;
        if out.len() != d.pixels() as usize { return Err(Error::Full); }
        let storage = self.fp32.as_mut().unwrap();
        let bytes = storage.buffers[2].bytes();
        for (dst, px) in out.iter_mut().zip(bytes[..d.buffer_bytes() as usize].chunks_exact(16)) {
            for (v, word) in dst.0.iter_mut().zip(px.chunks_exact(4)) {
                *v = f32::from_le_bytes(word.try_into().unwrap());
            }
        }
        Ok(())
    }

    fn fp32_failed(&mut self, e: Error) -> DeviceError {
        if let Some(fp) = &mut self.fp32 {
            fp.ready = false;
            fp.pending = None;
        }
        if self.npend != 0 {
            // Unacknowledged DMA: disable the queue, retain Gpu and its buffers
            // for the lifetime of this kernel instead of returning physical pages.
            self.stop();
        }
        if matches!(e, Error::NoCaps) { DeviceError::Unavailable } else { DeviceError::DeviceLost }
    }

    /// Sfondo dinamico calcolato dalla GPU, scritto direttamente nei pixel `px` (`w`×`h`):
    /// una risorsa temporanea appoggiata su `px`, lanci da al massimo 65535 blocchi, copia indietro.
    fn wallpaper(&mut self, w: i32, h: i32, hour16: i32, px: &mut [u32]) -> Result<(), Error> {
        let n = (w as u64) * (h as u64);
        let bytes = n * 4;
        let addr = px.as_ptr() as u64;
        if self.three.is_none() || px.len() as u64 != n || bytes > u32::MAX as u64 || !mapped(addr, bytes) {
            return Err(Error::NoCaps);
        }
        let bytes = bytes as u32;
        self.run(&[
            Cmd::Buffer3d { id: WALL_RES, bytes },
            Cmd::Attach { id: WALL_RES, addr, len: bytes },
            Cmd::CtxAttach { ctx: CTX, id: WALL_RES },
        ])?;
        let r = self.wall_launch(w, h, hour16, bytes, n);
        self.wait_us = WAIT_US;
        let u = self.run(&[Cmd::Unref { id: WALL_RES }]);
        r.and(u)
    }

    fn wall_launch(&mut self, w: i32, h: i32, hour16: i32, bytes: u32, n: u64) -> Result<(), Error> {
        let mut c = art_gpu::params(w, h, hour16);
        let per = 65535 * art_gpu::BLOCK as u64;
        let mut base = 0u64;
        self.wait_us = WAIT_LONG_US;
        while base < n {
            c[art_gpu::P_BASE as usize] = base as u32;
            let blocks = (n - base).min(per).div_ceil(art_gpu::BLOCK as u64) as u32;
            let mut s = self.stream();
            let len = s
                .bind_shader(WALL)
                .and_then(|s| s.constants(&c))
                .and_then(|s| s.shader_buffer(0, WALL_RES, 0, bytes))
                .and_then(|s| s.launch([art_gpu::BLOCK, 1, 1], [blocks, 1, 1]))
                .and_then(|s| s.barrier())
                .ok_or(Error::Full)?
                .bytes();
            self.run(&[Cmd::Submit { ctx: CTX, bytes: len }])?;
            base += per;
        }
        self.run(&[Cmd::FromHost3d { ctx: CTX, id: WALL_RES, bytes }])
    }

    /// Scrittore sul flusso di comandi 3D (vuoto).
    fn stream(&mut self) -> Stream<'static> {
        let t = self.three.as_ref().map_or(0, |t| t.stream.phys as usize);
        // SAFETY: 64 KB presi all'avvio, usati solo dal driver; senza 3D il flusso è vuoto.
        let words = if t == 0 { &mut [][..] } else { unsafe { core::slice::from_raw_parts_mut(t as *mut u32, 16384) } };
        Stream::new(words)
    }

    /// Somma di `unit_value(seed, u)` per `u` in `start..end`, calcolata dalla GPU: ogni filo fa
    /// K unità e scrive una somma parziale; la CPU somma i parziali (uno ogni K unità).
    fn gpu_sum(&mut self, seed: u64, start: u64, end: u64) -> Result<u64, Error> {
        if self.three.is_none() || end > u32::MAX as u64 {
            return Err(Error::NoCaps);
        }
        let mut sum = 0u64;
        let mut u = start;
        while u < end {
            let n = end - u;
            let k = n.div_ceil(MAX_THREADS).max(64);
            let threads = n.div_ceil(k);
            let blocks = threads.div_ceil(SUM_BLOCK as u64) as u32;
            let bytes = blocks * SUM_BLOCK * 8;
            let chunk_end = (u + threads * k).min(end);
            let c = [seed as u32, (seed >> 32) as u32, u as u32, k as u32, chunk_end as u32, 0, 0, 0];
            let mut s = self.stream();
            let len = s
                .bind_shader(SHADER)
                .and_then(|s| s.constants(&c))
                .and_then(|s| s.shader_buffer(0, OUT, 0, bytes))
                .and_then(|s| s.launch([SUM_BLOCK, 1, 1], [blocks, 1, 1]))
                .and_then(|s| s.barrier())
                .ok_or(Error::Full)?
                .bytes();
            self.run(&[Cmd::Submit { ctx: CTX, bytes: len }, Cmd::FromHost3d { ctx: CTX, id: OUT, bytes }])?;
            let out = self.three.as_ref().map_or(0, |t| t.out.phys);
            let parts = unsafe { core::slice::from_raw_parts(out as *const u64, (bytes / 8) as usize) };
            sum = parts.iter().fold(sum, |a, &p| a.wrapping_add(p));
            u = chunk_end;
        }
        Ok(sum)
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
            let cmd = Seg { addr: at, len: n as u32, write: false };
            let reply = Seg { addr: at + 512, len: c.reply_len() as u32, write: true };
            match (c, &self.three) {
                // Il flusso virgl va in un pezzo a parte della catena.
                (Cmd::Submit { bytes, .. }, Some(t)) => {
                    self.q.push(&mut Phys, &[cmd, Seg { addr: t.stream.phys, len: *bytes, write: false }, reply])?
                }
                (Cmd::Submit { .. }, None) => return Err(Error::NoCaps),
                _ => self.q.push(&mut Phys, &[cmd, reply])?,
            };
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
        let end = timer::now_us() + self.wait_us;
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

impl hybrid::Backend for Gpu {
    fn max_pixels(&self) -> u32 {
        if self.running && self.three.is_some() && self.fp32.as_ref().is_none_or(|f| f.ready) {
            FP32_PIXELS
        } else { 0 }
    }

    fn begin(&mut self, fg: &[Premul], bg: &[Premul]) -> Result<(), DeviceError> {
        // A caller contract error must not disrupt an existing batch.
        hybrid::batch(fg, bg, self.max_pixels())?;
        if self.fp32.as_ref().is_some_and(|fp| fp.pending.is_some()) {
            return Err(DeviceError::Unsupported);
        }
        self.fp32_begin(fg, bg).map_err(|e| self.fp32_failed(e))
    }

    fn finish(&mut self, out: &mut [Premul]) -> Result<(), DeviceError> {
        if self.fp32.as_ref().is_none_or(|fp| fp.pending.is_none()) {
            return Err(DeviceError::Unsupported);
        }
        self.fp32_finish(out).map_err(|e| self.fp32_failed(e))
    }
}

/// Internal service entry point (BSP graphics thread only). Inputs are validated
/// kernel views, never memory directly borrowed by DMA from untrusted apps.
pub(crate) fn composite_fp32(
    fg: &View<'_, Premul>, bg: &View<'_, Premul>, out: &mut ViewMut<'_, Premul>,
    policy: hybrid::Policy,
) -> Result<hybrid::Report, hybrid::Error> {
    let backend = if policy == hybrid::Policy::CpuOnly { None } else {
        gpu().map(|g| g as &mut dyn hybrid::Backend)
    };
    hybrid::source_over(fg, bg, out, policy, backend)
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
    pci::scan(|d| p |= d.vendor == haiku_virtio::VENDOR && pci::read(d.bus, d.dev, d.func, 0) >> 16 == haiku_virtio::DEV_GPU as u32);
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
fn flush_hw(x: i32, y: i32, w: i32, h: i32) -> bool {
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
fn sync_hw() -> bool {
    let Some(g) = gpu() else { return false };
    if let Err(e) = g.wait() {
        fail("attesa", e);
        g.stop();
        puts("[mk] gpu-virtio: fermo, ripiego su VBE\n");
        return false;
    }
    true
}

/// Codici del canale GPU: disegno su schermo di un rettangolo, attesa della fine del lavoro.
const FLUSH: u8 = 1;
const SYNC: u8 = 2;

/// Lato driver: riceve solo messaggi dal canale mk. Il rettangolo sta nell'argomento (4 x i16).
struct GpuDev;

impl haiku_mk::chan::Device for GpuDev {
    fn call(&mut self, code: u8, a: u64, _: &mut [u8], _: usize) -> Result<usize, u32> {
        let v = |k: u32| (a >> (16 * k)) as u16 as i16 as i32;
        let ok = match code {
            FLUSH => flush_hw(v(0), v(1), v(2), v(3)),
            SYNC => sync_hw(),
            _ => false,
        };
        ok.then_some(0).ok_or(1)
    }
}

static mut CH: Option<haiku_mk::chan::Chan<GpuDev, 8, 2>> = None;

fn ch() -> &'static mut haiku_mk::chan::Chan<GpuDev, 8, 2> {
    // SAFETY: kernel a un solo core; lo schermo si usa solo dal ciclo principale.
    unsafe { (*core::ptr::addr_of_mut!(CH)).get_or_insert_with(|| haiku_mk::chan::Chan::new(GpuDev)) }
}

/// Copia un rettangolo sullo schermo, passando dal canale mk. `false` = driver fermo o assente.
pub fn flush(x: i32, y: i32, w: i32, h: i32) -> bool {
    if !active() {
        return false;
    }
    let a = [x, y, w, h].iter().enumerate().fold(0u64, |a, (k, v)| a | ((*v as i16 as u16 as u64) << (16 * k)));
    ch().call(FLUSH, a, &[], &mut []).is_ok()
}

/// Attende la fine del lavoro della GPU, passando dal canale mk.
pub fn sync() {
    if active() {
        let _ = ch().call(SYNC, 0, &[], &mut []);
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

/// Il dispositivo come lo vede il coordinatore fusion.
/// - Con il 3D virgl **calcola davvero**: lo shader `haiku_gpu::kernels::splitmix_sum` fa le unità del lavoro di prova.
/// - Senza 3D sa solo riempire e copiare risorse 2D: la CPU riempie, il dispositivo copia
///   sull'host con fence, la somma la fa la CPU.
pub const SPEC: DeviceSpec =
    DeviceSpec { name: "virtio-gpu", class: DevClass::Integrated, compute_units: 1, vram_mb: 0, copy_engine: false };
pub const CPU_SPEC: DeviceSpec =
    DeviceSpec { name: "cpu", class: DevClass::Cpu, compute_units: 1, vram_mb: 0, copy_engine: false };

/// Coda delle risposte: il lavoro si fa subito, l'evento porta il tempo misurato.
pub struct Answers(MkQueue<(u64, FromDevice), 8>);

impl Answers {
    fn push(&mut self, now: u64, t0: u64, ev: FromDevice) -> Result<(), MkError> {
        self.0.push((now + (timer::now_ns() - t0), ev))
    }
    fn poll(&mut self, now: u64) -> Option<FromDevice> {
        let &(at, ev) = self.0.peek()?;
        (at <= now).then(|| {
            self.0.pop();
            ev
        })
    }
    fn next(&self) -> Option<u64> {
        self.0.peek().map(|e| e.0)
    }
}

pub struct FusionDev(Answers);
/// La CPU come dispositivo fusion: stesso lavoro, codice Rust.
pub struct CpuDev(Answers);

impl FusionDev {
    pub fn new() -> FusionDev {
        FusionDev(Answers(MkQueue::new(8)))
    }
}

impl CpuDev {
    pub fn new() -> CpuDev {
        CpuDev(Answers(MkQueue::new(8)))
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

/// Lavoro di un dispositivo: GPU 3D, GPU 2D (riempi e copia) o CPU.
fn work(g: Option<&mut Gpu>, seed: u64, start: u64, end: u64, bpu: u32) -> Result<u64, Error> {
    match g {
        Some(g) if g.three.is_some() => g.gpu_sum(seed, start, end),
        Some(g) => fill_copy(g, seed, start, end, bpu as usize),
        None => Ok(haiku_fusion::range_sum(seed, start, end)),
    }
}

/// Sonda: lancio = lavoro di un'unità; costo per unità = lavoro di riferimento misurato.
fn probe(mut g: Option<&mut Gpu>) -> Option<Measure> {
    let units: u64 = if g.as_ref().is_some_and(|g| g.three.is_some()) { 1 << 20 } else { (SCR_BYTES / 8) as u64 };
    let a = timer::now_ns();
    work(g.as_deref_mut(), 1, 0, 1, 8).ok()?;
    let b = timer::now_ns();
    work(g.as_deref_mut(), 1, 0, units, 8).ok()?;
    let c = timer::now_ns();
    Some(Measure {
        ps_per_unit: ((c - b) * 1000 / units).max(1),
        launch_ns: b - a,
        // I dati del lavoro nascono sul dispositivo: niente copia per unità.
        link_mb_s: 0,
        local_gb_s: 0,
        // Potenza: non misurabile in una VM (da verificare su hardware vero).
        power_mw: 0,
    })
}

fn answer(q: &mut Answers, g: Option<&mut Gpu>, now: u64, msg: ToDevice) -> Result<(), MkError> {
    if q.0.is_full() {
        return Err(MkError::Full);
    }
    let t0 = timer::now_ns();
    let ev = match msg {
        ToDevice::Probe => FromDevice::Measured(probe(g).ok_or(MkError::Stopped)?),
        ToDevice::Run { seq, seed, start, end, bytes_per_unit } => match work(g, seed, start, end, bytes_per_unit) {
            Ok(sum) => FromDevice::Done { seq, sum, start_ns: now, end_ns: now + (timer::now_ns() - t0) },
            Err(_) => FromDevice::Failed { seq },
        },
    };
    q.push(now, t0, ev)
}

impl Backend for FusionDev {
    fn send(&mut self, now: u64, msg: ToDevice) -> Result<(), MkError> {
        let g = gpu().ok_or(MkError::Stopped)?;
        answer(&mut self.0, Some(g), now, msg)
    }
    fn poll(&mut self, now: u64) -> Option<FromDevice> {
        self.0.poll(now)
    }
    fn next_event(&self) -> Option<u64> {
        self.0.next()
    }
}

impl Backend for CpuDev {
    fn send(&mut self, now: u64, msg: ToDevice) -> Result<(), MkError> {
        answer(&mut self.0, None, now, msg)
    }
    fn poll(&mut self, now: u64) -> Option<FromDevice> {
        self.0.poll(now)
    }
    fn next_event(&self) -> Option<u64> {
        self.0.next()
    }
}

fn us(ns: u64) {
    put_dec((ns / 1000) as u32);
    puts(" us");
}

/// Generatore dello sfondo per la scrivania (`haiku_desk::desk::WallGen`): con il 3D virgl lo
/// calcola la GPU, altrimenti la CPU. Scrive nel log chi l'ha fatto e in quanto tempo.
pub fn wallpaper(w: i32, h: i32, hour16: i32, px: &mut [u32]) {
    let t0 = timer::now_ns();
    let mut on_gpu = false;
    if let Some(g) = gpu().filter(|g| g.three.is_some()) {
        match g.wallpaper(w, h, hour16, px) {
            Ok(()) => on_gpu = true,
            Err(e) => {
                fail("sfondo", e);
                g.three = None; // niente più 3D: lo sfondo torna alla CPU
            }
        }
    }
    if !on_gpu {
        px.copy_from_slice(&haiku_desk::art::wallpaper(w, h, hour16).px);
    }
    puts("[desk] sfondo ");
    put_dec(w as u32);
    puts("x");
    put_dec(h as u32);
    puts(if on_gpu { " calcolato dalla GPU in " } else { " calcolato dalla CPU in " });
    us(timer::now_ns() - t0);
    puts("\n");
}

/// Prova all'avvio: lo sfondo della GPU è uguale, pixel per pixel, a quello della CPU (giorno e notte).
pub fn wallpaper_selftest() {
    let Some(g) = gpu().filter(|g| g.three.is_some()) else { return };
    let (w, h) = (160, 100);
    let mut px = alloc::vec![0u32; (w * h) as usize];
    let mut same = true;
    for hour16 in [12 * 16, 2 * 16] {
        if let Err(e) = g.wallpaper(w, h, hour16, &mut px) {
            fail("sfondo", e);
            g.three = None;
            return;
        }
        same &= px == haiku_desk::art::wallpaper(w, h, hour16).px;
    }
    puts(if same { "[gpu] sfondo 160x100: uguale alla CPU, giorno e notte\n" } else { "[gpu] sfondo 160x100: DIVERSO dalla CPU\n" });
    if !same {
        g.three = None;
    }
}

/// Verifica il tragitto completo, non l'interprete: upload, shader, fence, readback.
#[cfg(feature = "virgl-resize-test")]
pub fn resize_selftest() {
    let Some(g) = gpu() else {
        puts("[resize] FALLO: virtio-gpu non disponibile\n");
        return;
    };
    if let Err(e) = g.init_resize() {
        fail("resize init", e);
        return;
    }
    let resize = Resize { src: FrameSize::new(127, 97).unwrap(), dst: FrameSize::new(83, 61).unwrap() };
    let source: alloc::vec::Vec<u32> = (0..resize.src.pixels())
        .map(|x| (x as u32).wrapping_mul(0x9588_cf67).rotate_left(11)).collect();
    let mut reference = alloc::vec![0u32; resize.dst.pixels()];
    let mut actual = alloc::vec![0u32; resize.dst.pixels()];
    let t0 = timer::now_ns();
    if resize.cpu(&source, &mut reference, 0, resize.dst.height()).is_err() {
        puts("[resize] FALLO: riferimento CPU\n");
        return;
    }
    let cpu_ns = timer::now_ns().saturating_sub(t0);
    let t0 = timer::now_ns();
    // Una verifica con lavoro diviso e un workgroup finale parziale per fascia.
    let split = 29 * usize::from(resize.dst.width());
    let (a, b) = actual.split_at_mut(split);
    if let Err(e) = g.stage_resize_source(resize.src, &source)
        .and_then(|_| g.resize_rgba8(resize, a, 0, 29))
        .and_then(|_| g.resize_rgba8(resize, b, 29, resize.dst.height())) {
        fail("resize run", e);
        return;
    }
    let gpu_ns = timer::now_ns().saturating_sub(t0);
    if actual != reference {
        puts("[resize] FALLO: pixel diversi dal riferimento CPU\n");
        return;
    }
    puts("[ok] resize virgl: 5063 pixel uguali alla CPU, due fasce; CPU ns ");
    put_dec(cpu_ns.min(u64::from(u32::MAX)) as u32);
    puts(", virgl ns (staging incluso) ");
    put_dec(gpu_ns.min(u64::from(u32::MAX)) as u32);
    puts("\n");
}

/// Compare two backend calls using the same staging. Forced vs modeled policies
/// test functionality; the model here is deliberately synthetic, not a benchmark.
#[cfg(feature = "virgl-resize-test")]
pub fn fp32_selftest() {
    const W: u16 = 67;
    const H: u16 = 142; // 9514 pixels: multiple staging batches, partial last workgroup
    let n = usize::from(W) * usize::from(H);
    let fg: alloc::vec::Vec<_> = (0..n).map(|i|
        Premul::from_straight([(i % 41) as f32 * 0.25, -2.0, 0.25, (i % 5) as f32 * 0.25])
    ).collect();
    let bg = alloc::vec![Premul::from_straight([4.0, -0.5, 1.0, 0.5]); n];
    let mut dst = alloc::vec![Premul([f32::NAN; 4]); n];
    let mut cpu = dst.clone();
    let fg = View::new(&fg, W, H, W.into()).unwrap();
    let bg = View::new(&bg, W, H, W.into()).unwrap();
    let ref_cpu = composite_fp32(&fg, &bg, &mut ViewMut::new(&mut cpu, W, H, W.into()).unwrap(),
        hybrid::Policy::CpuOnly);
    if ref_cpu.is_err() { puts("[fp32] FALLO: riferimento CPU\n"); return; }
    let policy = hybrid::Policy::Auto { cpu_ps_per_pixel: 1000, gpu_setup_ps: 2000, gpu_ps_per_pixel: 500 };
    let available = gpu().is_some_and(|g| hybrid::Backend::max_pixels(g) != 0);
    let mixed = composite_fp32(&fg, &bg, &mut ViewMut::new(&mut dst, W, H, W.into()).unwrap(), policy);
    let Ok(r) = mixed else { puts("[fp32] FALLO: backend misto\n"); return; };
    if !available && r.gpu_pixels == 0 && r.cpu_pixels == n as u64 && dst == cpu {
        puts("[ok] fp32 CPU automatico: 9514 pixel, nessun dispositivo compute\n");
        return;
    }
    if dst != cpu || r.gpu_pixels == 0 || r.concurrent_cpu_pixels == 0 || r.gpu_batches < 2
        || r.device_error.is_some() {
        puts("[fp32] FALLO: confronto CPU/GPU o nessun lavoro misto\n"); return;
    }
    let mut again = alloc::vec![Premul::default(); usize::from(W)];
    let a = View::new(fg.row(1).unwrap(), W, 1, W.into()).unwrap();
    let b = View::new(bg.row(1).unwrap(), W, 1, W.into()).unwrap();
    let forced = composite_fp32(&a, &b, &mut ViewMut::new(&mut again, W, 1, W.into()).unwrap(),
        hybrid::Policy::GpuOnly);
    if !matches!(forced, Ok(r) if r.gpu_pixels == u64::from(W)) ||
        again.as_slice() != &cpu[usize::from(W)..usize::from(W) * 2] {
        puts("[fp32] FALLO: secondo fotogramma sullo stesso staging\n"); return;
    }
    puts("[ok] fp32 virgl ibrido: 9514 pixel, CPU mentre GPU in coda, staging riusato\n");
}

/// Prova all'avvio. Con il 3D: la GPU calcola davvero, poi fusion divide un lavoro tra GPU e
/// CPU in base alle misure; le somme devono tornare. Senza 3D: riempimento e copia 2D.
pub fn fusion_selftest() {
    use haiku_fusion::{range_sum, Coordinator, FusionError, Grant, Job};
    let Some(g) = gpu() else { return };
    let three = g.three.is_some();
    if three {
        let t0 = timer::now_ns();
        let ok = g.gpu_sum(7, 0, 65536).ok() == Some(range_sum(7, 0, 65536));
        puts(if ok { "[gpu] calcolo virgl: 65536 unita' splitmix64, somma corretta in " } else { "[gpu] calcolo virgl: somma ERRATA in " });
        us(timer::now_ns() - t0);
        puts("\n");
        if !ok {
            return;
        }
    }
    let (mut dev, mut cpu) = (FusionDev::new(), CpuDev::new());
    let mut c = alloc::boxed::Box::new(Coordinator::new());
    let _ = c.attach(0, SPEC);
    let _ = c.attach(1, CPU_SPEC);
    c.set_grant(Grant::all(u32::MAX));
    if c.probe(&mut [&mut dev, &mut cpu]) != 2 {
        puts("[fusion] sonda fallita\n");
        return;
    }
    for (id, name) in [(0, "[fusion] sonda virtio-gpu: lancio "), (1, "[fusion] sonda cpu: lancio ")] {
        let m = c.measure(id).unwrap_or_default();
        puts(name);
        us(m.launch_ns);
        puts(", ");
        put_dec(m.ps_per_unit.min(u32::MAX as u64) as u32);
        puts(" ps per unita' (misurato)\n");
    }
    let units: u64 = if three { 1 << 22 } else { 65536 };
    for (mask, what) in [(0b01u8, "solo GPU"), (0b10, "solo CPU"), (0b11, "GPU + CPU")] {
        c.set_grant(Grant { devices: mask, power_cap_mw: u32::MAX });
        let mut job = Job::new(units, 64);
        job.seed = 7;
        let _ = c.submit(job);
        puts("[fusion] ");
        puts(what);
        puts(": ");
        match c.run_next(&mut [&mut dev, &mut cpu]) {
            Some(Ok(r)) => {
                put_dec(units as u32);
                puts(" unita' in ");
                us(r.makespan_ns);
                puts(", GPU ");
                put_dec((r.units[0] * 100 / units) as u32);
                puts("% delle unita'");
                puts(if r.sum == range_sum(7, 0, units) { ", somma corretta\n" } else { ", somma ERRATA\n" });
            }
            Some(Err(FusionError::Plan(_))) => puts("piano fallito\n"),
            Some(Err(FusionError::AllDown { .. })) => puts("dispositivo guasto o in ritardo\n"),
            _ => puts("fallito\n"),
        }
    }
}
