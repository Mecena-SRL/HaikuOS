use haiku_sched::cores::{mix_work, pick, Cores};
use haiku_sched::governor::split;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[test]
fn casella_libera_in_coda_fatto() {
    let c: Cores<2> = Cores::new();
    assert!(c.submit(1, |x| x * 2, 21));
    assert!(!c.submit(1, |x| x, 0), "casella occupata");
    assert_eq!(c.take(1), None);
    assert!(!c.poll(0));
    assert!(c.working(1));
    assert!(c.poll(1));
    assert!(!c.working(1) && c.busy(1), "finito, risultato da prendere");
    assert_eq!(c.take(1), Some(42));
    assert!(!c.busy(1));
    assert!(!c.submit(5, |x| x, 0));
}

#[test]
fn domini_e_quota() {
    // 4 core: sistema 1 core (0), pesante 3 core (1-3). Quota di 2 thread all'app pesante.
    let (sys, heavy) = split(4);
    assert_eq!(pick(&heavy, 4, 2), 0b0110);
    assert_eq!(pick(&heavy, 4, 1), 0b0010);
    assert_eq!(pick(&sys, 4, 8), 0b0001);
    // Un core solo: i due domini condividono il core 0.
    let (sys1, heavy1) = split(1);
    assert_eq!(pick(&heavy1, 1, 4), 0b1);
    assert_eq!(pick(&sys1, 1, 4), 0b1);
}

#[test]
fn core_veri_in_parallelo_stesso_risultato() {
    let cores: Arc<Cores<4>> = Arc::new(Cores::new());
    let stop = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (1..4)
        .map(|id| {
            let (c, s) = (cores.clone(), stop.clone());
            std::thread::spawn(move || while !s.load(Ordering::Relaxed) {
                if !c.poll(id) {
                    std::hint::spin_loop();
                }
            })
        })
        .collect();
    let n = 300_000usize;
    let one = mix_work(n);
    let part = n / 3;
    for id in 1..4 {
        assert!(cores.submit(id, mix_work, ((id - 1) * part) << 32 | part));
    }
    let mut sum = 0usize;
    for id in 1..4 {
        loop {
            if let Some(v) = cores.take(id) {
                sum = sum.wrapping_add(v);
                break;
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    workers.into_iter().for_each(|w| w.join().unwrap());
    assert_eq!(sum, one);
}

#[test]
fn maschere_fino_a_64_core() {
    use haiku_sched::cores::{each, first, MASK_BITS};
    assert_eq!((first(0), first(1), first(63), first(64), first(200)), (0, 1, u64::MAX >> 1, u64::MAX, u64::MAX));
    assert_eq!(each(1 << 63 | 1 << 32 | 1).collect::<Vec<_>>(), [0, 32, 63]);
    let (s, h) = split(MASK_BITS);
    assert_eq!((s.mask.count_ones(), h.mask.count_ones()), (4, 60));
    assert_eq!(haiku_sched::cores::pick(&h, MASK_BITS, 3), 0b111 << 4);
}
