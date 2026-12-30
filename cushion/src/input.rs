//! I controller di gioco per i programmi: `/dev/input/eventN` per quelli Linux, XInput e `joyGetPosEx` per
//! quelli Windows. Chi ospita dice a ogni turno quali ci sono e come stanno (`Session::pads`, `Pads::set`), e
//! prende le vibrazioni chieste. Nessuno ha un controller vero in mano: è sempre quello di chi ospita.
use crate::{sys::pack, EINVAL, ENODEV, ENOENT, ENOSPC};
use alloc::{collections::VecDeque, rc::{Rc, Weak}, vec::Vec};
use core::cell::RefCell;
use haiku_gamepad::{btn::*, evdev};
pub use haiku_gamepad::Pad;

/// Eventi che aspettano al massimo per chi non legge; oltre, si ricomincia da com'è adesso.
const QUEUE: usize = 1024;

#[derive(Default)]
pub struct Pads {
    /// Il numero che ha dato chi ospita, com'è, e quante volte è cambiato.
    now: Vec<(u32, Pad, u32)>,
    /// I quattro posti di XInput: chi arriva prende il primo libero e lo tiene.
    slots: [Option<u32>; 4],
    /// Quello che `XInputGetKeystroke` ha già detto, per posto.
    told: [u32; 4],
    opens: Vec<Weak<Input>>,
    /// Vibrazioni da fare: controller, motore grande, motore piccolo.
    pub rumble: Vec<(u32, u16, u16)>,
    /// Quante volte l'elenco è cambiato: la data di `/dev/input`, che i programmi guardano.
    pub(crate) turns: u64,
    /// Un programma Windows li ha guardati.
    seen: bool,
}

/// Un `eventN` aperto.
pub(crate) struct Input {
    pub id: u32,
    s: RefCell<State>,
}

struct State {
    pad: Pad,
    /// Nanosecondi, tipo, codice, valore.
    q: VecDeque<(u64, u16, u16, i32)>,
    /// Le ore degli eventi sono dall'accensione, e non quelle vere.
    mono: bool,
    gone: bool,
    /// Effetti caricati: motore grande, piccolo, millisecondi (0: finché non lo si ferma).
    effects: [Option<(u16, u16, u16)>; evdev::EFFECTS],
    until: u64,
}

impl Pads {
    /// Come stanno adesso. Vero se qualcosa è cambiato, e chi aspetta deve riprovare.
    pub fn set(&mut self, list: &[(u32, Pad)], now: u64) -> bool {
        let mut any = false;
        if !self.now.iter().map(|p| p.0).eq(list.iter().map(|p| p.0)) {
            (any, self.turns) = (true, self.turns + 1);
            self.slots.iter_mut().for_each(|s| *s = s.filter(|s| list.iter().any(|p| p.0 == *s)));
            for (id, _) in list {
                if !self.slots.contains(&Some(*id)) {
                    if let Some(k) = self.slots.iter().position(|s| s.is_none()) {
                        (self.slots[k], self.told[k]) = (Some(*id), 0);
                    }
                }
            }
        }
        let old = core::mem::take(&mut self.now);
        for &(id, p) in list {
            let (was, n) = old.iter().find(|o| o.0 == id).map_or((Pad::default(), 0), |o| (o.1, o.2));
            self.now.push((id, p, n + (was != p) as u32));
            any |= was != p;
        }
        self.opens.retain(|o| o.strong_count() > 0);
        for o in self.opens.iter().filter_map(|o| o.upgrade()) {
            let mut s = o.s.borrow_mut();
            let Some(p) = self.now.iter().find(|p| p.0 == o.id).map(|p| p.1) else {
                (s.gone, any) = (true, any || !s.gone);
                continue;
            };
            let v = evdev::changes(&s.pad, &p);
            s.pad = p;
            if s.q.len() + v.len() > QUEUE {
                // `SYN_DROPPED`: il programma rilegge tutto lo stato.
                s.q.clear();
                s.q.extend([(now, evdev::SYN, 3, 0), (now, evdev::SYN, 0, 0)]);
            } else {
                s.q.extend(v.into_iter().map(|(t, c, x)| (now, t, c, x)));
            }
            if s.until != 0 && now >= s.until {
                s.until = 0;
                self.rumble.push((o.id, 0, 0));
            }
        }
        any
    }

    /// Un programma li sta usando: li tiene aperti, o dall'ultima volta li ha letti.
    pub fn used(&mut self) -> bool {
        core::mem::take(&mut self.seen) | self.opens.iter().any(|o| o.strong_count() > 0)
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = u32> + '_ {
        self.now.iter().map(|p| p.0)
    }

    pub(crate) fn open(&mut self, id: u32) -> Option<Rc<Input>> {
        let pad = self.now.iter().find(|p| p.0 == id)?.1;
        let s = State { pad, q: VecDeque::new(), mono: false, gone: false, effects: [None; evdev::EFFECTS], until: 0 };
        let o = Rc::new(Input { id, s: RefCell::new(s) });
        self.opens.push(Rc::downgrade(&o));
        Some(o)
    }

    /// Il controller al posto `k` di XInput: com'è, e quante volte è cambiato.
    fn slot(&mut self, k: u64) -> Option<(u32, Pad, u32)> {
        self.seen = true;
        let id = (*self.slots.get(k as usize)?)?;
        self.now.iter().find(|p| p.0 == id).copied()
    }

    /// `XINPUT_STATE`. `guide`: anche il pulsante centrale, che solo `XInputGetStateEx` dice.
    pub(crate) fn state(&mut self, k: u64, guide: bool) -> Option<Vec<u8>> {
        let (_, p, n) = self.slot(k)?;
        Some([&n.to_le_bytes()[..], &gamepad(&p, guide)].concat())
    }

    /// `XINPUT_CAPABILITIES`: un controller, con tutto.
    pub(crate) fn caps(&mut self, k: u64) -> Option<Vec<u8>> {
        self.slot(k)?;
        Some([&[1, 1, 0, 0, 0xFF, 0xF3, 0xFF, 0xFF][..], &[0xC0, 0xFF].repeat(4), &[0xFF; 4]].concat())
    }

    pub(crate) fn shake(&mut self, k: u64, strong: u16, weak: u16) -> bool {
        let Some((id, ..)) = self.slot(k) else { return false };
        self.rumble.push((id, strong, weak));
        true
    }

    /// Il prossimo tasto cambiato: codice `VK_PAD_*` e se è giù. `None`: controller assente.
    pub(crate) fn stroke(&mut self, k: u64) -> Option<Option<(u16, bool)>> {
        let (_, p, _) = self.slot(k)?;
        let far = |v: i16, neg: usize, pos: usize| if v < -16000 { 1 << neg } else if v > 16000 { 1 << pos } else { 0 };
        let mut now = VK.iter().enumerate().fold(0, |a, (i, v)| a | ((p.buttons & v.0 != 0) as u32) << i);
        now |= ((p.lt > 32000) as u32) << 14 | ((p.rt > 32000) as u32) << 15;
        now |= far(p.lx, 19, 18) | far(p.ly, 16, 17) | far(p.rx, 23, 22) | far(p.ry, 20, 21);
        let told = &mut self.told[k as usize];
        let i = (now ^ *told).trailing_zeros();
        if i == 32 {
            return Some(None);
        }
        *told ^= 1 << i;
        let code = match i { 0..14 => VK[i as usize].1, 14 | 15 => 0x5806 + i as u16 - 14, 16..20 => 0x5820 + i as u16 - 16, _ => 0x5830 + i as u16 - 20 };
        Some(Some((code, now >> i & 1 != 0)))
    }

    /// `joyGetPosEx`: x, y, z (i grilletti insieme), r, u, v, pulsanti, croce in centesimi di grado.
    pub(crate) fn joy(&mut self, k: u64) -> Option<[u32; 8]> {
        let (_, p, _) = self.slot(k)?;
        let up = |v: i16| (v as i32 + 32768) as u32;
        let order = [A, B, X, Y, LB, RB, BACK, START, LS, RS];
        let b = order.iter().enumerate().fold(0, |a, (i, v)| a | ((p.buttons & v != 0) as u32) << i);
        let d = |b| (p.buttons & b != 0) as i32;
        let pov = match (d(RIGHT) - d(LEFT), d(DOWN) - d(UP)) {
            (0, -1) => 0, (1, -1) => 4500, (1, 0) => 9000, (1, 1) => 13500, (0, 1) => 18000, (-1, 1) => 22500, (-1, 0) => 27000, (-1, -1) => 31500, _ => 65535,
        };
        Some([up(p.lx), up(p.ly), (32767 + (p.lt as i32 - p.rt as i32) / 2) as u32, up(p.ry), up(p.rx), 0, b, pov])
    }
}

/// Pulsante, `VK_PAD_*`.
const VK: [(u32, u16); 14] = [
    (A, 0x5800), (B, 0x5801), (X, 0x5802), (Y, 0x5803), (RB, 0x5804), (LB, 0x5805), (UP, 0x5810), (DOWN, 0x5811), (LEFT, 0x5812), (RIGHT, 0x5813),
    (START, 0x5814), (BACK, 0x5815), (LS, 0x5816), (RS, 0x5817),
];

/// `XINPUT_GAMEPAD`: le leve vanno in su.
fn gamepad(p: &Pad, guide: bool) -> Vec<u8> {
    const BITS: [u32; 16] = [UP, DOWN, LEFT, RIGHT, START, BACK, LS, RS, LB, RB, GUIDE, 0, A, B, X, Y];
    let b = BITS.iter().enumerate().fold(0u64, |a, (i, v)| a | ((p.buttons & v != 0 && (guide || i != 10)) as u64) << i);
    let up = |v: i16| (-(v as i32)).min(32767) as i16 as u16 as u64;
    pack(&[(b, 2), (p.lt as u64 >> 8, 1), (p.rt as u64 >> 8, 1), (p.lx as u16 as u64, 2), (up(p.ly), 2), (p.rx as u16 as u64, 2), (up(p.ry), 2)])
}

impl Input {
    pub fn ready(&self) -> u64 {
        let s = self.s.borrow();
        if s.gone { 8 | 16 } else { 4 | !s.q.is_empty() as u64 }
    }

    pub fn waiting(&self) -> u64 {
        self.s.borrow().q.len() as u64
    }

    /// Eventi interi in `n` byte; `None` se non ce n'è. `real`: l'ora vera di quando il conto valeva zero.
    pub fn read(&self, n: usize, real: u64) -> Result<Option<Vec<u8>>, i64> {
        let mut s = self.s.borrow_mut();
        if s.gone {
            return Err(ENODEV);
        }
        if n < 24 {
            return Err(EINVAL);
        }
        let (k, base) = ((n / 24).min(s.q.len()), if s.mono { 0 } else { real });
        let v: Vec<u8> = s.q.drain(..k).flat_map(|(t, ty, c, x)| {
            let t = t + base;
            pack(&[(t / 1_000_000_000, 8), (t % 1_000_000_000 / 1000, 8), (ty as u64, 2), (c as u64, 2), (x as u32 as u64, 4)])
        }).collect();
        Ok((k > 0).then_some(v))
    }

    /// Eventi scritti: le vibrazioni che partono e si fermano.
    pub fn write(&self, b: &[u8], now: u64, out: &mut Vec<(u32, u16, u16)>) -> Result<(), i64> {
        let mut s = self.s.borrow_mut();
        if s.gone {
            return Err(ENODEV);
        }
        for e in b.chunks_exact(24).map(|e| pack_back(&e[16..])) {
            let (evdev::FF, id, on) = e else { continue };
            let Some((strong, weak, ms)) = s.effects.get(id as usize).copied().flatten() else { continue };
            s.until = if on > 0 && ms > 0 { now + ms as u64 * on.min(1000) as u64 * 1_000_000 } else { 0 };
            out.push(if on > 0 { (self.id, strong, weak) } else { (self.id, 0, 0) });
        }
        Ok(())
    }

    /// Le `ioctl` di evdev: quello da scrivere all'indirizzo, e la risposta. `arg` sono i byte che ci stanno adesso.
    pub fn ctl(&self, req: u32, a: u64, arg: &[u8], out: &mut Vec<(u32, u16, u16)>) -> Result<(Vec<u8>, u64), i64> {
        let mut s = self.s.borrow_mut();
        if s.gone {
            return Err(ENODEV);
        }
        let (nr, len) = (req & 0xFF, (req >> 16 & 0x3FFF) as usize);
        let whole = |v: &[u8]| Ok((v[..v.len().min(len)].to_vec(), 0));
        let part = |mut v: Vec<u8>| {
            v.truncate(len);
            let n = v.len() as u64;
            Ok((v, n))
        };
        let int = |k: usize| arg.get(k..k + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        if req >> 31 == 0 {
            // Verso il controller.
            return match nr {
                0x80 if arg.len() >= 48 => {
                    let (kind, id) = (int(0), int(2) as i16);
                    if kind != evdev::RUMBLE {
                        return Err(EINVAL);
                    }
                    let k = if id < 0 { s.effects.iter().position(|e| e.is_none()).ok_or(ENOSPC)? } else { id as usize };
                    if id >= 0 && s.effects.get(k).is_none_or(|e| e.is_none()) {
                        return Err(EINVAL);
                    }
                    s.effects[k] = Some((int(16), int(18), int(10)));
                    let mut b = arg.to_vec();
                    b[2..4].copy_from_slice(&(k as u16).to_le_bytes());
                    Ok((b, 0))
                }
                0x81 => {
                    let e = s.effects.get_mut(a as usize).ok_or(EINVAL)?;
                    if e.take().is_some() {
                        s.until = 0;
                        out.push((self.id, 0, 0));
                    }
                    Ok((Vec::new(), 0))
                }
                // Tenerlo per sé: lo è già.
                0x90 => Ok((Vec::new(), 0)),
                0xA0 if arg.len() >= 4 => {
                    s.mono = match int(0) { 0 => false, 1 | 7 => true, _ => return Err(EINVAL) };
                    s.q.clear();
                    Ok((Vec::new(), 0))
                }
                _ => Err(EINVAL),
            };
        }
        match nr {
            0x01 => whole(&0x1_0001u32.to_le_bytes()),
            0x02 => whole(&evdev::ID.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()),
            0x06 => part([evdev::NAME.as_bytes(), b"\0"].concat()),
            0x07 => part(alloc::format!("usb-haiku-{}/input0\0", self.id).into_bytes()),
            0x08 => Err(ENOENT),
            0x09 => part(alloc::vec![0; 4]),
            0x18 => part(evdev::pressed(&s.pad)),
            0x19..=0x1B => part(alloc::vec![0; 8]),
            0x20..=0x3F => part(evdev::bits(nr as u16 - 0x20).unwrap_or_else(|| alloc::vec![0; 8])),
            0x40..=0x7F => {
                let k = evdev::AXES.iter().position(|x| x.0 as u32 == nr - 0x40).ok_or(EINVAL)?;
                let (_, lo, hi, fuzz, flat) = evdev::AXES[k];
                whole(&[evdev::axes(&s.pad)[k], lo, hi, fuzz, flat, 0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>())
            }
            0x84 => whole(&(evdev::EFFECTS as u32).to_le_bytes()),
            _ => Err(EINVAL),
        }
    }
}

fn pack_back(e: &[u8]) -> (u16, u16, i32) {
    (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]]), i32::from_le_bytes([e[4], e[5], e[6], e[7]]))
}
