//! Motore di memoria unificata contro una macchina finta: tabelle di pagina, bit di accesso, VRAM e
//! disco sono vettori. Chi "tocca" una pagina passa da `Vm::touch`, come una CPU.
use haiku_unimem::*;

fn leak<T: Clone>(v: T, n: usize) -> &'static mut [T] {
    Box::leak(vec![v; n].into_boxed_slice())
}

struct M {
    ram: Vec<PageBuf>,
    back: [Vec<PageBuf>; 2],
    /// vp → (frame, usata)
    pt: Vec<Option<(u32, bool)>>,
    pending: bool,
    dead: Option<Back>,
    writes: usize,
}

impl Hw for M {
    fn frame(&mut self, f: u32) -> *mut PageBuf {
        &mut self.ram[f as usize]
    }
    fn map(&mut self, vp: u32, f: u32) {
        assert!(!self.pending, "map prima di flush");
        assert!(self.pt[vp as usize].replace((f, true)).is_none());
    }
    fn unmap(&mut self, vp: u32) -> bool {
        self.pending = true;
        self.pt[vp as usize].take().expect("era presente").1
    }
    fn flush(&mut self) {
        self.pending = false;
    }
    fn accessed(&mut self, vp: u32) -> bool {
        std::mem::take(&mut self.pt[vp as usize].as_mut().unwrap().1)
    }
    fn read(&mut self, b: Back, s: u32, buf: &mut PageBuf) -> bool {
        *buf = self.back[b as usize][s as usize];
        self.dead != Some(b)
    }
    fn write(&mut self, b: Back, s: u32, buf: &PageBuf) -> bool {
        self.writes += 1;
        self.back[b as usize][s as usize] = *buf;
        self.dead != Some(b)
    }
}

struct Vm {
    e: Engine,
    m: M,
}

impl Vm {
    fn new(ram: usize, vram: usize, ssd: usize) -> Vm {
        let vps = (ram + vram + ssd) * 2 + 64;
        let mut e = Engine::new(leak(PageMeta::EMPTY, vps), leak(FrameMeta::EMPTY, ram), Box::leak(Box::new(Work::NEW)), &[7; 32]);
        for (b, n, c) in [(Back::Vram, vram, 30), (Back::Ssd, ssd, 90)] {
            if n > 0 {
                assert!(e.attach(b, leak(SlotMeta::EMPTY, n), c));
            }
        }
        let z = [0u8; PAGE];
        Vm { e, m: M { ram: vec![[0xEE; PAGE]; ram], back: [vec![z; vram], vec![z; ssd]], pt: vec![None; vps], pending: false, dead: None, writes: 0 } }
    }
    fn touch(&mut self, vp: u32) -> Result<&mut PageBuf, Error> {
        if self.m.pt[vp as usize].is_none() {
            self.e.fault(&mut self.m, vp)?;
        }
        let t = self.m.pt[vp as usize].as_mut().expect("presente dopo l'errore di pagina");
        t.1 = true;
        Ok(&mut self.m.ram[t.0 as usize])
    }
    fn audit(&mut self) {
        self.e.audit(&mut self.m).unwrap();
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Casuale (incomprimibile), testo (comprimibile) o zeri.
fn content(r: &mut Rng, kind: u64) -> PageBuf {
    match kind % 3 {
        0 => std::array::from_fn(|_| r.next() as u8),
        1 => {
            let k = r.next() as usize;
            std::array::from_fn(|i| b"memoria unificata di haiku "[(i + k) % 27] ^ (i / 512) as u8)
        }
        _ => [0; PAGE],
    }
}

#[test]
fn nessun_byte_perso_anche_a_spazio_pieno() {
    // Livelli minuscoli, promessi fino all'ultima pagina: ogni accesso ne sposta altre.
    for (ram, vram, ssd, kind) in [(16, 8, 24, 3), (16, 0, 40, 0), (16, 0, 40, 1), (24, 30, 0, 3), (16, 0, 0, 1), (16, 0, 0, 0), (40, 5, 100, 3)] {
        let mut v = Vm::new(ram, vram, ssd);
        let cap = v.e.capacity();
        assert_eq!(cap, ram + vram + ssd);
        let half = cap / 2;
        let a = v.e.alloc(key("a", "x"), half).unwrap();
        let b = v.e.alloc(key("b", "y"), cap - half).unwrap();
        assert!(b > a + half as u32, "pagina di guardia tra le regioni");
        assert_eq!(v.e.alloc(1, 1), Err(Error::NoSpace), "nessuna promessa oltre lo spazio");
        let vps: Vec<u32> = (a..a + half as u32).chain(b..b + (cap - half) as u32).collect();
        let mut model = vec![[0u8; PAGE]; cap];
        let mut r = Rng(99 + ram as u64 * 7 + ssd as u64);
        for step in 0..6000 {
            // Metà a caso, metà in fila.
            let i = if step / 200 % 2 == 0 { r.next() as usize % cap } else { step % cap };
            assert!(*v.touch(vps[i]).unwrap() == model[i], "passo {step} pagina {i} ({ram},{vram},{ssd})");
            if r.next() % 3 == 0 {
                let k = if kind == 3 { r.next() } else { kind };
                model[i] = content(&mut r, k);
                *v.touch(vps[i]).unwrap() = model[i];
            }
            if step % 50 == 0 {
                v.e.idle(&mut v.m, 8);
            }
            if step % 500 == 0 {
                v.audit();
            }
        }
        assert_eq!(v.e.stats().lost, 0);
        v.e.free(&mut v.m, a).unwrap();
        v.audit();
        v.e.free(&mut v.m, b).unwrap();
        v.audit();
        assert_eq!((v.e.committed(), v.e.ram().1), (0, ram), "tutto restituito");
        assert_eq!((v.e.slots(Back::Vram).1, v.e.slots(Back::Ssd).1), (vram, ssd));
        assert!(v.m.pt.iter().all(|p| p.is_none()));
        assert_eq!(v.e.stats().zram_bytes, 0);
    }
}

#[test]
fn regione_nuova_senza_dati_altrui() {
    let mut v = Vm::new(16, 4, 4);
    let a = v.e.alloc(1, 20).unwrap();
    for i in 0..20 {
        v.touch(a + i).unwrap().fill(0xAA);
    }
    v.e.free(&mut v.m, a).unwrap();
    let b = v.e.alloc(2, 24).unwrap();
    for i in 0..24 {
        assert!(v.touch(b + i).unwrap().iter().all(|&x| x == 0));
    }
}

#[test]
fn fuori_dalla_ram_cifrato_e_alterazioni_riconosciute() {
    let mut v = Vm::new(16, 0, 64);
    let a = v.e.alloc(1, 64).unwrap();
    let mut r = Rng(5);
    let mut data = vec![];
    for i in 0..64 {
        let mut p = content(&mut r, 0);
        p[..16].copy_from_slice(b"PASSWORD-SEGRETA");
        *v.touch(a + i).unwrap() = p;
        data.push(p);
    }
    let on_disk = v.e.residency(a)[3];
    assert!(on_disk >= 40, "{on_disk}");
    assert!(!v.m.back[1].iter().any(|p| p.windows(16).any(|w| w == b"PASSWORD-SEGRETA")));
    // Un bit cambiato in ogni posto del disco: le pagine che ci stanno sono perse, mai sbagliate.
    for p in v.m.back[1].iter_mut() {
        p[100] ^= 1;
    }
    let mut lost = 0;
    for i in 0..64 {
        match v.touch(a + i) {
            Ok(p) => assert!(*p == data[i as usize]),
            Err(e) => {
                assert_eq!(e, Error::Lost);
                lost += 1;
            }
        }
    }
    assert!(lost >= on_disk - 1, "{lost} di {on_disk}");
    v.audit();
}

#[test]
fn due_posti_scambiati_sul_disco_non_passano() {
    let mut v = Vm::new(16, 0, 64);
    let a = v.e.alloc(1, 64).unwrap();
    let mut r = Rng(8);
    for i in 0..64 {
        *v.touch(a + i).unwrap() = content(&mut r, 0);
    }
    let n = v.e.residency(a)[3];
    v.m.back[1].rotate_left(1);
    let lost = (0..64).filter(|&i| v.touch(a + i) == Err(Error::Lost)).count();
    assert!(lost >= n - 1);
}

#[test]
fn disco_guasto_in_scrittura_non_perde_dati() {
    let mut v = Vm::new(32, 8, 40);
    v.m.dead = Some(Back::Ssd);
    let a = v.e.alloc(1, 36).unwrap(); // sta in RAM + VRAM anche senza SSD
    let mut r = Rng(3);
    let data: Vec<PageBuf> = (0..36).map(|_| content(&mut r, 0)).collect();
    for round in 0..3 {
        for i in 0..36 {
            if round == 0 {
                *v.touch(a + i).unwrap() = data[i as usize];
            }
            assert!(*v.touch(a + i).unwrap() == data[i as usize]);
        }
    }
    assert_eq!(v.e.stats().lost, 0);
    assert_eq!(v.e.stats().to_ssd, 0);
}

#[test]
fn testo_compresso_resta_in_ram() {
    // 60 pagine di testo in 32 frame, nessun disco toccato.
    let mut v = Vm::new(32, 0, 64);
    let a = v.e.alloc(1, 60).unwrap();
    let mut r = Rng(3);
    for i in 0..60 {
        *v.touch(a + i).unwrap() = content(&mut r, 1);
    }
    let s = v.e.stats();
    assert_eq!((v.m.writes, s.to_ssd), (0, 0), "{s:?}");
    assert!(s.zram_pages >= 28 && s.zram_bytes < s.zram_pages as u64 * PAGE as u64 / 4, "{s:?}");
}

/// Programma con due parti calde (la 0 e la 5 di 8) e un giro lento su tutto il resto.
fn program(v: &mut Vm, k: u64) -> u64 {
    let n = 160;
    let a = v.e.alloc(k, n).unwrap();
    let mut r = Rng(11);
    for i in 0..n as u32 {
        *v.touch(a + i).unwrap() = content(&mut r, 0);
    }
    let f0 = v.e.stats().faults;
    for step in 0..12_000u32 {
        let hot = r.next() % 100 < 90;
        let i = if hot { r.next() as u32 % 20 + if r.next() % 2 == 0 { 0 } else { 100 } } else { step * 7 % n as u32 };
        v.touch(a + i).unwrap()[0] ^= 1;
        if step % 64 == 0 {
            v.e.idle(&mut v.m, 8);
        }
    }
    let f = v.e.stats().faults - f0;
    v.e.free(&mut v.m, a).unwrap();
    f
}

#[test]
fn impara_quali_parti_tenere_in_ram() {
    let mut v = Vm::new(56, 0, 200);
    let k = key("gioco", "app");
    let first = program(&mut v, k);
    assert!(v.e.take_learned() && !v.e.take_learned());
    let p = v.e.profile(k).unwrap();
    assert!(p.parts[0] > 95 && p.parts[5] > 95, "parti calde: {p:?}");
    assert!([1, 2, 3, 4, 6, 7].iter().all(|&i| p.parts[i] < 64), "parti fredde: {p:?}");
    let second = program(&mut v, k);
    println!("errori di pagina: prima {first}, seconda {second}");
    assert!(second * 10 < first * 9, "prima {first}, seconda {second}");
}

#[test]
fn letture_in_fila_portate_su_in_anticipo() {
    let mut v = Vm::new(64, 0, 200);
    let a = v.e.alloc(1, 200).unwrap();
    let mut r = Rng(2);
    for i in 0..200 {
        *v.touch(a + i).unwrap() = content(&mut r, 0);
    }
    let f0 = v.e.stats().faults;
    for _ in 0..3 {
        for i in 0..200 {
            v.touch(a + i).unwrap();
            v.e.idle(&mut v.m, 2);
        }
    }
    let s = v.e.stats();
    assert!(s.faults - f0 < 400, "600 letture, {} errori di pagina", s.faults - f0);
    assert!(s.ahead_used * 10 > s.ahead * 7, "{s:?}");
}

#[test]
fn profili_salvati_e_riletti() {
    let mut v = Vm::new(56, 0, 200);
    let k = key("gioco", "app");
    program(&mut v, k);
    let mut buf = [0u8; EXPORT_MAX];
    let n = v.e.export(&mut buf);
    let mut w = Vm::new(16, 0, 0);
    let mut bad = buf;
    bad[15] ^= 1;
    assert_eq!(w.e.import(&bad[..n]), None);
    assert_eq!(w.e.import(&buf[..n - 1]), None);
    assert_eq!(w.e.import(&[]), None);
    assert_eq!(w.e.profile(k), None);
    assert_eq!(w.e.import(&buf[..n]), Some(1));
    assert_eq!(w.e.profile(k), v.e.profile(k));
}

#[test]
fn vram_svuotata_prima_di_dormire() {
    let mut v = Vm::new(24, 20, 60);
    let a = v.e.alloc(1, 80).unwrap();
    let mut r = Rng(4);
    let data: Vec<PageBuf> = (0..80).map(|_| content(&mut r, 0)).collect();
    for i in 0..80 {
        *v.touch(a + i).unwrap() = data[i as usize];
    }
    assert!(v.e.residency(a)[2] > 10);
    assert!(v.e.evacuate(&mut v.m, Back::Vram));
    assert_eq!(v.e.residency(a)[2], 0);
    v.audit();
    v.m.back[0].fill([0x55; PAGE]); // la scheda si spegne
    v.e.resume(Back::Vram);
    for i in 0..80 {
        assert!(*v.touch(a + i).unwrap() == data[i as usize]);
    }
    assert!(v.e.residency(a)[2] > 0, "di nuovo in uso");
    v.audit();
    let b = v.e.alloc(2, 10).unwrap();
    assert!(!v.e.evacuate(&mut v.m, Back::Vram), "altrove non c'è posto");
    v.e.resume(Back::Vram);
    v.e.free(&mut v.m, b).unwrap();
    v.audit();
}

#[test]
fn pagine_fuori_da_ogni_regione() {
    let mut v = Vm::new(16, 0, 0);
    let a = v.e.alloc(1, 4).unwrap();
    assert_eq!(v.e.fault(&mut v.m, a + 4), Err(Error::BadPage));
    assert_eq!(v.e.fault(&mut v.m, u32::MAX), Err(Error::BadPage));
    assert_eq!(v.e.free(&mut v.m, a + 1), Err(Error::BadPage));
    assert!(!v.e.set_limit(8), "limite solo a motore vuoto");
}

#[test]
fn frame_prestati_e_ripresi() {
    let mut v = Vm::new(64, 0, 32);
    let a = v.e.alloc(1, 40).unwrap();
    let mut r = Rng(5);
    let page = |r: &mut Rng, k| content(r, k);
    let mut model: Vec<PageBuf> = (0..40).map(|k| page(&mut r, k)).collect();
    for k in 0..40 {
        *v.touch(a + k as u32).unwrap() = model[k];
    }
    // 64 frame, 40 in uso: se ne prestano al massimo i liberi, e mai quelli promessi (96 - 40 - 8 = 48).
    assert_eq!(v.e.spare(8), 24);
    let mut out: Vec<u32> = std::iter::from_fn(|| v.e.lend(8)).collect();
    assert_eq!(out.len(), 24);
    assert!(!v.e.set_limit(8), "con prestiti in giro il conto non si rifà");
    v.audit();
    for &f in &out {
        v.m.ram[f as usize] = [0xAB; PAGE];
    }
    // Le regioni si stringono in quello che resta, senza toccare i prestati.
    let b = v.e.alloc(2, 32).unwrap();
    assert_eq!(v.e.alloc(3, 1), Err(Error::NoSpace));
    for step in 0..2000 {
        let k = r.next() as usize % 40;
        assert!(*v.touch(a + k as u32).unwrap() == model[k]);
        model[k] = page(&mut r, step);
        *v.touch(a + k as u32).unwrap() = model[k];
        v.touch(b + k as u32 % 32).unwrap()[0] = 1;
        v.e.idle(&mut v.m, 8);
    }
    v.audit();
    assert!(out.iter().all(|&f| v.m.ram[f as usize] == [0xAB; PAGE]));
    out.drain(..).for_each(|f| v.e.unlend(f));
    v.audit();
    assert_eq!(v.e.capacity(), 96);
}

/// Le schede guardano la RAM senza passare dalle tabelle: una pagina ferma resta sul suo frame, e tutte
/// le altre continuano ad andare e venire.
#[test]
fn pagine_ferme_per_una_scheda() {
    for (ram, vram, ssd) in [(16, 8, 24), (16, 0, 40), (40, 5, 100), (32, 0, 0)] {
        let mut v = Vm::new(ram, vram, ssd);
        let cap = v.e.capacity();
        let a = v.e.alloc(key("modello", "pesi"), cap).unwrap();
        let mut model = vec![[0u8; PAGE]; cap];
        let mut r = Rng(5 + cap as u64);
        let mut held: Vec<(u32, u32, Vec<u32>)> = vec![];
        for step in 0..8000 {
            match r.next() % 8 {
                0 => {
                    let n = 1 + r.next() as u32 % (ram as u32 / 4);
                    let at = a + r.next() as u32 % (cap as u32 - n);
                    let was = v.e.pinned();
                    match v.e.pin(&mut v.m, at, n) {
                        Ok(()) => held.push((at, n, (at..at + n).map(|p| v.m.pt[p as usize].unwrap().0).collect())),
                        Err(e) => assert!(e == Error::Busy && v.e.pinned() == was, "tutte o nessuna"),
                    }
                }
                1 if !held.is_empty() => {
                    let (at, n, _) = held.swap_remove(r.next() as usize % held.len());
                    v.e.unpin(at, n, r.next() % 2 == 0);
                }
                // La scheda scrive per conto suo in una pagina ferma.
                2 if !held.is_empty() => {
                    let (at, _, frames) = &held[r.next() as usize % held.len()];
                    let k = r.next() as usize % frames.len();
                    let c = content(&mut r, step);
                    v.m.ram[frames[k] as usize] = c;
                    model[(*at - a) as usize + k] = c;
                }
                _ => {
                    let i = r.next() as usize % cap;
                    assert!(*v.touch(a + i as u32).unwrap() == model[i], "passo {step} pagina {i}");
                    if r.next() % 3 == 0 {
                        let c = content(&mut r, step);
                        *v.touch(a + i as u32).unwrap() = c;
                        model[i] = c;
                    }
                }
            }
            v.e.idle(&mut v.m, 4);
            for (at, _, frames) in &held {
                assert!(frames.iter().enumerate().all(|(k, f)| v.m.pt[*at as usize + k].unwrap().0 == *f), "si è mossa");
            }
            if step % 64 == 0 {
                v.audit();
            }
        }
        assert_eq!(v.e.pin(&mut v.m, a, ram as u32 / 4 + 1), Err(Error::NoSpace));
        if let Some((at, n, _)) = held.pop() {
            assert_eq!(v.e.free(&mut v.m, a), Err(Error::Busy));
            v.e.unpin(at, n, false);
        }
        held.iter().for_each(|h| v.e.unpin(h.0, h.1, false));
        assert_eq!(v.e.pinned(), 0);
        v.e.free(&mut v.m, a).unwrap();
        v.audit();
    }
}

#[test]
fn si_impara_cosa_usano_le_schede() {
    let mut v = Vm::new(64, 0, 0);
    let k = key("modello", "pesi");
    let a = v.e.alloc(k, 32).unwrap();
    assert_eq!(v.e.gpu_learned(a), None);
    v.e.gpu_used(a, 32);
    (0..3).for_each(|_| v.e.gpu_used(a + 28, 4)); // l'ultimo ottavo quattro volte
    v.e.free(&mut v.m, a).unwrap();
    assert!(v.e.take_learned());
    let mut b = [0; EXPORT_MAX];
    let n = v.e.export(&mut b);
    let mut w = Vm::new(64, 0, 0);
    assert_eq!(w.e.import(&b[..n]), Some(1));
    let a = w.e.alloc(k, 32).unwrap();
    let (cold, hot) = (w.e.gpu_learned(a).unwrap(), w.e.gpu_learned(a + 31).unwrap());
    assert!(cold < 64 && hot > 3 * cold, "{cold} {hot}");
    // Un profilo di prima, senza schede, si legge ancora.
    let mut old = b"HUP1\x01\0\0\0".to_vec();
    old.extend(k.to_le_bytes());
    old.extend([1, 0, 0, 0, 64, 64, 64, 64, 64, 64, 64, 200, 9, 0, 0, 0]);
    let sum = old.iter().fold(0x811C_9DC5u32, |h, &x| (h ^ x as u32).wrapping_mul(0x0100_0193));
    old.extend(sum.to_le_bytes());
    let mut z = Vm::new(64, 0, 0);
    assert_eq!(z.e.import(&old), Some(1));
    let p = z.e.profile(k).unwrap();
    assert!(p.parts[7] == 200 && p.seq == 9 && p.gpu == [0; PARTS]);
}
