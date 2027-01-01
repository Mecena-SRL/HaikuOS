//! Prova di conformità a `hal`: la stessa per ogni driver, sull'host, in QEMU e sulla scheda vera.

use crate::hal::{Card, Config, Error, RATES};

pub type Failure = (&'static str, Option<Error>);

/// Ciò che la prova misura su una porta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Configurazioni provate.
    pub tried: u32,
    /// Salto più lungo della posizione, in fotogrammi.
    pub jump: u32,
    /// Errore peggiore della frequenza misurata, in milionesimi.
    pub ppm: u32,
}

/// Apre la porta a ogni frequenza che dichiara e guarda che la posizione vada avanti a quella
/// velocità (entro l'1%), senza mai tornare indietro, per `ms` millisecondi l'una.
pub fn run(c: &mut dyn Card, port: usize, ms: u64, now_us: &dyn Fn() -> u64) -> Result<Found, Failure> {
    let p = *c.ports().get(port).ok_or(("porta", None))?;
    let mut found = Found::default();
    for (i, &hz) in RATES.iter().enumerate().filter(|(i, _)| p.rates >> i & 1 != 0) {
        let fmt = crate::fmt::Fmt::ALL[i % 8];
        let cfg = c.fit(port, Config::new(hz, 2, fmt)).filter(|c| c.rate == hz).ok_or(("configurazione", None))?;
        c.open(port, cfg).map_err(|e| ("apertura", Some(e)))?;
        let r = clock(c, port, cfg, ms, now_us, &mut found);
        c.close(port);
        r?;
        found.tried += 1;
    }
    Ok(found)
}

fn clock(c: &mut dyn Card, port: usize, cfg: Config, ms: u64, now_us: &dyn Fn() -> u64, found: &mut Found) -> Result<(), Failure> {
    let size = c.ring(port).len() / cfg.frame();
    if size < cfg.rate as usize / 50 || !c.ring(port).len().is_multiple_of(cfg.frame()) {
        return Err(("anello", None));
    }
    let start = now_us();
    let (mut first, mut last) = (None::<(u64, u64)>, (start, 0));
    // La partenza non conta: c'è chi all'inizio corre per riempirsi la pancia.
    const SETTLE: u64 = 100_000;
    // Ferma così a lungo, la scheda ha finito ciò che aveva davanti e quel tempo è perso (l'audio USB di QEMU
    // dopo la sospensione): non dice niente sulla frequenza. La misura riprende poco dopo, e somma i tratti fra una pausa e l'altra.
    const PAUSE: u64 = 90_000;
    let (mut from, mut moved) = (start + SETTLE, start);
    let mut sum = (0, 0);
    let end = start + SETTLE + (ms * 5 + 200) * 1000;
    while last.0 < end {
        let pos = c.pos(port).map_err(|e| ("posizione", Some(e)))?;
        let t = now_us();
        if pos < last.1 {
            return Err(("posizione indietro", None));
        }
        // Chi va a pacchetti ha bisogno di avere sempre qualcosa davanti.
        c.commit(port, if c.ports()[port].input { pos } else { pos + size as u64 / 2 });
        if pos > last.1 {
            let step = (pos - last.1) as u32;
            let before = (moved, last.1);
            last = (t, pos);
            if t - core::mem::replace(&mut moved, t) >= PAUSE && t >= from {
                if let Some(f) = first.take() {
                    sum = (sum.0 + before.0 - f.0, sum.1 + before.1 - f.1);
                }
                from = t + PAUSE / 2;
            }
            if t < from {
                continue;
            }
            let f = *first.get_or_insert(last);
            found.jump = found.jump.max(step);
            let (long, done) = (sum.0 + t - f.0, sum.1 + pos - f.1);
            if long >= ms * 1000 {
                let real = done * 1_000_000_000_000 / (long * cfg.rate as u64);
                // Un singhiozzo ai bordi pesa meno su una misura lunga; una frequenza sbagliata resta sbagliata.
                if real.abs_diff(1_000_000) < 10_000 {
                    found.ppm = found.ppm.max(real.abs_diff(1_000_000) as u32);
                    return Ok(());
                } else if long >= ms * 5000 {
                    return Err(("frequenza", None));
                }
            }
        } else {
            last.0 = t;
        }
        core::hint::spin_loop();
    }
    // Se andava ancora avanti, sono le pause che non l'hanno lasciata misurare.
    Err((if last.0 - moved >= (end - start) / 2 { "scheda ferma" } else { "frequenza" }, None))
}
