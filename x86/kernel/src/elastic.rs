//! Quote elastiche mentre l'app gira: il monolite (registro `ledger`) allarga o restringe i
//! thread concessi; lo scheduler ferma i thread in più (prelazione, `smp::preempt`) e libera i
//! loro core, poi li riprende (sui core che dà la federazione, `cpumk`) quando la quota torna a salire.
use haiku_mk::ledger::{Ledger, Quota, Res};
use haiku_mk::userland::TEST_APP;
use haiku_cpu::apps::Cores;

use crate::cpumk::{app_cores, finished, release};
use crate::smp::{preempt, wake, POOL};
use crate::user::{self, PREEMPTED};

const APP: u8 = 1;

fn thread_job(t: usize) -> usize {
    user::run_slice(APP, t, crate::paging::USER_BASE) as usize
}

/// Ogni thread sul suo core; partono solo quelli sui core di `only`.
fn start(cores: &Cores, only: u32) {
    for (t, c) in cores.iter().filter(|(_, c)| only & (1 << c) != 0) {
        while !POOL.submit(c, thread_job, t) {}
    }
    wake();
}

/// Ferma i thread sui core di `mask`: vero se tutti tornano `PREEMPTED`. Si fermano tutti anche dopo
/// un errore: un risultato non ritirato terrebbe il core occupato per sempre.
fn stop(mask: u32) -> bool {
    (0..32).filter(|c| mask & (1 << c) != 0).fold(true, |ok, c| {
        preempt(c);
        ok & loop {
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

/// Aspetta che il contatore lasci `from` (un core lento può metterci più di qualche ms).
fn moved(from: u64) -> bool {
    let t = crate::timer::now_us();
    while user::spin_count(APP) == from {
        if crate::timer::now_us() > t + 500_000 {
            return false;
        }
    }
    true
}

/// App con un thread per core concesso: parte larga, il monolite la restringe a 1 core mentre
/// gira (`idle`), poi la riallarga (`request`). Restituisce (core all'inizio, core dopo il
/// restringimento, core alla fine) se ogni passo torna: thread fermati e ripresi, core liberati,
/// conteggio che cresce in ogni fase.
pub fn selftest(cores: u32) -> Option<(u32, u32, u32)> {
    let online = cores as usize;
    let mut l: Ledger<2> = Ledger::new(Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb: 1024, vram_kb: 0 }, 10, Res::default());
    let min = Res { cpu_threads: 1, ..Res::default() };
    l.admit(APP, min).ok()?;
    if !user::load(APP, &TEST_APP, user::spin_code()) {
        return None;
    }
    // Core dalla federazione dei microkernel CPU: restringere toglie gli ultimi thread.
    let grant = |r: Res| app_cores(APP, r.cpu_threads as usize, online);
    let wide = grant(l.request(APP, Res { cpu_threads: 4, ..Res::default() }).ok()?);
    start(&wide, wide.mask());
    let mut ok = moved(0);
    wait_ms(2);
    // Il monolite restringe: resta solo il primo core, gli altri si fermano e tornano liberi.
    let narrow = grant(l.idle(APP));
    let (wide, narrow) = (wide.mask(), narrow.mask());
    ok &= stop(wide & !narrow);
    ok &= (0..32).filter(|c| (wide & !narrow) & (1 << c) != 0).all(|c| !POOL.busy(c));
    // `inc` senza lock: un thread in ritardo può riportare indietro il conto. Da qui lo muove solo
    // quello rimasto.
    let c0 = user::spin_count(APP);
    wait_ms(2);
    ok &= moved(c0);
    let c1 = user::spin_count(APP);
    // Di nuovo larga: i thread fermati riprendono da dove erano.
    let again = grant(l.request(APP, Res { cpu_threads: 4, ..Res::default() }).ok()?);
    start(&again, again.mask() & !narrow);
    let again = again.mask();
    wait_ms(2);
    ok &= moved(c1);
    ok &= stop(again);
    let c2 = user::spin_count(APP);
    user::kill(APP);
    l.release(APP);
    release(APP);
    let good = ok && l.granted() == Res::default();
    if !good {
        crate::console::puts(&alloc::format!("[quote] core {wide:#x} {narrow:#x} {again:#x}, fermati {ok}, passi {c0} {c1} {c2}\n"));
    }
    good
        .then_some((wide.count_ones(), narrow.count_ones(), again.count_ones()))
}

/// Il monolite decide da solo. App mista su 3 core: 2 thread finiscono presto, uno resta.
/// Ogni ms il kernel conta i core davvero occupati dall'app e lo manda al registro (`report`);
/// `ledger::tick` vede l'uso basso e restringe la quota senza che nessuno lo chieda.
/// Restituisce (core concessi all'inizio, core concessi alla fine, ms per accorgersene).
pub fn auto_selftest(cores: u32) -> Option<(u32, u32, u32)> {
    let online = cores as usize;
    let mut l: Ledger<2> = Ledger::new(Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb: 1024, vram_kb: 0 }, 10, Res::default());
    l.admit(APP, Res { cpu_threads: 1, ..Res::default() }).ok()?;
    if !user::load(APP, &TEST_APP, user::mixed_code()) {
        return None;
    }
    let first = l.request(APP, Res { cpu_threads: 4, ..Res::default() }).ok()?.cpu_threads as u32;
    let given = app_cores(APP, first as usize, online);
    let mut mask = given.mask();
    start(&given, mask);
    let mut ok = true;
    let mut shrunk_at = 0;
    for ms in 1..=500u32 {
        wait_ms(1);
        // Thread finiti: core di nuovo liberi.
        let cur = mask;
        for c in (0..32).filter(|c| cur & (1 << c) != 0) {
            if let Some(v) = POOL.take(c) {
                ok &= v as u64 == haiku_mk::userland::EXITED;
                mask &= !(1 << c);
                finished(APP, c);
            }
        }
        let _ = l.report(APP, Res { cpu_threads: mask.count_ones() as u16, ..Res::default() });
        l.tick(|_, _| shrunk_at = ms);
        // Fino all'ultimo restringimento: se un thread finisce tardi (macchina lenta) la quota cala
        // in due volte.
        if shrunk_at != 0 && mask.count_ones() == 1 && l.held(APP).is_some_and(|h| h.cpu_threads == 1) {
            break;
        }
    }
    let last = l.held(APP)?.cpu_threads as u32;
    ok &= stop(mask);
    user::kill(APP);
    l.release(APP);
    release(APP);
    (ok && shrunk_at != 0 && last == mask.count_ones()).then_some((first, last, shrunk_at))
}
