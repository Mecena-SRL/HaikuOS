//! Il sintetizzatore di sistema nel kernel (docs/audio.md). Una tastiera MIDI collegata suona da sé:
//! lo strumento di casa (`Engine::house`) risponde finché un'app non la ascolta.
//!
//! I suoni li calcola `haudio::gm` quando servono, una zona per volta su un core libero, e restano
//! qui: chi li usa (la tastiera, i file MIDI) ne prende una copia condivisa. Un brano parte quando di
//! ogni suo suono c'è almeno una zona. Solo dal ciclo principale.

use alloc::{boxed::Box, format, sync::Arc, vec::Vec};

use haiku_desk::suono::Voce;

use haudio::engine::{Source, To};
use haudio::fmt::Fmt;
use haudio::gm;
use haudio::hal::Config;
use haudio::midi::Msg;
use haudio::smf::{Player, Song};
use haudio::synth::{Synth, Zone, DRUMS, RATE};

use crate::smp::{self, POOL};
use crate::snd::{with, SYSTEM};

#[derive(Default)]
struct State {
    /// I suoni già fatti (o in corso), con le loro zone.
    bank: Vec<(u16, Vec<Arc<Zone>>)>,
    /// La zona in lavorazione: suono, numero, core.
    job: Option<(u16, usize, usize)>,
    /// Lo strumento di casa.
    house: Option<u32>,
    /// I brani aperti e i suoni che aspettano: vuoto, è partito.
    songs: Vec<(u32, Vec<u16>)>,
    since: u64,
}

static mut STATE: Option<State> = None;

/// Con meno memoria libera di così non si preparano suoni nuovi: suona il più vicino che c'è.
const SPARE: usize = 24 << 20;

fn bake(arg: usize) -> usize {
    Box::into_raw(Box::new(gm::bake((arg >> 16) as u16, arg & 0xFFFF))) as usize
}

/// Da `snd::poll`, ogni 50 ms.
pub fn poll() {
    // SAFETY: solo il ciclo principale, sul core 0.
    let s = unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_default() };
    s.host();
    s.collect();
    s.start();
    s.next();
}

/// Aspetta che nessun core stia preparando suoni (prima di sospendere).
pub fn settle() {
    // SAFETY: come `poll`.
    if let Some(s) = unsafe { (*core::ptr::addr_of_mut!(STATE)).as_mut() } {
        while s.job.is_some() {
            s.collect();
            core::hint::spin_loop();
        }
    }
}

impl State {
    /// C'è una tastiera: arriva lo strumento di casa, col pianoforte. Non c'è più: se ne va.
    fn host(&mut self) {
        let keys = with(|e| e.keys().any(|k| k.2)).unwrap_or(false);
        match self.house {
            None if keys => {
                self.house = with(|e| {
                    let id = e.attach(SYSTEM, To::Out, Config::new(RATE, 2, Fmt::S32), Source::Live(Box::new(Synth::new())), false).ok()?;
                    e.house(Some(id));
                    e.note(id, Msg::new(&[0xC0, 0]));
                    Some(id)
                })
                .flatten();
                self.since = crate::timer::now_us();
            }
            Some(id) if !keys => {
                self.house = None;
                with(|e| {
                    e.house(None);
                    e.detach(id);
                });
            }
            _ => {}
        }
    }

    /// Una zona è pronta: va nel deposito e a chi la aspetta.
    fn collect(&mut self) {
        let Some((key, n, core)) = self.job else { return };
        let Some(p) = POOL.take(core) else { return };
        self.job = None;
        // SAFETY: il `Box` di `bake`, preso una volta sola.
        self.keep(key, n, *unsafe { Box::from_raw(p as *mut Zone) });
    }

    fn keep(&mut self, key: u16, n: usize, z: Zone) {
        let z = Arc::new(z);
        if let Some(b) = self.bank.iter_mut().find(|b| b.0 == key) {
            b.1.push(z.clone());
        }
        // Chi ha già il suono a metà ne riceve il resto, con ogni nome sotto cui l'ha chiesto.
        self.each(|s| {
            for k in (0..128).map(|k| k | key & DRUMS).filter(|&k| gm::base(k) == key) {
                if s.has(k) {
                    s.add(k, [z.clone()]);
                }
            }
        });
        if n + 1 == gm::count(key) {
            let kb = self.bank.iter().flat_map(|b| &b.1).map(|z| z.pcm.len() * 2).sum::<usize>() >> 10;
            let what = if key & DRUMS != 0 { "batteria" } else { "suono" };
            kprintln!(&format!("[ok] sintetizzatore: {what} {} pronto, {} zone, {kb} KB in tutto, {} ms", key & 127, n + 1, (crate::timer::now_us() - self.since) / 1000));
        }
    }

    fn each(&mut self, mut f: impl FnMut(&mut Synth)) {
        with(|e| {
            if let Some(s) = self.house.and_then(|id| e.live::<Synth>(id)) {
                f(s);
            }
            self.songs.retain(|(id, _)| e.live::<Player>(*id).map(|p| f(&mut p.synth)).is_some());
        });
    }

    /// Fa partire i brani che hanno di che suonare. Senza memoria per i suoni partono lo stesso.
    fn start(&mut self) {
        let short = crate::mem::heap_free() < SPARE;
        let bank = &self.bank;
        for (id, miss) in self.songs.iter_mut().filter(|s| !s.1.is_empty()) {
            miss.retain(|&k| !short && !bank.iter().any(|b| b.0 == gm::base(k) && !b.1.is_empty()));
            if miss.is_empty() {
                with(|e| e.live::<Player>(*id).map(|p| p.run(true)));
            }
        }
    }

    /// La prossima zona: prima la prima di ogni suono che qualcuno aspetta, poi il resto.
    fn next(&mut self) {
        if self.job.is_some() {
            return;
        }
        let half = self.bank.iter().filter(|b| b.1.len() < gm::count(b.0)).min_by_key(|b| b.1.len()).map(|b| (b.0, b.1.len()));
        let mut want = self.songs.iter().flat_map(|s| &s.1).copied().find(|&k| !self.bank.iter().any(|b| b.0 == gm::base(k)));
        self.each(|s| want = want.or(s.want()));
        let (key, n) = match (want, half) {
            (None, None) => return,
            (None, Some(h)) => h,
            (Some(k), _) => {
                let key = gm::base(k);
                // Già fatto, o da cominciare: chi lo aspetta lo riceve a mano a mano.
                let ready = self.bank.iter().find(|b| b.0 == key).map(|b| b.1.clone());
                if ready.is_none() && crate::mem::heap_free() < SPARE {
                    return;
                }
                self.each(|s| {
                    if s.want() == Some(k) {
                        s.add(k, ready.iter().flatten().cloned());
                    }
                });
                if ready.is_some() {
                    return;
                }
                self.since = crate::timer::now_us();
                self.bank.push((key, Vec::with_capacity(gm::count(key))));
                (key, 0)
            }
        };
        let arg = (key as usize) << 16 | n;
        match (1..crate::idt::CPUS).rev().filter(|&c| smp::online(c)).find(|&c| POOL.submit(c, bake, arg)) {
            Some(c) => {
                smp::wake_one(c as u32);
                self.job = Some((key, n, c));
            }
            // Un core solo: si fa qui, e la scrivania aspetta qualche centesimo di secondo.
            None if !smp::online(1) => self.keep(key, n, gm::bake(key, n)),
            None => {}
        }
    }
}

/// Apre un brano: in pausa finché non si chiama `suona`, e muto finché i suoi suoni non ci sono.
pub fn open(song: Song) -> Option<Box<dyn Voce>> {
    // SAFETY: come `poll`.
    let s = unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_default() };
    let want = song.sounds();
    let len = song.len;
    let mut p = Box::new(Player::new(song));
    for &k in &want {
        let ready = s.bank.iter().find(|b| b.0 == gm::base(k));
        p.synth.add(k, ready.iter().flat_map(|b| &b.1).cloned());
    }
    p.run(want.is_empty());
    let id = with(|e| {
        let id = e.attach(SYSTEM, To::Out, Config::new(RATE, 2, Fmt::S32), Source::Live(p), false).ok()?;
        e.hold(id, true);
        e.calm(id);
        Some(id)
    })??;
    s.songs.push((id, want));
    Some(Box::new(Notes { id, len, at: 0 }))
}

/// Un brano di note visto dalla scrivania.
struct Notes {
    id: u32,
    len: u64,
    /// Ultimo fotogramma suonato visto.
    at: u64,
}

impl Voce for Notes {
    fn posto(&self) -> usize {
        0
    }
    fn scrivi(&mut self, _: &[i32]) {}
    fn ms(&mut self) -> u32 {
        self.at = with(|e| e.live::<Player>(self.id).map(|p| p.at().0)).flatten().unwrap_or(self.at);
        (self.at * 1000 / RATE as u64) as u32
    }
    fn vai(&mut self, ms: u32) {
        with(|e| e.live::<Player>(self.id).map(|p| p.seek(ms as u64 * RATE as u64 / 1000)));
    }
    fn suona(&mut self, si: bool) {
        with(|e| e.hold(self.id, !si));
    }
    fn vuota(&self) -> bool {
        self.at >= self.len
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        with(|e| e.detach(self.id));
    }
}
