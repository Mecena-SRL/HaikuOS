//! Il suono delle app Linux. Chi si collega a `PATH` parla il protocollo di PulseAudio, che quasi tutte sanno (chi usa ALSA
//! ci arriva con `libasound_module_pcm_pulse.so`), e ogni suo suono diventa una `Voice` del motore del sistema. Senza una
//! scheda audio il tempo passa lo stesso, muto: chi aspetta la fine di un suono non resta fermo.
use super::*;

mod oss;
pub(crate) use oss::Dsp;

pub(crate) const PATH: &str = "/run/user/1000/pulse/native";
/// La versione del protocollo: la prima con i formati scelti a pezzi, che GStreamer vuole.
const VERSION: u32 = 21;
/// Nessuno, niente, o «fai tu».
const NONE: u32 = u32::MAX;
/// Quanto si dà alla scheda prima del tempo.
const AHEAD_MS: u64 = 80;
const NAME: &str = "haiku";

/// Un suono aperto nel motore del sistema.
pub trait Voice {
    /// Fotogrammi che ci stanno ancora.
    fn room(&self) -> usize;
    fn write(&mut self, q31: &[i32]);
    /// Millisecondi già sentiti.
    fn ms(&mut self) -> u32;
    /// Butta ciò che è in coda e riparte a contare da zero.
    fn flush(&mut self);
    fn play(&mut self, on: bool);
}

/// Chi apre i suoni: frequenza e canali.
pub type Audio<'a> = &'a dyn Fn(u32, u8) -> Option<Box<dyn Voice>>;

#[derive(Default)]
pub(crate) struct Pulse {
    clients: Vec<Client>,
    last: u32,
    seen: u64,
    /// I suoni di `/dev/dsp`, e il volume di `/dev/mixer` se qualcuno l'ha toccato.
    old: Vec<Rc<RefCell<Dsp>>>,
    level: Option<u32>,
}

struct Client {
    read: End,
    write: End,
    buf: Vec<u8>,
    id: u32,
    streams: Vec<Stream>,
    dead: bool,
}

/// Un suono di un'app. Le posizioni sono in byte da quando c'è.
struct Stream {
    id: u32,
    fmt: u8,
    ch: u8,
    rate: u32,
    map: Vec<u8>,
    voice: Option<Box<dyn Voice>>,
    /// In attesa di andare alla scheda: comincia alla posizione `given`.
    q: VecDeque<u8>,
    given: i64,
    write: i64,
    /// Byte che ha già l'invito a mandare.
    asked: i64,
    /// `maxlength`, `tlength`, `prebuf`, `minreq`.
    attr: [u32; 4],
    corked: bool,
    on: bool,
    /// Chi aspetta che finisca.
    drain: Option<u32>,
    vol: Vec<u32>,
    mute: bool,
    /// Da dove conta la voce, e senza scheda a che punto è.
    zero: i64,
    clock: u64,
    heard: u64,
}

/// Byte di un campione per formato: 8 bit, A-law e µ-law, 16, float, 32, 24, 24 in 32.
fn size(fmt: u8) -> usize {
    [1, 1, 1, 2, 2, 4, 4, 4, 4, 3, 3, 4, 4][fmt.min(12) as usize]
}

/// Un campione a 32 bit col segno.
fn q31(fmt: u8, b: &[u8]) -> i32 {
    let mut x = [0u8; 4];
    let n = b.len();
    x[4 - n..].copy_from_slice(b);
    // I formati pari dal 4 in poi hanno i byte al contrario.
    if fmt >= 4 && fmt % 2 == 0 {
        x[4 - n..].reverse();
    }
    let v = u32::from_le_bytes(x);
    match fmt {
        0 => (v ^ 1 << 31) as i32,
        5 | 6 => (f32::from_bits(v) * 2147483648.0) as i32,
        11 | 12 => (v << 8) as i32,
        _ => v as i32,
    }
}

const FORMATS: [&str; 13] = ["u8", "aLaw", "uLaw", "s16le", "s16be", "float32le", "float32be", "s32le", "s32be", "s24le", "s24be", "s24-32le", "s24-32be"];

/// Legge i valori, ognuno con davanti la lettera del suo tipo.
struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn tag(&mut self, t: &[u8]) -> Option<u8> {
        self.take(1).map(|x| x[0]).filter(|x| t.contains(x))
    }
    fn be(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u(&mut self) -> Option<u32> {
        self.tag(b"L")?;
        self.be()
    }
    fn b(&mut self) -> Option<bool> {
        Some(self.tag(b"01")? == b'1')
    }
    fn s(&mut self) -> Option<&'a str> {
        if self.tag(b"tN")? == b'N' {
            return Some("");
        }
        let n = self.0.iter().position(|&b| b == 0)?;
        let s = self.take(n + 1)?;
        core::str::from_utf8(&s[..n]).ok()
    }
    fn list(&mut self, t: &[u8], w: usize) -> Option<&'a [u8]> {
        self.tag(t)?;
        let n = self.take(1)?[0] as usize;
        self.take(n * w)
    }
    fn volume(&mut self) -> Option<Vec<u32>> {
        Some(self.list(b"v", 4)?.chunks_exact(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect())
    }
    /// Nomi e valori.
    fn props(&mut self) -> Option<Vec<(&'a str, &'a str)>> {
        self.tag(b"P")?;
        let mut v = Vec::new();
        loop {
            let k = self.s()?;
            if k.is_empty() {
                return Some(v);
            }
            self.u()?;
            self.tag(b"x")?;
            let n = self.be()? as usize;
            v.push((k, core::str::from_utf8(self.take(n)?).unwrap_or("").trim_end_matches('\0')));
        }
    }
}

/// Scrive i valori, allo stesso modo.
struct Out(Vec<u8>);

impl Out {
    /// Una risposta a `tag`, o (comandi dal 61) un messaggio nostro.
    fn new(cmd: u32, tag: u32) -> Out {
        Out(Vec::new()).u(cmd).u(tag)
    }
    fn raw(mut self, t: u8, b: &[u8]) -> Out {
        self.0.push(t);
        self.0.extend_from_slice(b);
        self
    }
    fn u(self, v: u32) -> Out {
        self.raw(b'L', &v.to_be_bytes())
    }
    fn b(self, v: bool) -> Out {
        self.raw(if v { b'1' } else { b'0' }, &[])
    }
    fn s(self, s: &str) -> Out {
        self.raw(b't', s.as_bytes()).zero()
    }
    fn zero(mut self) -> Out {
        self.0.push(0);
        self
    }
    fn usec(self, v: u64) -> Out {
        self.raw(b'U', &v.to_be_bytes())
    }
    fn time(self, ns: u64) -> Out {
        self.raw(b'T', &((ns / 1_000_000_000) as u32).to_be_bytes()).be((ns % 1_000_000_000 / 1000) as u32)
    }
    fn be(mut self, v: u32) -> Out {
        self.0.extend(v.to_be_bytes());
        self
    }
    fn spec(self, fmt: u8, ch: u8, rate: u32) -> Out {
        self.raw(b'a', &[fmt, ch]).be(rate)
    }
    fn map(self, m: &[u8]) -> Out {
        self.raw(b'm', &[m.len() as u8]).bytes(m)
    }
    fn bytes(mut self, b: &[u8]) -> Out {
        self.0.extend_from_slice(b);
        self
    }
    fn volume(self, v: &[u32]) -> Out {
        v.iter().fold(self.raw(b'v', &[v.len() as u8]), |o, v| o.be(*v))
    }
    fn props(self, v: &[(&str, &str)]) -> Out {
        let o = self.raw(b'P', &[]);
        v.iter().fold(o, |o, (k, v)| o.s(k).u(v.len() as u32 + 1).raw(b'x', &(v.len() as u32 + 1).to_be_bytes()).bytes(v.as_bytes()).zero()).raw(b'N', &[])
    }
    /// Il formato, a pezzi.
    fn format(self, fmt: u8, ch: u8, rate: u32) -> Out {
        self.raw(b'f', &[]).raw(b'B', &[1]).props(&[("format.sample_format", &format!("\"{}\"", FORMATS[fmt.min(12) as usize])), ("format.rate", &format!("{rate}")), ("format.channels", &format!("{ch}"))])
    }
}

/// Le casse: a chi chiede si dice una sola uscita.
fn sink(o: Out) -> Out {
    o.u(0).s(NAME).s("HaikuOS").spec(5, 2, 48000).map(&[1, 2]).u(NONE).volume(&[0x10000; 2]).b(false).u(NONE).s("").usec(AHEAD_MS * 1000).s(NAME).u(0x22).props(&[("device.description", "HaikuOS")]).usec(AHEAD_MS * 1000).raw(b'V', &0x10000u32.to_be_bytes()).u(0).u(0x10001).u(NONE).u(0).s("").raw(b'B', &[1]).raw(b'f', &[]).raw(b'B', &[1]).props(&[])
}

impl Stream {
    fn frame(&self) -> i64 {
        size(self.fmt) as i64 * self.ch as i64
    }

    fn input(&self, o: Out, client: u32) -> Out {
        let left = (self.write - self.given).max(0) as u64 * 1_000_000 / (self.frame() as u64 * self.rate as u64);
        o.u(self.id).s("audio").u(NONE).u(client).u(0).spec(self.fmt, self.ch, self.rate).map(&self.map).volume(&self.vol).usec(left).usec(AHEAD_MS * 1000).s("").s(NAME).b(self.mute).props(&[]).b(self.corked).b(true).b(true).format(self.fmt, self.ch, self.rate)
    }

    /// Misure buone per noi: chi chiede troppo poco avrebbe dei buchi.
    fn tune(&mut self, a: [u32; 4]) {
        let f = self.frame() as u32;
        let ms = |n: u32| (self.rate as u64 * n as u64 / 1000) as u32 * f;
        let or = |v: u32, d: u32| if v == NONE || v == 0 { d } else { v } / f * f;
        let max = or(a[0], 4 << 20).clamp(ms(100), 16 << 20);
        let t = or(a[1], ms(500)).clamp(ms(60), max.max(ms(60)));
        let min = or(a[3], t / 4).clamp(f, (t / 2 / f * f).max(f));
        let pre = if a[2] == NONE { t - min } else { (a[2] / f * f).min(t - min) };
        self.attr = [max, t, pre, min];
    }

    /// Byte arrivati per la posizione `at`: di solito in fondo, ma si può anche riscrivere ciò che non è partito.
    fn put(&mut self, at: i64, b: &[u8]) {
        let b = &b[((self.given - at).max(0) as usize).min(b.len())..];
        let k = (at.max(self.given) - self.given) as usize;
        if k + b.len() > self.attr[0] as usize + b.len().min(1 << 20) {
            return;
        }
        if self.q.len() < k {
            self.q.resize(k, if self.fmt == 0 { 128 } else { 0 });
        }
        let over = (self.q.len() - k).min(b.len());
        self.q.iter_mut().skip(k).zip(&b[..over]).for_each(|(q, b)| *q = *b);
        self.q.extend(&b[over..]);
    }

    /// Fotogrammi sentiti da `zero`.
    fn heard(&mut self, now: u64) -> u64 {
        let given = ((self.given - self.zero) / self.frame()) as u64;
        let hz = self.rate as u64;
        if let Some(v) = &mut self.voice {
            self.heard = v.ms() as u64 * hz / 1000;
        } else if self.on && !self.corked {
            // Fotogrammi interi: l'avanzo resta per la prossima volta.
            let n = (now - self.clock) * hz / 1_000_000_000;
            self.heard += n;
            self.clock += n * 1_000_000_000 / hz;
        }
        if self.heard >= given || self.corked || !self.on {
            self.clock = now;
        }
        self.heard = self.heard.min(given);
        self.heard
    }

    /// Porta avanti il suono; i messaggi per l'app vanno in `o`.
    fn pump(&mut self, now: u64, o: &mut Vec<Out>) {
        let f = self.frame();
        let heard = self.heard(now);
        if !self.on && !self.corked && !self.q.is_empty() && (self.q.len() >= self.attr[2] as usize || self.drain.is_some()) {
            self.on = true;
            self.clock = now;
            if let Some(v) = &mut self.voice {
                v.play(true);
            }
            o.push(Out::new(86, NONE).u(self.id));
        }
        if self.on && !self.corked {
            let ahead = ((self.given - self.zero) / f) as u64 - heard;
            let want = (self.rate as u64 * AHEAD_MS / 1000).saturating_sub(ahead) as usize;
            let n = want.min(self.voice.as_ref().map_or(want, |v| v.room())).min(self.q.len() / f as usize);
            if n > 0 {
                // Il cubo: così l'orecchio lo sente salire a passi uguali.
                let gain: Vec<i64> = (0..self.ch as usize).map(|c| {
                    let v = self.vol.get(c).or(self.vol.first()).map_or(1 << 16, |v| *v as i64).min(1 << 17);
                    if self.mute { 0 } else { (v * v >> 16) * v >> 16 }
                }).collect();
                let b: Vec<u8> = self.q.drain(..n * f as usize).collect();
                if let Some(v) = &mut self.voice {
                    let s = b.chunks_exact(size(self.fmt)).zip(gain.iter().cycle());
                    v.write(&s.map(|(b, g)| (q31(self.fmt, b) as i64 * g >> 16).clamp(i32::MIN as i64, i32::MAX as i64) as i32).collect::<Vec<_>>());
                }
                self.given += b.len() as i64;
            // La voce conta a millesimi interi: gli ultimi due non si vedono arrivare.
            } else if self.q.is_empty() && ahead * 500 <= self.rate as u64 {
                if self.attr[2] > 0 {
                    self.on = false;
                }
                match self.drain.take() {
                    Some(t) => o.push(Out::new(2, t)),
                    None if self.attr[2] > 0 => o.push(Out::new(63, NONE).u(self.id)),
                    None => {}
                }
            }
        }
        // Chi scrive prima di quello che è già partito non ha niente in coda.
        let miss = self.attr[1] as i64 - (self.write - self.given) - self.asked;
        if miss >= self.attr[3] as i64 {
            self.asked += miss;
            o.push(Out::new(61, NONE).u(self.id).u(miss as u32));
        }
    }
}

impl Client {
    fn send(&mut self, o: Out) {
        let mut p = self.write.0.borrow_mut();
        for v in [o.0.len() as u32, NONE, 0, 0, 0] {
            p.buf.extend(v.to_be_bytes());
        }
        p.buf.extend(o.0);
    }

    fn data(&mut self, id: u32, at: i64, mode: u32, b: &[u8]) {
        let Some(s) = self.streams.iter_mut().find(|s| s.id == id) else { return };
        let at = at + match mode & 255 { 0 => s.write, 1 => 0, 2 => s.given, _ => s.given + s.q.len() as i64 };
        s.put(at, b);
        s.write = at + b.len() as i64;
        s.asked = (s.asked - b.len() as i64).max(0);
    }

    /// Un comando. `None`: non si capisce, o non c'è quello che chiede.
    fn command(&mut self, cmd: u32, tag: u32, i: &mut In, w: &World, last: &mut u32) -> Option<Out> {
        let o = Out::new(2, tag);
        let now = (w.mono)();
        let of = |v: &mut Vec<Stream>, id: u32| v.iter().position(|s| s.id == id);
        Some(match cmd {
            8 => o.u(VERSION),
            9 => o.u(self.id),
            // Un suono nuovo.
            3 => {
                i.tag(b"a")?;
                let &[mut fmt, mut ch] = i.take(2)? else { return None };
                let mut rate = i.be()?;
                let mut map = i.list(b"m", 1)?.to_vec();
                (i.u()?, i.s()?);
                let max = i.u()?;
                let corked = i.b()?;
                let mut attr = [max, i.u()?, i.u()?, i.u()?];
                i.u()?;
                let mut vol = i.volume()?;
                for _ in 0..7 {
                    i.b()?;
                }
                let mute = i.b()?;
                i.b()?;
                i.props()?;
                // Se il volume l'ha scelto lui; il resto non ci riguarda.
                if !i.b()? {
                    vol.clear();
                }
                for _ in 0..6 {
                    i.b()?;
                }
                // Il primo formato che sappiamo: se dice «da tanto a tanto», il nostro.
                i.tag(b"B")?;
                let n = i.take(1)?[0];
                for _ in 0..n {
                    i.tag(b"f")?;
                    i.tag(b"B")?;
                    let kind = i.take(1)?[0];
                    let p = i.props()?;
                    if kind > 1 || fmt < 13 && ch > 0 && rate > 0 && ch < 33 {
                        continue;
                    }
                    let get = |k: &str| p.iter().find(|x| x.0 == k).map(|x| x.1).filter(|v| !v.contains('{')).and_then(|v| v.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').find(|s| !s.is_empty()));
                    fmt = get("format.sample_format").and_then(|f| FORMATS.iter().position(|x| *x == f)).unwrap_or(5) as u8;
                    rate = get("format.rate").and_then(|r| r.parse().ok()).unwrap_or(48000);
                    ch = get("format.channels").and_then(|r| r.parse().ok()).unwrap_or(2);
                }
                if !(1..=8).contains(&ch) || !(1000..=768_000).contains(&rate) || [1, 2].contains(&fmt) || fmt > 12 || self.streams.len() > 63 {
                    return None;
                }
                if map.len() != ch as usize {
                    map = [&[0][..], &[1, 2], &[1, 2, 3], &[1, 2, 5, 6], &[1, 2, 3, 5, 6], &[1, 2, 3, 7, 5, 6], &[1, 2, 3, 7, 4, 5, 6], &[1, 2, 3, 7, 5, 6, 10, 11]][ch as usize - 1].to_vec();
                }
                vol.resize(ch as usize, 0x10000);
                *last += 1;
                let mut s = Stream { id: *last, fmt, ch, rate, map, voice: w.audio.and_then(|f| f(rate, ch)), q: VecDeque::new(), given: 0, write: 0, asked: 0, attr, corked, on: false, drain: None, vol, mute, zero: 0, clock: now, heard: 0 };
                s.tune(attr);
                attr = s.attr;
                s.asked = attr[1] as i64;
                if let Some(v) = &mut s.voice {
                    v.play(false);
                }
                let o = attr.iter().fold(o.u(s.id).u(s.id).u(attr[1]), |o, a| o.u(*a)).spec(fmt, ch, rate).map(&s.map).u(0).s(NAME).b(false).usec(AHEAD_MS * 1000).format(fmt, ch, rate);
                self.streams.push(s);
                o
            }
            4 => {
                let k = of(&mut self.streams, i.u()?)?;
                self.streams.remove(k);
                o
            }
            // Gli altri comandi di un suono: aspetta la fine, a che punto è, ferma, butta, parti, misure, frequenza.
            12 | 14 | 41 | 42 | 43 | 60 | 72 | 74 => {
                let k = of(&mut self.streams, i.u()?)?;
                let s = &mut self.streams[k];
                match cmd {
                    12 => {
                        if s.q.is_empty() && !s.on {
                            return Some(o);
                        }
                        s.drain = Some(tag);
                        return Some(Out(Vec::new()));
                    }
                    14 => {
                        i.tag(b"T")?;
                        let sent = i.take(8)?;
                        let left = ((s.given - s.zero) / s.frame()) as u64 - s.heard(now);
                        let on = s.on && !s.corked;
                        o.usec(left * 1_000_000 / s.rate as u64).usec(0).b(on).raw(b'T', sent).time(w.real + now).raw(b'r', &s.write.to_be_bytes()).raw(b'r', &s.given.to_be_bytes()).raw(b'R', &0u64.to_be_bytes()).raw(b'R', &(s.given as u64 * on as u64).to_be_bytes())
                    }
                    41 => {
                        s.heard(now);
                        s.corked = i.b()?;
                        s.clock = now;
                        if let Some(v) = &mut s.voice {
                            v.play(!s.corked && s.on);
                        }
                        o
                    }
                    42 => {
                        s.q.clear();
                        // Riparte da dove si era arrivati a scrivere.
                        (s.given, s.zero, s.heard, s.on) = (s.write, s.write, 0, false);
                        if let Some(v) = &mut s.voice {
                            v.flush();
                        }
                        s.asked = 0;
                        o
                    }
                    72 => {
                        s.tune([i.u()?, i.u()?, i.u()?, i.u()?]);
                        s.attr.iter().fold(o, |o, a| o.u(*a)).usec(AHEAD_MS * 1000)
                    }
                    74 => {
                        let hz = i.u()?;
                        if !(1000..=768_000).contains(&hz) {
                            return None;
                        }
                        s.voice = w.audio.and_then(|f| f(hz, s.ch));
                        (s.rate, s.zero, s.heard) = (hz, s.given, 0);
                        if let Some(v) = &mut s.voice {
                            v.play(s.on && !s.corked);
                        }
                        o
                    }
                    _ => {
                        if cmd == 43 && !s.q.is_empty() {
                            let pre = core::mem::replace(&mut s.attr[2], 0);
                            let mut v = Vec::new();
                            s.pump(now, &mut v);
                            s.attr[2] = pre;
                            v.into_iter().for_each(|o| self.send(o));
                        }
                        o
                    }
                }
            }
            20 => o.s("pulseaudio").s("16.1").s("user").s(NAME).spec(5, 2, 48000).s(NAME).s("").u(1).map(&[1, 2]),
            10 => o.u(0),
            13 => (0..5).fold(o, |o, _| o.u(0)),
            21 => {
                let (k, n) = (i.u()?, i.s()?);
                if k != 0 && ![NAME, "@DEFAULT_SINK@", ""].contains(&n) {
                    return None;
                }
                sink(o)
            }
            22 => sink(o),
            28 => o.u(self.id).s("app").u(NONE).s(NAME).props(&[]),
            29 => {
                let k = of(&mut self.streams, i.u()?)?;
                self.streams[k].input(o, self.id)
            }
            30 => self.streams.iter().fold(o, |o, s| s.input(o, self.id)),
            37 | 69 => {
                let k = of(&mut self.streams, i.u()?)?;
                let s = &mut self.streams[k];
                if cmd == 69 {
                    s.mute = i.b()?;
                } else {
                    s.vol = i.volume()?;
                }
                o
            }
            // Elenchi vuoti, e cose che si possono solo accettare: nomi, avvisi, il volume del computer (è della persona).
            24 | 26 | 32 | 34 | 35 | 36 | 38..=40 | 44..=47 | 70 | 71 | 80..=85 | 89 => o,
            _ => return None,
        })
    }

    /// Legge quello che è arrivato.
    fn turn(&mut self, w: &World, last: &mut u32) -> bool {
        let n = {
            let mut p = self.read.0.borrow_mut();
            let n = p.buf.len();
            self.buf.extend(p.buf.drain(..));
            p.got += n as u64;
            p.fds.clear();
            self.dead |= n == 0 && p.writers.strong_count() == 0;
            n
        };
        let b = core::mem::take(&mut self.buf);
        let mut at = 0;
        while let Some(h) = b.get(at..at + 20) {
            let f = |k: usize| u32::from_be_bytes([h[k], h[k + 1], h[k + 2], h[k + 3]]);
            let len = f(0) as usize;
            if len > 16 << 20 {
                self.dead = true;
                break;
            }
            let Some(body) = b.get(at + 20..at + 20 + len) else { break };
            at += 20 + len;
            if f(4) != NONE {
                self.data(f(4), ((f(8) as u64) << 32 | f(12) as u64) as i64, f(16), body);
                continue;
            }
            let mut i = In(body);
            let (Some(cmd), Some(tag)) = (i.u(), i.u()) else {
                self.dead = true;
                break;
            };
            // 5: non c'è.
            let o = self.command(cmd, tag, &mut i, w, last).unwrap_or_else(|| Out::new(0, tag).u(5));
            if !o.0.is_empty() {
                self.send(o);
            }
        }
        self.buf = b[at..].to_vec();
        n > 0
    }
}

impl Pulse {
    pub(crate) fn enter(&mut self, read: End, write: End) {
        self.last += 1;
        self.clients.push(Client { read, write, buf: Vec::new(), id: self.last, streams: Vec::new(), dead: false });
    }

    /// Vero se è successo qualcosa.
    pub(crate) fn turn(&mut self, w: &World) -> bool {
        let mut any = false;
        let now = (w.mono)();
        let time = now - self.seen > 2_000_000;
        for c in &mut self.clients {
            let new = c.turn(w, &mut self.last);
            any |= new;
            if new || time {
                let mut o = Vec::new();
                c.streams.iter_mut().for_each(|s| s.pump(now, &mut o));
                any |= !o.is_empty();
                o.into_iter().for_each(|o| c.send(o));
            }
        }
        if time {
            any |= self.old_turn(now);
            self.seen = now;
        }
        self.clients.retain(|c| !c.dead);
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Tree;

    /// Quello che è arrivato alla scheda, e i fotogrammi già suonati.
    #[derive(Clone, Default)]
    pub(super) struct Tape(pub Rc<RefCell<Vec<i32>>>, pub Rc<Cell<u32>>);

    impl Voice for Tape {
        fn room(&self) -> usize {
            1000
        }
        fn write(&mut self, q31: &[i32]) {
            self.0.borrow_mut().extend(q31);
        }
        fn ms(&mut self) -> u32 {
            self.1.get()
        }
        fn flush(&mut self) {
            self.0.borrow_mut().clear();
        }
        fn play(&mut self, _: bool) {}
    }

    #[test]
    fn un_suono_intero() {
        let tape = Tape::default();
        let (t2, now) = (tape.clone(), Cell::new(10_000_000));
        let open = |hz: u32, ch: u8| (hz == 1000 && ch == 1).then(|| Box::new(t2.clone()) as Box<dyn Voice>);
        let (mono, mut files) = (|| now.get(), Tree::default());
        let w = World { files: &mut files, mono: &mono, real: 0, random: &mut || 4, cores: 1, ram_mb: 1, net: None, audio: Some(&open) };
        let [(r, y), (s, x)] = sys::socket(1, false);
        let mut p = Pulse::default();
        p.enter(s, x);
        let put = |ch: u32, b: Vec<u8>| {
            let mut o = y.0.borrow_mut();
            [b.len() as u32, ch, 0, 0, 0].iter().for_each(|v| o.buf.extend(v.to_be_bytes()));
            o.buf.extend(b);
        };
        // Le risposte: comando, numero e il resto.
        let got = || {
            let b: Vec<u8> = r.0.borrow_mut().buf.drain(..).collect();
            let (mut at, mut v) = (0, Vec::new());
            while at < b.len() {
                let n = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
                let mut i = In(&b[at + 20..at + 20 + n]);
                v.push((i.u().unwrap(), i.u().unwrap(), i.0.to_vec()));
                at += 20 + n;
            }
            v
        };
        put(NONE, Out::new(8, 1).u(35).raw(b'x', &[0; 4]).0);
        // s16le, un canale, 1000 Hz; `prebuf` 100 fotogrammi, volume a metà (un ottavo della forza).
        let o = Out::new(3, 2).spec(3, 1, 1000).map(&[0]).u(NONE).s("").u(NONE).b(false).u(400).u(200).u(20).u(0).volume(&[0x8000]);
        let o = (0..9).fold(o, |o, _| o.b(false)).props(&[("a", "b")]).b(true);
        put(NONE, (0..6).fold(o, |o, _| o.b(false)).raw(b'B', &[0]).0);
        p.turn(&w);
        let v = got();
        assert_eq!((v[0].0, v[0].1, In(&v[0].2).u()), (2, 1, Some(VERSION)));
        let mut i = In(&v[1].2);
        assert_eq!((v[1].0, v[1].1), (2, 2));
        let id = i.u().unwrap();
        assert_eq!((i.u(), i.u()), (Some(id), Some(400)));
        // 90 fotogrammi non bastano per cominciare, 10 altri sì.
        put(id, (0..90i16).flat_map(|k| (k * 80).to_le_bytes()).collect());
        p.turn(&w);
        assert!(tape.0.borrow().is_empty() && got().is_empty());
        put(id, (90..150i16).flat_map(|k| (k * 80).to_le_bytes()).collect());
        put(NONE, Out::new(12, 3).u(id).0);
        p.turn(&w);
        assert_eq!(*tape.0.borrow(), (0..80).map(|k| k * 10 << 16).collect::<Vec<_>>());
        // È partito, e ne vuole ancora.
        assert_eq!(got().iter().map(|m| m.0).collect::<Vec<_>>(), [86, 61]);
        for ms in [50, 100, 149] {
            tape.1.set(ms);
            now.set(now.get() + 5_000_000);
            p.turn(&w);
        }
        assert_eq!(tape.0.borrow().len(), 150);
        assert_eq!(got().last().map(|m| (m.0, m.1)), Some((2, 3)), "finito");
        // Un comando che non c'è, e un suono che non c'è.
        put(NONE, Out::new(51, 4).0);
        put(NONE, Out::new(41, 5).u(77).b(true).0);
        p.turn(&w);
        assert_eq!(got().iter().map(|m| (m.0, m.1)).collect::<Vec<_>>(), [(0, 4), (0, 5)]);
        // Roba a caso non rompe niente.
        put(NONE, vec![b'L', 0, 0, 0, 3, b'L', 0, 0]);
        p.turn(&w);
        assert!(p.clients.is_empty());
    }
}
