use haiku_sched::cores::{mix_work, pick, Cores};
use haiku_sched::governor::{HEAVY, SYSTEM};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[test]
fn casella_libera_in_coda_fatto() {
    let c: Cores<2> = Cores::new();
    assert!(c.submit(1, |x| x * 2, 21));
    assert!(!c.submit(1, |x| x, 0), "casella occupata");
    assert_eq!(c.take(1), None);
    assert!(!c.poll(0));
    assert!(c.poll(1));
    assert_eq!(c.take(1), Some(42));
    assert!(!c.busy(1));
    assert!(!c.submit(5, |x| x, 0));
}

#[test]
fn domini_e_quota() {
    // 4 core: sistema 0-1, pesante 2-3. Quota di 2 thread all'app pesante.
    assert_eq!(pick(&HEAVY, 4, 2), 0b1100);
    assert_eq!(pick(&HEAVY, 4, 1), 0b0100);
    assert_eq!(pick(&SYSTEM, 4, 8), 0b0011);
    // Un core solo: il dominio pesante è vuoto, il chiamante ripiega sul core di avvio.
    assert_eq!(pick(&HEAVY, 1, 4), 0);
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
