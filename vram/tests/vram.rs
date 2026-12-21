// Gestore della memoria video: posizionamento, compattazione, sfratto, RAM di riserva, contenuti integri.
use haiku_vram::{apply, Error, Handle, Mode, Tier, Vram, ALIGN};

/// VRAM da 64 KiB a 0x1000, RAM di riserva da 64 KiB subito dopo: stesso spazio di indirizzi.
const BASE: usize = 0x1000;
const VSIZE: usize = 64 * 1024;
const RSIZE: usize = 64 * 1024;

fn vram() -> Vram<16> {
    let mut v = Vram::new();
    v.set_pool(Tier::Vram, BASE, VSIZE);
    v.set_pool(Tier::Ram, BASE + VSIZE, RSIZE);
    v
}

#[test]
fn allocs_are_aligned_and_disjoint() {
    let mut v = vram();
    let a = v.alloc(10, 10, 4, false).unwrap();
    let b = v.alloc(3, 1, 4, false).unwrap();
    let (sa, sb) = (v.get(a).unwrap(), v.get(b).unwrap());
    assert_eq!(sa.tier, Tier::Vram);
    assert_eq!(sa.addr % ALIGN, 0);
    assert!(sb.addr >= sa.addr + sa.bytes);
    assert_eq!(v.used(Tier::Vram), 512 + 256);
    assert_eq!(v.alloc(0, 5, 4, false), Err(Error::BadSize));
    assert_eq!(v.alloc(1000, 1000, 4, false), Err(Error::BadSize));
}

#[test]
fn freed_handle_is_stale() {
    let mut v = vram();
    let a = v.alloc(8, 8, 4, false).unwrap();
    v.free(a).unwrap();
    assert_eq!(v.get(a), None);
    assert_eq!(v.free(a), Err(Error::BadHandle));
    let b = v.alloc(8, 8, 4, false).unwrap();
    assert_ne!(a, b, "stesso slot, generazione nuova");
}

#[test]
fn fragmentation_is_solved_by_compaction_with_moves() {
    let mut v = vram();
    // Quattro blocchi da 16 KiB riempiono la VRAM; liberati il primo e il terzo restano due buchi.
    let hs: Vec<Handle> = (0..4).map(|_| v.alloc(64, 64, 4, false).unwrap()).collect();
    v.free(hs[0]).unwrap();
    v.free(hs[2]).unwrap();
    assert_eq!(v.largest_free(Tier::Vram), 16 * 1024);
    let big = v.alloc(128, 64, 4, false).unwrap(); // 32 KiB: entra solo compattando
    assert_eq!(v.get(big).unwrap().tier, Tier::Vram);
    assert_eq!(v.stats.compactions, 1);
    assert_eq!(v.moves().len(), 2, "le due superfici rimaste scorrono verso l'inizio");
    assert!(v.moves().iter().all(|m| m.dst < m.src));
}

#[test]
fn purgeable_lru_is_evicted_but_not_this_frame() {
    let mut v = vram();
    let a = v.alloc(64, 64, 4, true).unwrap();
    v.next_frame();
    let b = v.alloc(64, 64, 4, true).unwrap();
    v.next_frame();
    let c = v.alloc(64, 64, 4, false).unwrap();
    let d = v.alloc(64, 64, 4, false).unwrap(); // VRAM piena
    v.touch(b);
    let e = v.alloc(64, 64, 4, false).unwrap();
    assert_eq!(v.get(a), None, "sfrattata la rigenerabile meno usata");
    assert!(v.get(b).is_some() && v.get(c).is_some() && v.get(d).is_some() && v.get(e).is_some());
    assert_eq!(v.stats.evictions, 1);
    // `b` è stata toccata in questo fotogramma: non si sfratta, e non c'è altro: separato = errore.
    assert_eq!(v.alloc(64, 64, 4, false), Err(Error::NoSpace));
}

#[test]
fn unified_mode_spills_to_ram_and_rebalance_promotes() {
    let mut v = vram();
    v.set_mode(Mode::Unified);
    let hs: Vec<Handle> = (0..4).map(|_| v.alloc(64, 64, 4, false).unwrap()).collect();
    let extra = v.alloc(64, 64, 4, false).unwrap();
    assert_eq!(v.get(extra).unwrap().tier, Tier::Ram);
    assert_eq!(v.stats.spills, 1);
    assert_eq!(v.rebalance(4), 0, "nessun posto libero in VRAM");
    v.free(hs[1]).unwrap();
    v.clear_moves();
    assert_eq!(v.rebalance(4), 1);
    let s = v.get(extra).unwrap();
    assert_eq!(s.tier, Tier::Vram);
    assert_eq!(v.moves()[0].dst, s.addr);
    assert_eq!(v.used(Tier::Ram), 0);
}

#[test]
fn separate_mode_never_uses_ram() {
    let mut v = vram();
    for _ in 0..4 {
        v.alloc(64, 64, 4, false).unwrap();
    }
    assert_eq!(v.alloc(64, 64, 4, false), Err(Error::NoSpace));
    assert_eq!(v.used(Tier::Ram), 0);
}

#[test]
fn table_full_is_reported() {
    let mut v: Vram<2> = Vram::new();
    v.set_pool(Tier::Vram, 0, 1 << 20);
    v.alloc(1, 1, 4, false).unwrap();
    v.alloc(1, 1, 4, false).unwrap();
    assert_eq!(v.alloc(1, 1, 4, false), Err(Error::Full));
}

/// Generatore pseudo-casuale semplice (LCG), riproducibile.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// Riempie la superficie con un motivo che dipende dal suo numero.
fn paint(mem: &mut [u8], v: &Vram<16>, h: Handle, tag: u8) {
    let s = v.get(h).unwrap();
    for (k, b) in mem[s.addr - BASE..s.addr - BASE + s.bytes].iter_mut().enumerate() {
        *b = tag ^ (k % 251) as u8;
    }
}

fn intact(mem: &[u8], v: &Vram<16>, h: Handle, tag: u8) -> bool {
    let s = v.get(h).unwrap();
    mem[s.addr - BASE..s.addr - BASE + s.bytes].iter().enumerate().all(|(k, &b)| b == tag ^ (k % 251) as u8)
}

#[test]
fn stress_contents_survive_every_operation() {
    let mut v = vram();
    v.set_mode(Mode::Unified);
    let mut mem = vec![0u8; VSIZE + RSIZE];
    let mut live: Vec<(Handle, u8)> = Vec::new();
    let mut rng = Lcg(42);
    for step in 0..4000u32 {
        match rng.next() % 6 {
            0 | 1 => {
                let (w, h) = (1 + rng.next() as u32 % 100, 1 + rng.next() as u32 % 60);
                if let Ok(hd) = v.alloc(w, h, 4, rng.next() % 3 == 0) {
                    apply(v.moves(), &mut mem, BASE);
                    v.clear_moves();
                    let tag = (step % 256) as u8;
                    paint(&mut mem, &v, hd, tag);
                    live.push((hd, tag));
                } else {
                    apply(v.moves(), &mut mem, BASE);
                    v.clear_moves();
                }
            }
            2 if !live.is_empty() => {
                let k = rng.next() as usize % live.len();
                v.free(live.swap_remove(k).0).unwrap();
            }
            3 => {
                v.rebalance(2);
                apply(v.moves(), &mut mem, BASE);
                v.clear_moves();
            }
            4 if !live.is_empty() => {
                let k = rng.next() as usize % live.len();
                v.touch(live[k].0);
            }
            _ => v.next_frame(),
        }
        // Le superfici sfrattate spariscono; tutte le altre hanno ancora il loro contenuto.
        live.retain(|(h, _)| v.get(*h).is_some());
        for &(h, tag) in &live {
            assert!(intact(&mem, &v, h, tag), "passo {step}: contenuto rovinato");
        }
        assert!(v.used(Tier::Vram) <= VSIZE && v.used(Tier::Ram) <= RSIZE);
    }
    assert!(v.stats.compactions > 0 && v.stats.evictions > 0 && v.stats.spills > 0 && v.stats.promotions > 0, "{:?}", v.stats);
}

#[test]
fn owner_limit_from_monolith() {
    // App 1 con 8 KiB di VRAM: separato → Quota oltre il limite; unificato → in RAM.
    let mut v = vram();
    v.set_limit(1, 8 * 1024);
    let a = v.alloc_as(1, 32, 32, 4, false).unwrap(); // 4 KiB
    let b = v.alloc_as(1, 32, 32, 4, true).unwrap();
    assert_eq!(v.owned(1, Tier::Vram), 8 * 1024);
    assert_eq!(v.alloc_as(1, 1, 1, 4, false), Err(Error::Quota));
    assert_eq!(v.alloc_as(9, 1, 1, 4, false), Err(Error::Quota));
    v.alloc(32, 32, 4, false).unwrap(); // il sistema non ha limite
    v.set_mode(Mode::Unified);
    let c = v.alloc_as(1, 32, 32, 4, false).unwrap();
    assert_eq!(v.get(c).unwrap().tier, Tier::Ram);
    // Revoke a 0: sfrattata la rigenerabile, l'altra va in RAM.
    assert_eq!(v.set_limit(1, 0), 0);
    assert!(v.get(b).is_none());
    assert_eq!(v.get(a).unwrap().tier, Tier::Ram);
    assert_eq!(v.moves().len(), 1);
    v.clear_moves();
    // Con il limite a 0 rebalance non la riporta in VRAM; con il limite di nuovo sì.
    assert_eq!(v.rebalance(4), 0);
    v.set_limit(1, 8 * 1024);
    assert_eq!(v.rebalance(4), 2);
    assert_eq!(v.owned(1, Tier::Vram), 8 * 1024);
}
