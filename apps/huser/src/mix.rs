//! Il suono di un programma: tutte le uscite che apre (`wave.rs`, `dsound.rs`) mescolate in una sola, stereo, alla frequenza
//! della prima che suona. Va al sistema con `HaikuSound`, che la dà al suo motore; un thread nostro ne tiene pronto un poco.
use crate::*;

extern "system" {
    pub fn CreateThread(sa: usize, stack: usize, f: usize, arg: usize, flags: u32, id: *mut u32) -> usize;
    fn Sleep(ms: u32);
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    /// Mette in fila `n` fotogrammi stereo a 32 bit (nessuno: guarda e basta) e dice quanti mancano da sentire; `drop`:
    /// prima butta quelli in fila.
    fn HaikuSound(p: *const i32, n: usize, rate: u32, drop: u32) -> usize;
}

/// `WAVEFORMATEX`, quello che serve: canali, frequenza, bit, virgola mobile.
#[derive(Clone, Copy, Default)]
pub struct Shape { pub ch: u32, pub rate: u32, pub bits: u32, pub float: bool }

impl Shape {
    /// 1 interi, 3 virgola mobile, 0xFFFE lo dice il primo numero più avanti.
    pub unsafe fn read(f: *const u8) -> Option<Shape> {
        let at = |o: usize| (f.add(o) as *const u16).read_unaligned() as u32;
        let tag = if at(0) == 0xFFFE { at(24) } else { at(0) };
        let s = Shape { ch: at(2), rate: at(4) | at(6) << 16, bits: at(14), float: tag == 3 };
        ((1..=8).contains(&s.ch) && (4000..=192_000).contains(&s.rate) && matches!((tag, s.bits), (1, 8 | 16 | 24 | 32) | (3, 32))).then_some(s)
    }
    pub fn frame(&self) -> u32 { self.ch * self.bits / 8 }
    unsafe fn one(&self, p: *const u8, c: u32) -> f32 {
        let p = p.add((c * self.bits / 8) as usize);
        match self.bits {
            8 => (*p as f32 - 128.0) / 128.0,
            16 => (p as *const i16).read_unaligned() as f32 / 32768.0,
            24 => i32::from_le_bytes([0, *p, *p.add(1), *p.add(2)]) as f32 / 2_147_483_648.0,
            _ if self.float => (p as *const f32).read_unaligned(),
            _ => (p as *const i32).read_unaligned() as f32 / 2_147_483_648.0,
        }
    }
    /// Il fotogramma in `p`, sinistra e destra: il centro va a tutt'e due, i bassi a nessuno, gli altri al loro lato.
    unsafe fn pair(&self, p: *const u8) -> [f32; 2] {
        let l = self.one(p, 0);
        if self.ch == 1 { return [l, l]; }
        let mut o = [l, self.one(p, 1)];
        for c in (2..self.ch).filter(|&c| c != 3 || self.ch < 5) {
            let v = self.one(p, c) * 0.7;
            if c != 2 || self.ch < 5 { o[(c & 1) as usize] += v } else { o = [o[0] + v, o[1] + v] }
        }
        o
    }
}

/// Un pezzo da suonare: chi è (`WAVEHDR`), i campioni, quanti fotogrammi, e dove finisce fra i fotogrammi usciti da qui, più uno (0: è ancora da suonare).
pub struct Piece { pub head: usize, pub p: *const u8, pub n: u32, pub end: u64 }

pub struct Voice {
    pub id: usize,
    pub shape: Shape,
    pub on: bool,
    pub gain: [f32; 2],
    /// Una memoria che gira (`DirectSound`), coi fotogrammi che ha e se ricomincia; se no i pezzi in fila.
    pub ring: Option<(*const u8, u32, bool)>,
    pub queue: Vec<Piece>,
    /// Fotogrammi presi (del pezzo davanti, o da sempre), con la parte fra uno e l'altro; i fotogrammi usciti alla partenza.
    pub at: u64,
    pub from: u64,
    /// Eventi da accendere quando si arriva a un fotogramma (`u32::MAX`: quando si ferma), e fin dove si è già guardato.
    pub marks: Vec<(u32, usize)>,
    pub seen: u64,
}

impl Voice {
    /// Suona da dov'è.
    pub fn start(&mut self) {
        if !self.on {
            self.on = true;
            self.start_at(self.at >> 32);
        }
    }
    /// Quello che è già uscito non era da `at`.
    pub fn start_at(&mut self, at: u64) {
        // SAFETY: si arriva qui solo da `with`, uno alla volta.
        (self.from, self.seen) = (unsafe { SENT }, at);
    }
}

static mut VOICES: Vec<Voice> = Vec::new();
static mut RATE: u32 = 48_000;
static mut SENT: u64 = 0;
static mut WAKE: usize = 0;
static mut LAST: usize = 0x5A00;
/// Quanto suono tenere pronto, in millesimi: la scrivania passa ogni 16.
const READY: u32 = 60;

/// Una voce nuova; il suo numero.
pub unsafe fn open(shape: Shape, ring: Option<(*const u8, u32, bool)>) -> usize {
    st(|_| {
        if WAKE == 0 {
            WAKE = CreateEventW(0, 0, 0, 0);
            CloseHandle(CreateThread(0, 1 << 16, pump as *const () as usize, 0, 0, core::ptr::null_mut()));
        }
        LAST += 1;
        VOICES.push(Voice { id: LAST, shape, on: ring.is_none(), gain: [1.0; 2], ring, queue: Vec::new(), at: 0, from: SENT, marks: Vec::new(), seen: 0 });
        LAST
    })
}
/// Dentro la voce `id`, se c'è. In `f` non si chiama il programma.
pub unsafe fn with<T>(id: usize, f: impl FnOnce(&mut Voice) -> T) -> Option<T> {
    st(|_| VOICES.iter_mut().find(|v| v.id == id).map(f))
}
pub unsafe fn close(id: usize) { st(|_| VOICES.retain(|v| v.id != id)) }
/// C'è qualcosa di nuovo da suonare.
pub unsafe fn wake() { SetEvent(WAKE); }
/// Quello già in fila non si sente più, se è solo di `id`.
pub unsafe fn cut(id: usize) {
    if st(|_| !VOICES.iter().any(|v| v.on && v.id != id)) { HaikuSound(core::ptr::null(), 0, RATE, 1); }
}
/// Il fotogramma che si sente adesso e quello che sta per partire, di una voce che gira.
pub unsafe fn cursor(id: usize) -> (u64, u64) {
    // Tutto con la serratura: fra i campioni presi da una voce e quelli dati al sistema il conto è a metà, e il punto che si
    // sente tornerebbe indietro. C'è chi (VLC) allora crede di aver fatto il giro della memoria.
    st(|_| {
        let left = HaikuSound(core::ptr::null(), 0, RATE, 0) as u64;
        VOICES.iter().find(|v| v.id == id).map(|v| (heard(v, left), v.at >> 32))
    }).unwrap_or_default()
}
unsafe fn heard(v: &Voice, left: u64) -> u64 {
    let late = if v.on { left.min(SENT - v.from) } else { 0 };
    v.at.saturating_sub(late * step(v)) >> 32
}
unsafe fn step(v: &Voice) -> u64 { ((v.shape.rate as u64) << 32) / RATE as u64 }

/// I fotogrammi di `v` sopra quelli in `o`; quanti ne aveva.
unsafe fn add(v: &mut Voice, o: &mut [[f32; 2]]) -> usize {
    let (step, size, all) = (step(v), v.shape.frame() as usize, o.len());
    for (k, o) in o.iter_mut().enumerate() {
        let (i, part) = (v.at >> 32, (v.at & 0xFFFF_FFFF) as f32 / 4_294_967_296.0);
        let (p, q) = if let Some((p, n, again)) = v.ring {
            if i >= n as u64 && !again {
                v.on = false;
                return k;
            }
            (p.add((i % n as u64) as usize * size), p.add(((i + 1) % n as u64) as usize * size))
        } else {
            let mut w = v.queue.iter().filter(|x| x.end == 0);
            let Some(x) = w.next() else { return k };
            let p = x.p.add(i as usize * size);
            (p, if i + 1 < x.n as u64 { p.add(size) } else { w.next().map_or(p, |x| x.p) })
        };
        let mut s = v.shape.pair(p);
        if part > 0.0 {
            let t = v.shape.pair(q);
            s = [s[0] + (t[0] - s[0]) * part, s[1] + (t[1] - s[1]) * part];
        }
        *o = [o[0] + s[0] * v.gain[0], o[1] + s[1] * v.gain[1]];
        v.at += step;
        if v.ring.is_none() {
            while let Some(x) = v.queue.iter_mut().find(|x| x.end == 0).filter(|x| v.at >> 32 >= x.n as u64) {
                v.at -= (x.n as u64) << 32;
                x.end = SENT + k as u64 + 2;
            }
        }
    }
    all
}

/// Un giro: prepara il suono che manca e avvisa di quello finito. Vero se c'è da tornare presto.
unsafe fn turn() -> bool {
    let (mut done, mut events): (Vec<(usize, usize)>, Vec<usize>) = Default::default();
    let busy = st(|_| {
        let left = HaikuSound(core::ptr::null(), 0, RATE, 0) as u64;
        let play = |v: &&mut Voice| v.on && (v.ring.is_some() || v.queue.iter().any(|x| x.end == 0));
        // Da solo suona com'è.
        let mut solo = VOICES.iter_mut().filter(play);
        if let (Some(v), None, 0) = (solo.next(), solo.next(), left) { RATE = v.shape.rate; }
        let want = (RATE * READY / 1000) as u64;
        if left < want && VOICES.iter_mut().any(|v| play(&v)) {
            let mut o = alloc::vec![[0f32; 2]; (want - left) as usize];
            let n = VOICES.iter_mut().filter(play).map(|v| add(v, &mut o)).max().unwrap_or(0);
            let out: Vec<i32> = o[..n].iter().flatten().map(|v| (*v * 2_147_483_648.0) as i32).collect();
            HaikuSound(out.as_ptr(), n, RATE, 0);
            SENT += n as u64;
        }
        let gone = SENT.saturating_sub(left);
        for v in VOICES.iter_mut() {
            while v.queue.first().is_some_and(|x| x.end != 0 && x.end - 1 <= gone) {
                done.push((v.id, v.queue.remove(0).head));
            }
            if let (Some((_, n, _)), false) = (v.ring, v.marks.is_empty()) {
                let (a, b) = (v.seen, heard(v, left));
                let n = n as u64;
                let hit = |m: u64| a != u64::MAX && if m == u32::MAX as u64 { !v.on } else { a + (m + n - a % n) % n < b };
                events.extend(v.marks.iter().filter(|m| hit(m.0 as u64)).map(|m| m.1));
                v.seen = if v.on { b } else { u64::MAX };
            }
        }
        VOICES.iter_mut().any(|v| play(&v) || !v.queue.is_empty())
    });
    events.into_iter().for_each(|e| { SetEvent(e); });
    done.into_iter().for_each(|d| wave::done(d.0, d.1));
    busy
}
unsafe extern "system" fn pump(_: usize) -> u32 {
    loop {
        if turn() { Sleep(5) } else { WaitForSingleObject(WAKE, u32::MAX); }
    }
}
