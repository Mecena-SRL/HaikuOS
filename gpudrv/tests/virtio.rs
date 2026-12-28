//! Il driver virtio-gpu contro un host finto: esegue le catene dell'anello vero, tiene una copia
//! della memoria come virglrenderer e lancia i programmi riconoscendoli dal testo TGSI.

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicU32;

use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Lines, Part, Point, Span, Work};
use haiku_gpu::{conform, cpu, kernels, surface, tgsi, Program};
use haiku_gpu::host::{Dma, Host};
use haiku_gpudrv::virtio::{Link, Phys, VirtioGpu, QN};
use haiku_virtio::Queue;

const SIZE: u16 = QN as u16;

type Known = (String, Program<128>);

#[derive(Default)]
struct Dev {
    ring: u64,
    seen: u16,
    done: u16,
    rung: bool,
    off: bool,
    /// Risponde errore al comando di questo tipo.
    refuse: u32,
    known: Vec<Known>,
    /// Buffer e immagini dell'host, e la RAM a cui si appoggiano.
    bufs: HashMap<u32, Vec<u8>>,
    pics: HashMap<u32, (usize, Vec<u32>)>,
    back: HashMap<u32, Vec<(u64, usize)>>,
    /// Pagine che in RAM stanno altrove: di seguito per la CPU, non per la scheda.
    apart: HashMap<usize, u64>,
    shaders: HashMap<u32, usize>,
    bound: u32,
    consts: Vec<u32>,
    ssbo: [(u32, usize, usize); 8],
    shown: u32,
    /// Byte passati tra RAM e host.
    moved: usize,
    live: isize,
}

unsafe fn rd<T: Copy>(a: u64) -> T {
    (a as *const T).read_unaligned()
}

impl Dev {
    fn words(at: u64, n: usize) -> Vec<u32> {
        (0..n).map(|i| unsafe { rd(at + 4 * i as u64) }).collect()
    }

    /// Una catena della coda; falso se non ce ne sono.
    fn step(&mut self) -> bool {
        let n = SIZE as u64;
        let (avail, used) = (self.ring + 16 * n, self.ring + ((16 * n + 6 + 2 * n + 3) & !3));
        if self.off || !self.rung || unsafe { rd::<u16>(avail + 2) } == self.seen {
            return false;
        }
        let head: u16 = unsafe { rd(avail + 4 + 2 * (self.seen % SIZE) as u64) };
        self.seen = self.seen.wrapping_add(1);
        let (mut i, mut segs) = (head, vec![]);
        loop {
            let d = self.ring + 16 * i as u64;
            let (a, len, f, next): (u64, u32, u16, u16) = unsafe { (rd(d), rd(d + 8), rd(d + 12), rd(d + 14)) };
            segs.push((a, len));
            if f & 1 == 0 {
                break;
            }
            i = next;
        }
        let c = Self::words(segs[0].0, segs[0].1 as usize / 4);
        let (reply, room) = *segs.last().unwrap();
        assert!(room >= 24 && (reply >= segs[0].0 + segs[0].1 as u64 || reply + room as u64 <= segs[0].0));
        let ty = if c[0] == self.refuse { 0x1200 } else { self.run(&c, &segs) };
        let (reply, _) = *segs.last().unwrap();
        unsafe {
            (reply as *mut u32).write(ty);
            let e = used + 4 + 8 * (self.done % SIZE) as u64;
            (e as *mut u32).write(head as u32);
            self.done = self.done.wrapping_add(1);
            ((used + 2) as *mut u16).write(self.done);
        }
        true
    }

    fn run(&mut self, c: &[u32], segs: &[(u64, u32)]) -> u32 {
        let id = *c.get(6).unwrap_or(&0);
        match c[0] {
            0x0100 => {
                let m = segs.last().unwrap().0 + 24;
                for (k, v) in [0u32, 0, 64, 32, 1].into_iter().enumerate() {
                    unsafe { ((m + 4 * k as u64) as *mut u32).write(v) };
                }
                return 0x1101;
            }
            0x0101 => drop(self.pics.insert(id, (c[8] as usize, vec![0; (c[8] * c[9]) as usize]))),
            0x0102 => {
                self.back.remove(&id);
                assert!(self.bufs.remove(&id).is_some() || self.pics.remove(&id).is_some());
            }
            0x0103 => self.shown = c[11],
            0x0104 | 0x0200 | 0x0202 => {}
            0x0105 => {
                let (id, [x, y, w, h]) = (c[12], [c[6], c[7], c[8], c[9]].map(|v| v as usize));
                let [(ram, len)] = self.back[&id][..] else { panic!("schermo da RAM a pezzi") };
                let (pitch, pic) = self.pics.get_mut(&id).unwrap();
                let off = c[10] as usize;
                for r in 0..h {
                    let at = off + r * *pitch * 4;
                    assert!(at + w * 4 <= len);
                    pic[(y + r) * *pitch + x..][..w].copy_from_slice(&Self::words(ram + at as u64, w));
                }
            }
            0x0106 => {
                assert_eq!(c.len(), 8 + 4 * c[7] as usize);
                let runs = c[8..].chunks(4).map(|e| (e[0] as u64 | (e[1] as u64) << 32, e[2] as usize));
                self.back.insert(id, runs.collect());
            }
            0x0107 => assert!(self.back.remove(&id).is_some()),
            0x0204 => drop(self.bufs.insert(id, vec![0xEE; c[10] as usize])), // sporca: la GPU non promette zeri
            0x0205 | 0x0206 => {
                let (off, len, id) = (c[6] as usize, c[9] as usize, c[14]);
                assert_eq!(c[12] as usize, off);
                let buf = self.bufs.get_mut(&id).unwrap();
                assert!(off + len <= self.back[&id].iter().map(|r| r.1).sum());
                self.moved += len;
                let mut at = 0;
                for &(ram, n) in &self.back[&id] {
                    let (a, z) = (off.max(at), (off + len).min(at + n));
                    if a < z {
                        let (b, ram) = (&mut buf[a..z], unsafe { std::slice::from_raw_parts_mut((ram as usize + a - at) as *mut u8, z - a) });
                        if c[0] == 0x0205 { b.copy_from_slice(ram) } else { ram.copy_from_slice(b) }
                    }
                    at += n;
                }
            }
            0x0207 => {
                assert_eq!(c[6], segs[1].1);
                self.virgl(&Self::words(segs[1].0, segs[1].1 as usize / 4));
            }
            t => panic!("comando {t:x}"),
        }
        0x1100
    }

    fn virgl(&mut self, mut w: &[u32]) {
        while let Some(&h) = w.first() {
            let (a, rest) = w[1..].split_at(h as usize >> 16);
            w = rest;
            match h & 0xff {
                1 => {
                    let text: Vec<u8> = a[5..].iter().flat_map(|w| w.to_le_bytes()).take(a[2] as usize - 1).collect();
                    let at = self.known.iter().position(|k| k.0.as_bytes() == text).expect("programma sconosciuto");
                    self.shaders.insert(a[0], at);
                }
                3 => assert!(self.shaders.remove(&a[0]).is_some()),
                12 => self.consts = a[2..].to_vec(),
                17 => {
                    let (dst, src) = ((a[0], a[2] as usize), (a[5], a[7] as usize));
                    let d = self.bufs[&src.0][src.1..src.1 + a[10] as usize].to_vec();
                    self.bufs.get_mut(&dst.0).unwrap()[dst.1..][..d.len()].copy_from_slice(&d);
                }
                31 => self.bound = a[0],
                34 => {
                    assert_eq!(a[2] % 256, 0);
                    self.ssbo[a[1] as usize] = (a[4], a[2] as usize, a[3] as usize);
                }
                36 => {}
                37 => self.launch(a[0], a[3]),
                c => panic!("virgl {c}"),
            }
        }
    }

    fn launch(&mut self, block: u32, blocks: u32) {
        let p = &self.known[self.shaders[&self.bound]].1;
        assert!(block == p.block && blocks <= 65535);
        let load = |(id, off, len): (u32, usize, usize)| -> Vec<AtomicU32> {
            let Some(b) = self.bufs.get(&id) else { return vec![] };
            b[off..off + len].chunks(4).map(|w| AtomicU32::new(u32::from_le_bytes(w.try_into().unwrap()))).collect()
        };
        // Lo stesso buffer in due posti resta uno solo, come sulla GPU: si copia sul primo.
        let n = p.code().unwrap().bufs();
        let mem: Vec<_> = self.ssbo[..n].iter().map(|&s| load(s)).collect();
        let views: Vec<&[AtomicU32]> = mem.iter().map(|m| &m[..]).collect();
        cpu::range(p.code().unwrap(), &self.consts[..32], &views, self.consts[tgsi::FIRST], blocks * block).unwrap();
        for (m, (id, off, _)) in mem.into_iter().zip(self.ssbo).rev() {
            let b = self.bufs.get_mut(&id).unwrap();
            for (i, v) in m.into_iter().enumerate() {
                b[off + 4 * i..][..4].copy_from_slice(&v.into_inner().to_le_bytes());
            }
        }
    }
}

/// Il kernel finto: RAM vera del processo; l'host lavora un comando ogni volta che si guarda l'ora.
struct Kern(Rc<RefCell<Dev>>, RefCell<u64>);

impl Host for Kern {
    fn dma(&mut self, bytes: usize) -> Option<Dma> {
        let len = bytes.next_multiple_of(4096);
        let at = unsafe { alloc_zeroed(Layout::from_size_align(len, 4096).unwrap()) } as usize;
        self.0.borrow_mut().live += len as isize;
        Some(unsafe { Dma::new(at, len, at as u64) })
    }
    fn free(&mut self, d: Dma) {
        self.0.borrow_mut().live -= d.len() as isize;
        unsafe { dealloc(d.at() as *mut u8, Layout::from_size_align(d.len(), 4096).unwrap()) }
    }
    fn bus(&self, at: usize, len: usize) -> Option<u64> {
        let (d, page) = (self.0.borrow(), at & !4095);
        match d.apart.get(&page) {
            Some(b) => (at + len <= page + 4096).then_some(b + (at - page) as u64),
            None => Some(at as u64),
        }
    }
    fn now_us(&self) -> u64 {
        self.0.borrow_mut().step();
        *self.1.borrow_mut() += 100;
        *self.1.borrow()
    }
}

struct Wire(Rc<RefCell<Dev>>);

impl Link for Wire {
    fn ring(&mut self) {
        self.0.borrow_mut().rung = true;
    }
    fn stop(&mut self) {
        self.0.borrow_mut().off = true;
    }
}

fn known(block: u32, make: fn(&mut Program<128>)) -> Known {
    let mut p = Program::<128>::new();
    p.block = block;
    make(&mut p);
    let mut b = vec![0u8; 16 << 10];
    let n = tgsi::emit(p.code().unwrap(), &mut b).unwrap();
    (String::from_utf8(b[..n].to_vec()).unwrap(), p)
}

fn card(lines: &Lines, three: bool) -> (VirtioGpu<'_, Kern, Wire>, Rc<RefCell<Dev>>) {
    let dev = Rc::new(RefCell::new(Dev::default()));
    dev.borrow_mut().known = vec![known(64, kernels::fill), known(64, kernels::copy_rect), known(32, kernels::splitmix_sum)];
    let mut k = Kern(dev.clone(), RefCell::new(0));
    let ring = k.dma(4096).unwrap();
    dev.borrow_mut().ring = ring.bus;
    let q = Queue::new(SIZE, ring.bus, &mut Phys).unwrap();
    (VirtioGpu::new(k, Wire(dev.clone()), lines, q, ring, three).unwrap(), dev)
}

fn span(mem: haiku_gpu::hal::Mem, off: u64, len: u64) -> Span {
    Span { mem, off, len }
}

fn clock() -> impl Fn() -> u64 {
    let t = std::cell::Cell::new(0);
    move || {
        t.set(t.get() + 1);
        t.get()
    }
}

#[test]
fn conforme() {
    let lines = Lines::new();
    let (mut g, dev) = card(&lines, true);
    conform::settle(&mut g, &lines, 1, &clock()).unwrap();
    let before = dev.borrow().live;
    assert_eq!(conform::run(&mut g, &lines, 1, &clock()), Ok(()));
    conform::settle(&mut g, &lines, 1, &clock()).unwrap();
    let d = dev.borrow();
    assert_eq!((d.live, d.bufs.len(), d.shaders.len()), (before, 0, 2)); // restano solo i due programmi interni
}

#[test]
fn porta_solo_cio_che_serve() {
    let lines = Lines::new();
    let (mut g, dev) = card(&lines, true);
    let a = g.alloc(4096, Heap::Shared).unwrap();
    let l = g.alloc(4096, Heap::Local).unwrap();
    assert!(g.map(l).is_none());
    g.map(a).unwrap().fill(5);
    let now = clock();
    let go = |g: &mut VirtioGpu<'_, Kern, Wire>, cmds: &[Cmd<'_>]| {
        let p = lines.next(1);
        dev.borrow_mut().moved = 0;
        g.submit(0, cmds, &[], p).unwrap();
        conform::wait(g, &lines, p, &now).unwrap();
        dev.borrow().moved
    };
    let there = [Cmd::Copy { src: span(a, 0, 4096), dst: span(l, 0, 4096) }];
    assert_eq!(go(&mut g, &there), 4096);
    assert_eq!(go(&mut g, &there), 0); // la CPU non l'ha più toccata
    assert_eq!(go(&mut g, &[Cmd::Fill { dst: span(a, 1024, 512), value: 9 }]), 512);
    assert_eq!(go(&mut g, &there), 0); // l'host ha già il valore nuovo
    assert_eq!(go(&mut g, &[Cmd::Copy { src: span(l, 1000, 64), dst: span(a, 0, 64) }]), 64);
    let b = g.map(a).unwrap();
    assert_eq!((b[0], b[23], b[24], b[25], b[64], b[1024], b[1536]), (5, 5, 9, 0, 5, 9, 5));
    // Memoria di un altro: si porta avanti ogni volta, perché può essere cambiata.
    let mut ram = vec![3u32; 256];
    let m = unsafe { g.import(&[Part { addr: ram.as_mut_ptr() as usize, len: 1024 }]) }.unwrap();
    let from = [Cmd::Copy { src: span(m, 0, 1024), dst: span(l, 0, 1024) }];
    assert_eq!((go(&mut g, &from), go(&mut g, &from)), (1024, 1024));
    // Righe con in mezzo roba di altri: torna solo ciò che è stato scritto.
    let rows = Cmd::CopyRect { src: span(l, 0, 1024), sp: 16, dst: span(m, 0, 1024), dp: 256, line: 16, rows: 4 };
    assert_eq!(go(&mut g, &[Cmd::Fill { dst: span(l, 0, 4096), value: 8 }, Cmd::Barrier { after: Work::COPY, before: Work::COPY }, rows]), 64);
    assert_eq!((ram[0], ram[3], ram[4], ram[63], ram[64], ram[195], ram[196]), (8, 8, 3, 3, 8, 8, 3));
    // Un lancio che riscrive tutto il suo tratto: avanti non va niente, torna solo quello.
    let mut p = Program::<128>::new();
    p.block = 32;
    kernels::splitmix_sum(&mut p);
    let pipe = g.pipeline(p.code().unwrap()).unwrap();
    let bufs = [span(m, 0, 1024)];
    let run = Cmd::Dispatch { pipe, params: &[1, 2, 0, 1, !0], bufs: &bufs, first: 32, threads: 32 };
    assert_eq!(go(&mut g, &[run]), 256);
    assert!((ram[63], ram[128], ram[132]) == (3, 8, 3) && ram[64] != 8);
    g.free(m).unwrap();
}

/// Memoria di seguito per la CPU ma non in RAM: la scheda la vede in fila lo stesso.
#[test]
fn ram_a_pezzi() {
    let lines = Lines::new();
    let (mut g, dev) = card(&lines, true);
    let l = Layout::from_size_align(16 * 4096, 4096).unwrap();
    let ram = unsafe { alloc_zeroed(l) } as usize;
    // Otto pagine di seguito per la CPU, in RAM in disordine: due vicine, le altre no.
    for (k, to) in [14, 12, 13, 15, 8, 10, 9, 11].into_iter().enumerate() {
        dev.borrow_mut().apart.insert(ram + k * 4096, (ram + to * 4096) as u64);
        unsafe { ((ram + to * 4096) as *mut u32).write_bytes(k as u8 + 1, 1024) };
    }
    let m = unsafe { g.import(&[Part { addr: ram, len: 8 * 4096 }]) }.unwrap();
    let a = g.alloc(8 * 4096, Heap::Shared).unwrap();
    let mut go = |cmds: &[Cmd<'_>]| {
        let p = lines.next(1);
        g.submit(0, cmds, &[], p).and_then(|_| conform::wait(&mut g, &lines, p, &clock()))
    };
    go(&[Cmd::Copy { src: span(m, 0, 8 * 4096), dst: span(a, 0, 8 * 4096) }, Cmd::Fill { dst: span(m, 4000, 200), value: 9 }]).unwrap();
    assert_eq!(dev.borrow().back.values().map(Vec::len).max(), Some(7));
    let rect = surface::Rect { x: 0, y: 0, w: 1, h: 1 };
    assert_eq!(go(&[Cmd::Present { screen: 0, src: span(m, 0, 64 * 32 * 4), pitch: 256, rect }]), Err(Error::Unsupported));
    assert!(g.map(a).unwrap().iter().enumerate().all(|(i, &w)| w as usize == i / 4096 + 1));
    let at = |page: usize, w: usize| unsafe { ((ram + page * 4096 + 4 * w) as *const u32).read() };
    assert_eq!((at(14, 999), at(14, 1000), at(14, 1023), at(12, 0), at(12, 25), at(12, 26)), (0x0101_0101, 9, 9, 9, 9, 0x0202_0202));
    g.free(m).unwrap();
    unsafe { dealloc(ram as *mut u8, l) };
}

#[test]
fn schermo() {
    for three in [false, true] {
        let lines = Lines::new();
        let (mut g, dev) = card(&lines, three);
        assert_eq!((g.screens().len(), g.screens()[0].w, g.screens()[0].h), (1, 64, 32));
        let (a, b) = (g.alloc(64 * 32 * 4, Heap::Shared).unwrap(), g.alloc(64 * 32 * 4, Heap::Shared).unwrap());
        g.map(a).unwrap().fill(1);
        g.map(b).unwrap().fill(2);
        let now = clock();
        let show = |g: &mut VirtioGpu<'_, Kern, Wire>, m, x, y, w, h| {
            let p = lines.next(1);
            let rect = surface::Rect { x, y, w, h };
            g.submit(0, &[Cmd::Present { screen: 0, src: span(m, 0, 64 * 32 * 4), pitch: 256, rect }], &[], p)?;
            conform::wait(g, &lines, p, &now)
        };
        show(&mut g, a, 0, 0, 1, 1).unwrap(); // la prima volta va tutta
        show(&mut g, b, 10, 5, 3, 2).unwrap(); // poi solo il rettangolo, anche da un'altra memoria
        let (one, two) = (0x0101_0101, 0x0202_0202);
        {
            let d = dev.borrow();
            let pic = &d.pics[&d.shown].1;
            assert!((0..64 * 32).all(|i| pic[i] == if (10..13).contains(&(i % 64)) && (5..7).contains(&(i / 64)) { two } else { one }));
        }
        assert_eq!(show(&mut g, a, 60, 0, 5, 1), Err(Error::Range));
        g.free(b).unwrap();
        show(&mut g, a, 0, 0, 64, 32).unwrap();
        g.free(a).unwrap();
        let copy = Cmd::Fill { dst: span(a, 0, 4), value: 0 };
        assert_eq!(g.submit(0, &[copy], &[], lines.next(1)), Err(Error::Handle));
        if !three {
            // Chi non calcola non ha niente da aspettare: una barriera non è un guasto.
            g.submit(0, &[Cmd::Barrier { after: Work::COMPUTE, before: Work::ALL }], &[], lines.next(1)).unwrap();
            let c = g.alloc(64, Heap::Local).unwrap();
            assert!(g.map(c).is_some());
            assert_eq!(g.submit(0, &[Cmd::Fill { dst: span(c, 0, 4), value: 0 }], &[], lines.next(1)), Err(Error::Unsupported));
        }
    }
}

#[test]
fn coda_piena_ed_errori_dell_host() {
    let lines = Lines::new();
    let (mut g, dev) = card(&lines, true);
    let l = g.alloc(64, Heap::Local).unwrap();
    let fill = |v| [Cmd::Fill { dst: span(l, 0, 64), value: v }];
    let mut sent = 0;
    let end = loop {
        match g.submit(0, &fill(sent), &[], Point { line: 2, value: sent as u64 + 1 }) {
            Ok(()) => sent += 1,
            e => break e,
        }
    };
    assert!(end == Err(Error::Busy) && sent >= 7, "{end:?} {sent}");
    conform::wait(&mut g, &lines, Point { line: 2, value: sent as u64 }, &clock()).unwrap();
    // Un invio che non starà mai nello slot.
    let long = vec![fill(1)[0]; 1000];
    assert_eq!(g.submit(0, &long, &[], lines.next(2)), Err(Error::NoSpace));
    // L'host rifiuta un comando: scheda persa, e niente viene più segnalato.
    dev.borrow_mut().refuse = 0x0207;
    let p = lines.next(2);
    g.submit(0, &fill(1), &[], p).unwrap();
    assert_eq!(conform::wait(&mut g, &lines, p, &clock()), Err(Error::Lost));
    assert!(dev.borrow().off && !lines.reached(p));
    assert_eq!(g.submit(0, &fill(1), &[], p), Err(Error::Lost));
    assert_eq!(g.alloc(64, Heap::Shared), Err(Error::Lost));
    assert_eq!(g.free(l), Ok(()));
}

#[test]
fn sonno() {
    let lines = Lines::new();
    let (mut g, dev) = card(&lines, true);
    g.sleep();
    assert!(!dev.borrow().off);
    assert_eq!((g.wake(), g.poll(), dev.borrow().off), (Err(Error::Lost), Err(Error::Lost), true));
}

#[test]
fn host_muto() {
    let lines = Lines::new();
    let (mut g, dev) = card(&lines, true);
    let l = g.alloc(64, Heap::Local).unwrap();
    let p = lines.next(1);
    g.submit(0, &[Cmd::Fill { dst: span(l, 0, 64), value: 1 }], &[], p).unwrap();
    dev.borrow_mut().off = true;
    let lost = (0..200_000).find_map(|_| g.poll().err());
    assert_eq!(lost, Some(Error::Lost));
}
