//! Quote elastiche mentre l'app gira: il monolite (registro `ledger`) allarga o restringe i
//! thread concessi; lo scheduler ferma i thread in più (prelazione, `smp::preempt`) e libera i
//! loro core, poi li riprende sugli stessi core quando la quota torna a salire.
use haiku_mk::ledger::{Ledger, Quota, Res};
use haiku_mk::userland::TEST_APP;
use haiku_sched::{cores::pick, governor::split};

use crate::smp::{preempt, wake, POOL};
use crate::user::{self, PREEMPTED};

const APP: u8 = 1;

fn thread_job(t: usize) -> usize {
    user::run_slice(APP, t, crate::paging::USER_BASE) as usize
}

/// Thread `t` sul `t`-esimo core di `mask`; partono solo quelli sui core di `only`.
fn start(mask: u32, only: u32) {
    for (t, c) in (0..32).filter(|c| mask & (1 << c) != 0).enumerate() {
        if only & (1 << c) != 0 {
            while !POOL.submit(c, thread_job, t) {}
        }
    }
    wake();
}

/// Ferma i thread sui core di `mask`: vero se tutti tornano `PREEMPTED`.
fn stop(mask: u32) -> bool {
    (0..32).filter(|c| mask & (1 << c) != 0).all(|c| {
        preempt(c);
        loop {
            if let Some(v) = POOL.take(c) {
                break v as u64 == PREEMPTED;
            }
            core::hint::spin_loop();
        }
    })
}

fn wait_ms(ms: u64) {
    let t = crate::timer::now_us();
    while crate::timer::now_us() < t + ms * 1000 {}
}

/// App con un thread per core concesso: parte larga, il monolite la restringe a 1 core mentre
/// gira (`idle`), poi la riallarga (`request`). Restituisce (core all'inizio, core dopo il
/// restringimento, core alla fine) se ogni passo torna: thread fermati e ripresi, core liberati,
/// conteggio che cresce in ogni fase.
pub fn selftest(cores: u32) -> Option<(u32, u32, u32)> {
    let online = cores as usize;
    let heavy = split(online).1;
    let mut l: Ledger<2> = Ledger::new(Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb: 1024, vram_kb: 0 }, 10, Res::default());
    let min = Res { cpu_threads: 1, ..Res::default() };
    l.admit(APP, min).ok()?;
    if !user::load(APP, &TEST_APP, user::spin_code()) {
        return None;
    }
    let grant = |r: Res| pick(&heavy, online, r.cpu_threads as usize);
    let wide = grant(l.request(APP, Res { cpu_threads: 4, ..Res::default() }).ok()?);
    start(wide, wide);
    wait_ms(2);
    let c0 = user::spin_count(APP);
    // Il monolite restringe: resta solo il primo core, gli altri si fermano e tornano liberi.
    let narrow = grant(l.idle(APP));
    let mut ok = stop(wide & !narrow);
    ok &= (0..32).filter(|c| (wide & !narrow) & (1 << c) != 0).all(|c| !POOL.busy(c));
    wait_ms(2);
    let c1 = user::spin_count(APP);
    // Di nuovo larga: i thread fermati riprendono da dove erano.
    let again = grant(l.request(APP, Res { cpu_threads: 4, ..Res::default() }).ok()?);
    start(again, again & !narrow);
    wait_ms(2);
    ok &= stop(again);
    let c2 = user::spin_count(APP);
    user::kill(APP);
    l.release(APP);
    (ok && c0 > 0 && c1 > c0 && c2 > c1 && l.granted() == Res::default())
        .then_some((wide.count_ones(), narrow.count_ones(), again.count_ones()))
}

/// Il monolite decide da solo. App mista su 3 core: 2 thread finiscono presto, uno resta.
/// Ogni ms il kernel conta i core davvero occupati dall'app e lo manda al registro (`report`);
/// `ledger::tick` vede l'uso basso e restringe la quota senza che nessuno lo chieda.
/// Restituisce (core concessi all'inizio, core concessi alla fine, ms per accorgersene).
pub fn auto_selftest(cores: u32) -> Option<(u32, u32, u32)> {
    let online = cores as usize;
    let heavy = split(online).1;
    let mut l: Ledger<2> = Ledger::new(Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb: 1024, vram_kb: 0 }, 10, Res::default());
    l.admit(APP, Res { cpu_threads: 1, ..Res::default() }).ok()?;
    if !user::load(APP, &TEST_APP, user::mixed_code()) {
        return None;
    }
    let first = l.request(APP, Res { cpu_threads: 4, ..Res::default() }).ok()?.cpu_threads as u32;
    let mut mask = pick(&heavy, online, first as usize);
    start(mask, mask);
    let mut ok = true;
    let mut shrunk_at = 0;
    for ms in 1..=50u32 {
        wait_ms(1);
        // Thread finiti: core di nuovo liberi.
        let cur = mask;
        for c in (0..32).filter(|c| cur & (1 << c) != 0) {
            if let Some(v) = POOL.take(c) {
                ok &= v as u64 == haiku_mk::userland::EXITED;
                mask &= !(1 << c);
            }
        }
        let _ = l.report(APP, Res { cpu_threads: mask.count_ones() as u16, ..Res::default() });
        l.tick(|_, r| {
            if shrunk_at == 0 && (r.cpu_threads as u32) < first {
                shrunk_at = ms;
            }
        });
        if shrunk_at != 0 {
            break;
        }
    }
    let last = l.held(APP)?.cpu_threads as u32;
    ok &= stop(mask);
    user::kill(APP);
    l.release(APP);
    (ok && shrunk_at != 0 && last == mask.count_ones()).then_some((first, last, shrunk_at))
}
