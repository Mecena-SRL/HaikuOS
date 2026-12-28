//! Il suono di Linux prima di ALSA e PulseAudio: OSS, cioè i file `/dev/dsp` e `/dev/mixer`. Chi scrive nel primo suona; i giochi
//! di id Software lo tengono in memoria (`mmap`) e ci mescolano dentro, inseguendo il punto che si sta suonando. Sotto è lo stesso
//! `Stream` di PulseAudio. Scritto dalla documentazione di OSS (4Front, `soundcard.h`); il microfono non c'è.

use super::*;
use crate::mem::Zone;

/// `AFMT_U8`, `AFMT_S16_LE`, `AFMT_S16_BE`: il numero di OSS e il nostro.
const KNOWN: [(u32, u8); 3] = [(8, 0), (0x10, 3), (0x20, 4)];

/// Tutto il volume, a sinistra e a destra.
const FULL: u32 = 100 << 8 | 100;

pub(crate) struct Dsp {
    /// Nasce col primo suono; cambiare formato lo rifà.
    s: Option<Stream>,
    fmt: u8,
    ch: u8,
    rate: u32,
    /// Quanto è grande un pezzo, e quanti ne tiene la scheda.
    frag: u32,
    n: u32,
    /// La memoria in cui il programma mescola da solo, e se ha detto di partire.
    ring: Option<Rc<Zone>>,
    run: bool,
}

impl Default for Dsp {
    fn default() -> Dsp {
        Dsp { s: None, fmt: 0, ch: 1, rate: 8000, frag: 4096, n: 16, ring: None, run: true }
    }
}

impl Dsp {
    fn all(&self) -> u32 {
        self.frag * self.n
    }

    /// Byte che ci stanno ancora.
    pub(crate) fn room(&self) -> u32 {
        self.all().saturating_sub(self.s.as_ref().map_or(0, |s| s.q.len() as u32))
    }

    /// C'è posto per un pezzo, come dice la scheda vera.
    pub(crate) fn ready(&self) -> bool {
        self.room() >= self.frag
    }

    /// Fino alla fine di quello che c'è; vero quando è finito.
    pub(crate) fn drain(&mut self) -> bool {
        let Some(s) = self.s.as_mut().filter(|s| self.ring.is_none() && (s.on || !s.q.is_empty())) else { return true };
        s.drain = Some(0);
        false
    }

    fn stream(&mut self, w: &World) -> &mut Stream {
        let (fmt, ch, rate, frag) = (self.fmt, self.ch, self.rate, self.frag);
        self.s.get_or_insert_with(|| {
            let mut voice = w.audio.and_then(|f| f(rate, ch));
            if let Some(v) = &mut voice {
                v.play(false);
            }
            Stream { id: 0, fmt, ch, rate, map: Vec::new(), voice, q: VecDeque::new(), given: 0, write: 0, asked: i64::MAX / 2, attr: [4 << 20, 0, frag, 0], corked: false, on: false, drain: None, vol: Vec::new(), mute: false, zero: 0, clock: (w.mono)(), heard: 0 }
        })
    }

    fn write(&mut self, w: &World, b: &[u8]) {
        let s = self.stream(w);
        s.put(s.write, b);
        s.write += b.len() as i64;
    }

    fn turn(&mut self, now: u64, vol: u32) -> bool {
        let (all, ring) = (self.all() as u64, self.ring.clone().filter(|_| self.run));
        let Some(s) = &mut self.s else { return false };
        s.vol = [vol & 255, vol >> 8 & 255].map(|v| v * 0x10000 / 100).to_vec();
        if let Some(z) = ring {
            s.attr[2] = 1;
            // Si legge solo quello che serve adesso: il resto il programma lo sta ancora scrivendo.
            let ahead = s.rate as i64 * AHEAD_MS as i64 / 1000 * s.frame();
            let want = ahead - (s.write - s.heard(now) as i64 * s.frame());
            let mut b = alloc::vec![0; want.max(0) as usize];
            let (mut i, at) = (0, s.write as u64);
            while i < b.len() {
                let p = (at + i as u64) % all;
                let k = (b.len() - i).min((all - p).min(PAGE - p % PAGE) as usize);
                if let Some(q) = z.page(p - p % PAGE) {
                    q.read((p % PAGE) as usize, &mut b[i..i + k]);
                }
                i += k;
            }
            s.put(at as i64, &b);
            s.write += b.len() as i64;
        }
        let was = s.given;
        s.pump(now, &mut Vec::new());
        s.given != was && self.ring.is_none()
    }

    /// Un comando (`ioctl`): i numeri da rispondere nel posto `a`.
    fn ctl(&mut self, w: &World, req: u32, v: u32) -> Result<Vec<u32>, Halt> {
        let old = (self.fmt, self.ch, self.rate);
        let (sent, heard) = self.s.as_mut().map_or((0, 0), |s| (s.write, s.heard((w.mono)()) as i64 * s.frame()));
        let r = match req {
            0x5000 => {
                self.s = None;
                return Ok(Vec::new());
            }
            0x5001 => return if self.drain() { Ok(Vec::new()) } else { Err(Halt::Wait) },
            0x5008 | 0x500E | 0x5015 | 0x5016 | 0xC004_5009 => return Ok(Vec::new()),
            0xC004_5002 => {
                self.rate = v.clamp(4000, 192_000);
                self.rate
            }
            0xC004_5003 => {
                self.ch = 1 + (v != 0) as u8;
                self.ch as u32 - 1
            }
            0xC004_5006 => {
                self.ch = v.clamp(1, 2) as u8;
                self.ch as u32
            }
            0xC004_5005 => {
                // Zero vuol dire «quale hai?».
                self.fmt = KNOWN.iter().find(|k| k.0 == v).map_or(if v == 0 { self.fmt } else { 3 }, |k| k.1);
                KNOWN.iter().find(|k| k.1 == self.fmt).map_or(8, |k| k.0)
            }
            0x8004_5002 => self.rate,
            0x8004_5005 => size(self.fmt) as u32 * 8,
            0x8004_5006 => self.ch as u32,
            0xC004_5004 | 0x8004_5004 => self.frag,
            0xC004_500A => {
                (self.frag, self.n) = (1 << (v & 0xFFFF).clamp(7, 15), (v >> 16).clamp(2, 64));
                self.n = self.n.min((1 << 18) / self.frag);
                v
            }
            0x8004_500B => KNOWN.iter().map(|k| k.0).sum(),
            // Quanto posto c'è: pezzi, pezzi in tutto, grandezza, byte.
            0x8010_500C => return Ok(alloc::vec![self.room() / self.frag, self.n, self.frag, self.room()]),
            // Si può tenere in memoria e far partire a comando.
            0x8004_500F => 0x3000,
            0x8004_5010 => self.run as u32 * 2,
            0x4004_5010 => {
                self.run = v & 2 != 0;
                if self.run && self.ring.is_some() {
                    self.stream(w);
                }
                return Ok(Vec::new());
            }
            // Dove si è arrivati: chi mescola da solo deve stare davanti a quello che è già partito, non a quello che si sente.
            0x800C_5012 => {
                let at = if self.ring.is_some() { sent } else { heard } as u32;
                return Ok(alloc::vec![at, at / self.frag, at % self.all()]);
            }
            0x8004_5017 => (sent - heard) as u32,
            0x8004_4D76 => 0x030802,
            _ => return Err(Halt::E(EINVAL)),
        };
        if old != (self.fmt, self.ch, self.rate) {
            self.s = None;
        }
        Ok(alloc::vec![r])
    }
}

impl Session {
    /// `None`: il volume (`/dev/mixer`).
    pub(crate) fn oss_ctl(&mut self, w: &World, t: usize, d: Option<&Rc<RefCell<Dsp>>>, req: u32, a: u64) -> Result<u64, Halt> {
        let v = if req >> 30 == 0 { 0 } else { self.m(t)?.u32(a)? };
        let r = if req >> 8 & 0xFF == 0x4D && req != 0x8004_4D76 {
            // Un volume solo, per il generale e per i suoni dei programmi.
            alloc::vec![match req & 0xFF {
                0 | 4 => {
                    if req >> 30 != 2 {
                        self.pulse.level = Some((v & 255).min(100) | (v >> 8 & 255).min(100) << 8);
                    }
                    self.pulse.level.unwrap_or(FULL)
                }
                0xFE | 0xFB => 0x11,
                0xFC | 0xFD | 0xFF => 0,
                _ => return Err(Halt::E(EINVAL)),
            }]
        } else {
            let mut d = d.ok_or(EINVAL)?.borrow_mut();
            d.ctl(w, req, v)?
        };
        let b: Vec<u8> = r.iter().flat_map(|v| v.to_le_bytes()).collect();
        Ok(self.m(t)?.write(a, &b).map(|_| 0)?)
    }

    pub(crate) fn oss_write(&mut self, w: &World, d: &Rc<RefCell<Dsp>>, b: &[u8]) {
        self.pulse.keep(d);
        d.borrow_mut().write(w, b);
    }

    /// La memoria del suono, per chi mescola da solo.
    pub(crate) fn oss_ring(&mut self, w: &World, d: &Rc<RefCell<Dsp>>, len: u64) -> Result<Rc<Zone>, i64> {
        self.pulse.keep(d);
        let mut x = d.borrow_mut();
        if len.next_multiple_of(PAGE) != (x.all() as u64).next_multiple_of(PAGE) {
            return Err(EINVAL);
        }
        let z = x.ring.get_or_insert_default().clone();
        x.stream(w);
        Ok(z)
    }
}

impl Pulse {
    fn keep(&mut self, d: &Rc<RefCell<Dsp>>) {
        if !self.old.iter().any(|x| Rc::ptr_eq(x, d)) {
            self.old.push(d.clone());
        }
    }

    /// Porta avanti i suoni di OSS; chi è stato chiuso finisce quello che aveva.
    pub(super) fn old_turn(&mut self, now: u64) -> bool {
        let mut any = false;
        let vol = self.level.unwrap_or(FULL);
        self.old.retain(|d| {
            let mut x = d.borrow_mut();
            any |= x.turn(now, vol);
            Rc::strong_count(d) > 1 || !(x.ring.is_some() || x.drain())
        });
        any
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::Tape, *};
    use crate::files::Tree;

    #[test]
    fn dsp() {
        let (tape, now) = (Tape::default(), Cell::new(10_000_000));
        let (t2, mono, mut files) = (tape.clone(), || now.get(), Tree::default());
        let open = |hz: u32, ch: u8| (hz == 4000 && ch == 2).then(|| Box::new(t2.clone()) as Box<dyn Voice>);
        let w = World { files: &mut files, mono: &mono, real: 0, random: &mut || 4, cores: 1, ram_mb: 1, net: None, audio: Some(&open) };
        let d = Rc::new(RefCell::new(Dsp::default()));
        let ctl = |r, v| d.borrow_mut().ctl(&w, r, v).map_err(|_| ()).unwrap();
        // 4000 Hz, stereo, 16 bit, quattro pezzi da 256 byte.
        assert_eq!([ctl(0xC004_5002, 4000), ctl(0xC004_5003, 1), ctl(0xC004_5005, 0x10), ctl(0xC004_500A, 4 << 16 | 8)].concat(), [4000, 1, 0x10, 4 << 16 | 8]);
        assert_eq!(ctl(0x8010_500C, 0), [4, 4, 256, 1024]);
        let mut p = Pulse::default();
        let mut turn = |p: &mut Pulse| {
            now.set(now.get() + 3_000_000);
            p.turn(&w)
        };
        p.keep(&d);
        d.borrow_mut().write(&w, &[0, 64].repeat(64));
        // Mezzo pezzo non parte da solo; con l'altro mezzo sì, fino a 80 millesimi avanti (320 fotogrammi).
        assert!(!turn(&mut p) && tape.0.borrow().is_empty());
        d.borrow_mut().write(&w, &[0, 64].repeat(960));
        assert!(!d.borrow().ready() && turn(&mut p) && d.borrow().room() == 256);
        assert_eq!((tape.0.borrow().len(), tape.0.borrow()[0]), (640, 1 << 30));
        // Se ne sentono 40 (10 millesimi): GETOPTR li conta in byte, GETODELAY dice il resto.
        tape.1.set(10);
        assert_eq!([ctl(0x800C_5012, 0), ctl(0x8004_5017, 0)].concat(), [160, 0, 160, 1888]);
        // Chi chiude aspetta la fine; chi se ne va senza chiudere la sente lo stesso.
        assert!(!d.borrow_mut().drain());
        let left = Rc::downgrade(&d);
        drop(d);
        turn(&mut p);
        assert_eq!((tape.0.borrow().len(), left.strong_count()), (720, 1));
        tape.1.set(128);
        (turn(&mut p), turn(&mut p));
        assert_eq!((tape.0.borrow().len(), left.strong_count()), (1024, 0));

        // In memoria: si legge solo ciò che serve, dal punto in cui si è arrivati, e si ricomincia da capo.
        (tape.0.borrow_mut().clear(), tape.1.set(0));
        let z = Rc::new(Zone::default());
        (0..2).for_each(|k| _ = z.born(k * PAGE, || crate::mem::Page::new([k as u8 + 1; PAGE as usize])));
        let d = Rc::new(RefCell::new(Dsp { fmt: 3, ch: 2, rate: 4000, ring: Some(z), n: 2, ..Dsp::default() }));
        d.borrow_mut().stream(&w);
        p.keep(&d);
        turn(&mut p);
        assert_eq!(d.borrow_mut().ctl(&w, 0x800C_5012, 0).map_err(|_| ()).unwrap(), [1280, 0, 1280]);
        for k in 1..7 {
            tape.1.set(80 * k);
            turn(&mut p);
        }
        let v: Vec<i32> = [2047, 2048, 4095, 4096].map(|i| tape.0.borrow()[i] >> 24).to_vec();
        assert_eq!((tape.0.borrow().len(), &v[..]), (4480, &[1, 2, 2, 1][..]));
    }
}
