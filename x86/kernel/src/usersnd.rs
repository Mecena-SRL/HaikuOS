//! Il suono delle app isolate (`haiku_mk::sandbox::Sound`), entro la quota del monolite. L'app, da qualunque core, tocca
//! solo il suo tubo, sotto il lucchetto del monolite e coi permessi già controllati lì. Il motore è del ciclo
//! principale: a ogni fotogramma attacca i suoni nuovi, stacca i chiusi e chi ha perso il permesso, ferma chi è in
//! sottofondo senza poterci stare. L'interrupt sveglia l'app quando il tubo va riempito, o ha qualcosa per lei.
use alloc::{sync::Arc, vec::Vec};
use core::ptr::{addr_of_mut, null_mut};
use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, Ordering::*};
use haiku_caps::{nospec, Caps};
use haiku_mk::sandbox::{Deny, Reply, Sound, Way, SOUNDS, SOUND_BYTES};
use haiku_mk::userland::MAX_APPS;
use haudio::engine::{Ear, Quota, Source, To};
use haudio::midi::Heard;
use haudio::{fmt::Fmt, hal::Config, pipe::Pipe};

use crate::{cpumk, snd, user::with_mono};

struct Voice {
    /// Nel motore, quando il ciclo principale ce l'ha attaccata.
    id: Option<u32>,
    pipe: Arc<Pipe>,
    way: Way,
    cfg: Config,
    /// Un brano, non chi suona dal vivo: la scheda può tenerne pronto di più.
    calm: bool,
    hold: bool,
    delay_us: u32,
}

/// Sotto il lucchetto del monolite, come `GONE`: suoni chiusi che il motore ha ancora.
static mut VOICES: [[Option<Voice>; SOUNDS]; MAX_APPS] = [const { [const { None }; SOUNDS] }; MAX_APPS];
static mut GONE: Vec<Voice> = Vec::new();
/// Le app con un suono, un bit a testa.
static USED: AtomicU32 = AtomicU32::new(0);
/// Per l'interrupt: il tubo, e con quanti byte svegliare l'app (almeno tanti, o al massimo se negativo). Li scrive e
/// li toglie solo il ciclo principale, sullo stesso core.
static TUBES: [[(AtomicPtr<Pipe>, AtomicI32); SOUNDS]; MAX_APPS] = [const { [const { (AtomicPtr::new(null_mut()), AtomicI32::new(0)) }; SOUNDS] }; MAX_APPS];
/// Suoni che l'app ha toccato dopo l'ultima sveglia: chi non risponde non si chiama di nuovo.
static WAIT: [AtomicU32; MAX_APPS] = [const { AtomicU32::new(0) }; MAX_APPS];

fn bits(v: u32) -> impl Iterator<Item = usize> {
    (0..32).filter(move |i| v >> i & 1 != 0)
}

/// Byte che passano insieme: un fotogramma, o un messaggio MIDI.
fn unit(way: Way, cfg: Config) -> usize {
    if way == Way::Keys { Heard::SIZE } else { cfg.frame() }
}

/// `Monolith::sound`.
pub fn player(app: u8, s: Sound, page: &mut [u8]) -> Reply {
    let _t = crate::misure::qui(crate::misure::SUONO);
    // SAFETY: chi chiama tiene il lucchetto del monolite.
    let mine = unsafe { &mut (*addr_of_mut!(VOICES))[app as usize] };
    let at = |h: u8| nospec(h as usize, SOUNDS); // il limite l'ha già guardato il contratto
    match s {
        Sound::Open { way, ch, fmt, ms, rate } => {
            let cfg = Config::new(rate, ch, Fmt::ALL[fmt as usize]);
            let bytes = if way == Way::Keys { 4096 } else { (rate as usize * ms as usize / 1000 * cfg.frame()).next_power_of_two().max(256) };
            let used: usize = mine.iter().flatten().map(|v| v.pipe.cap()).sum();
            let Some(h) = mine.iter().position(Option::is_none).filter(|_| snd::ready() && used + bytes <= SOUND_BYTES) else { return Reply::Denied(Deny::Quota) };
            mine[h] = Some(Voice { id: None, pipe: Pipe::new(bytes), way, cfg, calm: ms >= 100, hold: false, delay_us: 0 });
            USED.fetch_or(1 << app, Release);
            Reply::Sound { h: h as u8, n: 0, left: bytes as u32, delay_us: 0 }
        }
        Sound::Data { h, len } => {
            let (Some(v), Some(page)) = (&mine[at(h)], page.get_mut(..len as usize)) else { return Reply::Denied(Deny::BadCall) };
            let one = unit(v.way, v.cfg);
            let whole = |n: usize| (len as usize).min(n) / one * one;
            let n = if v.way == Way::Out { v.pipe.write(&page[..whole(v.pipe.room())]) } else { v.pipe.read(&mut page[..whole(v.pipe.len())]) };
            WAIT[app as usize].fetch_or(1 << h, Release);
            Reply::Sound { h, n: n as u16, left: v.pipe.len() as u32, delay_us: v.delay_us }
        }
        Sound::Hold { h, on } => match &mut mine[at(h)] {
            Some(v) => {
                v.hold = on;
                Reply::Ok
            }
            _ => Reply::Denied(Deny::BadCall),
        },
        Sound::Close { h } => match mine[at(h)].take() {
            Some(v) => {
                // SAFETY: come sopra.
                unsafe { (*addr_of_mut!(GONE)).push(v) };
                Reply::Ok
            }
            None => Reply::Denied(Deny::BadCall),
        },
    }
}

/// L'app è finita: il suo posto può servire subito a un'altra. Col lucchetto del monolite.
pub fn end(app: u8) {
    // SAFETY: lo tiene chi chiama.
    unsafe { (*addr_of_mut!(GONE)).extend((*addr_of_mut!(VOICES))[app as usize].iter_mut().filter_map(Option::take)) };
}

/// Nessuna app ha suoni aperti.
pub fn quiet() -> bool {
    USED.load(Acquire) == 0
}

/// Dal ciclo principale, sul core 0.
pub fn poll() {
    if quiet() {
        return;
    }
    let mut live = Vec::new();
    let gone = with_mono(|m| {
        // SAFETY: lucchetto preso.
        let (all, gone) = unsafe { (&mut *addr_of_mut!(VOICES), &mut *addr_of_mut!(GONE)) };
        for (app, mine) in all.iter_mut().enumerate() {
            let caps = m.sb.caps(app as u8).unwrap_or(Caps::none());
            for (h, slot) in mine.iter_mut().enumerate() {
                gone.extend(slot.take_if(|v| !caps.has(if v.way == Way::In { Caps::MIC } else { Caps::AUDIO })));
                if let Some(v) = slot {
                    live.push((app, h, v.id, v.pipe.clone(), v.way, v.cfg, v.calm, v.hold || !m.sb.may_run(app as u8)));
                }
            }
            if mine.iter().all(Option::is_none) {
                USED.fetch_and(!(1 << app), Relaxed);
            }
        }
        core::mem::take(gone)
    });
    for v in gone {
        TUBES.iter().flatten().filter(|t| core::ptr::eq(t.0.load(Relaxed), &*v.pipe)).for_each(|t| t.0.store(null_mut(), Release));
        v.id.map(|id| snd::with(|e| e.detach(id)));
    }
    for (app, h, had, pipe, way, cfg, calm, hold) in live {
        let now = snd::with(|e| {
            let id = had.or_else(|| {
                let who = app as u16;
                e.grant(who, Quota { streams: SOUNDS as u8, bytes: SOUND_BYTES as u32 });
                match way {
                    Way::Keys => e.listen(who, None, Ear::Pipe(pipe.clone())),
                    _ => e.attach(who, if way == Way::In { To::In } else { To::Out }, cfg, Source::Pipe(pipe.clone())),
                }
                .ok()
            })?;
            if had.is_none() && calm {
                e.calm(id);
            }
            e.hold(id, hold);
            Some((id, e.status(id).map_or(0, |s| s.delay_us)))
        })
        .flatten();
        let lost = with_mono(|_| {
            // SAFETY: lucchetto preso.
            let slot = unsafe { &mut (*addr_of_mut!(VOICES))[app][h] };
            match (&mut *slot, now) {
                (Some(v), Some((id, delay))) if Arc::ptr_eq(&v.pipe, &pipe) => (v.id, v.delay_us) = (Some(id), delay),
                // La scheda non c'è, o non sa farlo: l'app lo scopre alla prossima chiamata.
                (Some(v), None) if Arc::ptr_eq(&v.pipe, &pipe) => *slot = None,
                // Chiusa mentre la si attaccava.
                _ => return now.map(|n| n.0).filter(|_| had.is_none()),
            }
            None
        });
        if let Some(id) = lost {
            snd::with(|e| e.detach(id));
        } else if let (None, Some(_)) = (had, now) {
            let cap = pipe.cap() as i32;
            TUBES[app][h].1.store(match way { Way::Out => -cap / 2, Way::In => cap / 4, Way::Keys => 1 }, Relaxed);
            TUBES[app][h].0.store(Arc::as_ptr(&pipe).cast_mut(), Release);
        }
    }
}

/// Dall'interrupt del timer sul core 0, dopo il giro del motore.
pub fn tick() {
    for app in bits(USED.load(Acquire)) {
        for h in bits(WAIT[app].load(Acquire) & ((1 << SOUNDS) - 1)) {
            let (pipe, when) = (&TUBES[app][h].0, TUBES[app][h].1.load(Relaxed));
            // SAFETY: vivo finché è scritto lì, e lo toglie il ciclo principale di questo core.
            let Some(n) = (unsafe { pipe.load(Acquire).as_ref() }).map(|p| p.len() as i32) else { continue };
            if if when < 0 { n <= -when } else { n >= when } {
                WAIT[app].fetch_and(!(1 << h), AcqRel);
                cpumk::wake(app as u8);
            }
        }
    }
}
