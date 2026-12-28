//! Cuffie e casse Bluetooth: una scheda come le altre, con un'uscita e, per chi ce l'ha, un microfono. Il passo della
//! musica (A2DP) lo dà l'orologio del computer e la cuffia ci si adegua. Nel giro del motore i campioni diventano SBC, o
//! AAC un pezzetto per giro, e poi pacchetti già pronti per il controller, in un tubo: chi li manda (`x86/kernel/src/btusb.rs`) non ne sa niente,
//! e un ciclo principale fermo non ferma il suono.
//!
//! Quando qualcuno apre il microfono la cuffia passa alla voce (HFP), nei due sensi e un canale solo: chi suona e chi
//! ascolta non se ne accorgono, le porte restano come sono e `Talk` fa il cambio. Lì il passo lo dà la radio: per ogni
//! pezzo che arriva ne parte uno uguale (o di più, se chi manda sta per restare senza), e l'orologio dell'uscita la
//! insegue piano.
use alloc::{boxed::Box, string::String, sync::Arc, vec};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::*};

use crate::fmt::Fmt;
use crate::hal::{rates, Card, Config, Error, Kind, Port};
use crate::pipe::Pipe;
use crate::rate::Rate;
use crate::sbc::{Conf, Ear, Sbc, VOICE_BYTES, VOICE_FRAMES};
use prisma::audio::aac::enc::{AacEncoder, DELAY};

/// Fotogrammi nell'anello, o poco meno se i blocchi non ci stanno pari: 170-190 ms.
const RING: usize = 8192;
/// Un messaggio non più lungo di così sta in una trasmissione sola, a due e a tre bit per volta (2-DH5, 3-DH5).
const AIR: usize = 675;
const AIR3: usize = 1017;
/// Davanti alla musica: L2CAP e RTP. In SBC anche quanti blocchi sono.
const HEAD: usize = 4 + 12;
/// Quanto si aspetta che la cuffia si svegli, prima di andare avanti senza.
const WAKE_US: u64 = 3_000_000;

/// Quanto il motore sta avanti: in tanto ritardo non si nota, e un giro lento non lascia segno.
const LEAD_US: u32 = 20_000;

/// Il microfono: sempre a 16 kHz, un quarto di secondo di anello.
const MIC: u32 = 16_000;
const MIC_RING: usize = 4096;
/// Un pezzo di voce a 16 kHz sul filo: due byte di segno, il blocco, uno di riempimento (HFP 1.8, §5.7.2).
const H2: usize = 60;
/// Un pezzo a 8 kHz: 3 ms di campioni a 16 bit.
const PCM: usize = 48;
/// Quanto ne parte prima di averne ricevuto, quanto al più può aspettare nel tubo, e quanti campioni restano pronti
/// dopo ogni pezzo: coprono i giri lenti.
const AHEAD_MS: usize = 15;
const MOST_MS: usize = 40;
const SPARE_MS: usize = 12;
/// La radio tace da tanto: il tempo del microfono va avanti da solo.
const STALL_US: u64 = 100_000;
/// Quanto passa fra i nostri campioni e l'orecchio, o la bocca: filtri, pezzi e aria.
const TALK_OUT_US: u32 = 45_000;
const TALK_IN_US: u32 = 30_000;

/// Ciò che la scheda e chi tiene il collegamento si dicono.
pub struct Air {
    /// Pacchetti ACL uno dietro l'altro: l'intestazione dice quanto è lungo ognuno.
    pub pipe: Arc<Pipe>,
    /// Qualcuno suona: la cuffia va svegliata.
    pub want: AtomicBool,
    /// La cuffia è sveglia e ascolta.
    pub live: AtomicBool,
    /// Se n'è andata.
    pub gone: AtomicBool,
    /// Il volume lo fa lei.
    pub loud: AtomicBool,
    /// Quanto passa fra un pacchetto e il suo suono, in µs: lo dice lei, o si suppone.
    pub late: AtomicU32,
    /// Ha un microfono; qualcuno lo ascolta; e il collegamento della voce: 0 non c'è, 1 a 8 kHz, 2 a 16.
    pub mic: AtomicBool,
    pub ear: AtomicBool,
    pub voice: AtomicU8,
    /// La voce com'è nell'aria: arrivata, e da mandare; e se chi manda sta per restare senza.
    pub heard: Arc<Pipe>,
    pub said: Arc<Pipe>,
    pub dry: AtomicBool,
}

impl Air {
    pub fn new() -> Arc<Air> {
        let no = || AtomicBool::new(false);
        Arc::new(Air { pipe: Pipe::new(8192), want: no(), live: no(), gone: no(), loud: no(), late: AtomicU32::new(150_000), mic: no(), ear: no(), voice: AtomicU8::new(0), heard: Pipe::new(2048), said: Pipe::new(2048), dry: no() })
    }
}

/// Dove vanno i messaggi: collegamento, canale, il più lungo che la cuffia prende e il pacchetto più lungo del
/// controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Path {
    pub handle: u16,
    pub cid: u16,
    pub mtu: usize,
    pub acl: usize,
}

/// Chi comprime la musica, come vuole la cuffia.
pub enum Music {
    Sbc(Sbc),
    /// Con l'inizio di ogni messaggio, che dice com'è fatto il suono.
    Aac(Box<AacEncoder>, u64),
}

impl Music {
    pub fn sbc(c: Conf) -> Music {
        Music::Sbc(Sbc::new(c))
    }

    /// Dai sei byte di A2DP (`haiku_bt::classic::Codec::Aac`): 44,1 o 48 kHz, uno o due canali. In media un blocco sta
    /// in una trasmissione; un colpo secco può prendersi più posto.
    pub fn aac(b: [u8; 6], mtu: usize) -> Option<Music> {
        let (rate, ch) = (if b[1] & 1 != 0 { 44_100 } else { 48_000 }, if b[2] & 4 != 0 { 2 } else { 1 });
        // Intorno al blocco: RTP, inizio, e un byte ogni 255 per dire quanto è lungo.
        let room = |most: usize| (mtu.min(most).max(64) - 12 - 7) * 255 / 256;
        let bits = u32::from_be_bytes([0, b[3] & 0x7F, b[4], b[5]]).min((room(AIR) * 8) as u32 * (rate / 100) / 1024 * 100);
        let mut e = AacEncoder::new(rate, ch, bits / 1000).ok()?;
        e.at_most(room(AIR3));
        let asc = &e.track().codec_private;
        // LATM (ISO 14496-3, §1.7.3) da 45 bit: un programma, uno strato, il suono, lunghezza detta ogni volta.
        let head = 1 << 42 | (u16::from_be_bytes([asc[0], asc[1]]) as u64) << 13 | 0xFF << 2;
        Some(Music::Aac(Box::new(e), head))
    }

    fn rate(&self) -> u32 {
        match self {
            Music::Sbc(s) => s.conf().rate,
            Music::Aac(e, _) => e.rate(),
        }
    }
    fn ch(&self) -> usize {
        match self {
            Music::Sbc(s) => s.conf().ch(),
            Music::Aac(e, _) => e.channels(),
        }
    }
    /// Fotogrammi per blocco.
    fn frames(&self) -> usize {
        match self {
            Music::Sbc(s) => s.conf().frames(),
            Music::Aac(..) => 1024,
        }
    }
}

/// Un blocco AAC in LATM: tutto è spostato di cinque bit. Quanto è lungo.
fn latm(head: u64, data: &[u8], to: &mut [u8]) -> usize {
    to[..5].copy_from_slice(&(head >> 5).to_be_bytes()[3..]);
    let (mut left, mut n) = ((head & 31) as u8, 5);
    let long = core::iter::repeat_n(255, data.len() / 255).chain([(data.len() % 255) as u8]);
    for b in long.chain(data.iter().copied()).chain([0]) {
        to[n] = left << 3 | b >> 5;
        (left, n) = (b & 31, n + 1);
    }
    n
}

/// La voce nei due sensi, finché il collegamento c'è.
struct Talk {
    wide: bool,
    /// Dalla musica alla voce (16 kHz, 8 kHz), e dagli 8 kHz al microfono.
    down: [Rate; 2],
    up: Rate,
    /// Campioni pronti da mandare, e quanti sono.
    line: Box<[i32]>,
    have: usize,
    enc: Sbc,
    ear: Ear,
    /// Ciò che è arrivato e non è ancora un pezzo.
    part: [u8; H2],
    n: usize,
    seq: u8,
    /// Byte da mandare: tanti quanti ne arrivano. Sotto zero, partiti in anticipo.
    owed: i32,
}

/// Un tratto alla frequenza nuova, a volume pieno: quanti campioni.
fn pass(r: &mut Rate, from: &[i32], to: &mut [i32]) -> usize {
    if r.copies() {
        to[..from.len()].copy_from_slice(from);
        return from.len();
    }
    let n = r.feed(from, to);
    to[..n].iter_mut().for_each(|v| *v = v.saturating_mul(2));
    n
}

impl Talk {
    fn new(rate: u32) -> Option<Talk> {
        Some(Talk {
            wide: false,
            down: [Rate::new(1, rate, MIC)?, Rate::new(1, rate, MIC / 2)?],
            up: Rate::new(1, MIC / 2, MIC)?,
            line: vec![0; 2048].into(),
            have: 0,
            enc: Sbc::new(Conf::VOICE),
            ear: Ear::default(),
            part: [0; H2],
            n: 0,
            seq: 0,
            owed: 0,
        })
    }

    /// Campioni della voce, e byte sul filo, per ms.
    fn rate(&self) -> usize {
        if self.wide { 16 } else { 8 }
    }
    fn wire(&self) -> usize {
        if self.wide { 8 } else { 16 }
    }

    fn begin(&mut self, wide: bool) {
        self.wide = wide;
        self.down.iter_mut().for_each(Rate::clear);
        self.up.clear();
        self.line.fill(0);
        (self.enc, self.ear) = (Sbc::new(Conf::VOICE), Ear::default());
        (self.n, self.seq, self.owed, self.have) = (0, 0, (AHEAD_MS * self.wire()) as i32, (AHEAD_MS + SPARE_MS) * self.rate());
    }

    /// Suono da mandare: due canali o uno, alla frequenza della musica.
    fn say(&mut self, pcm: &mut [i32], ch: usize) {
        let n = pcm.len() / ch;
        if ch == 2 {
            (0..n).for_each(|i| pcm[i] = pcm[2 * i] / 2 + pcm[2 * i + 1] / 2);
        }
        // Più di così ce n'è solo se la radio si è fermata: il vecchio si butta.
        let most = (self.line.len() - 2 * n).min(SPARE_MS * self.rate() * 5);
        if self.have > most {
            self.drop(self.have - SPARE_MS * self.rate());
        }
        self.have += pass(&mut self.down[!self.wide as usize], &pcm[..n], &mut self.line[self.have..]);
    }

    fn drop(&mut self, n: usize) {
        let n = n.min(self.have);
        self.line.copy_within(n..self.have, 0);
        self.have -= n;
    }

    /// Ciò che è dovuto alla radio. Dice di quanto la scorta è lontana dal giusto, se ha mandato qualcosa. `dry`: chi
    /// manda sta per restare senza, e un pezzo parte prima; quelli dopo lo ripagano.
    fn send(&mut self, to: &Pipe, mut dry: bool) -> Option<i64> {
        let (unit, frames) = if self.wide { (H2, VOICE_FRAMES) } else { (PCM, PCM / 2) };
        let (mut sent, most) = (false, MOST_MS * self.wire());
        while (self.owed >= unit as i32 || dry) && to.len() + unit <= most {
            dry = false;
            self.owed = (self.owed - unit as i32).max(-((STALL_US / 1000) as i32 * self.wire() as i32));
            // Chi non suona manda silenzio.
            let end = self.have.max(frames);
            self.line[self.have..end].fill(0);
            let mut b = [0; H2];
            if self.wide {
                b[..2].copy_from_slice(&[1, [0x08, 0x38, 0xC8, 0xF8][self.seq as usize]]);
                self.seq = (self.seq + 1) % 4;
                self.enc.frame(&self.line[..frames], &mut b[2..][..VOICE_BYTES]);
            } else {
                self.line[..frames].iter().zip(b.chunks_exact_mut(2)).for_each(|(v, b)| b.copy_from_slice(&((v.saturating_add(1 << 15) >> 16) as i16).to_le_bytes()));
            }
            to.write(&b[..unit]);
            self.have = end;
            self.drop(frames);
            sent = true;
        }
        // Ciò che non ci sta si scorda.
        self.owed = self.owed.min(unit as i32);
        sent.then_some(self.have as i64 - (SPARE_MS * self.rate()) as i64)
    }

    /// Un tratto di voce arrivato: `put` riceve i campioni a 16 kHz.
    fn hear(&mut self, from: &Pipe, mut put: impl FnMut(&[i32])) {
        let mut out = [0; VOICE_FRAMES];
        while !from.is_empty() {
            let want = if self.wide { H2 } else { PCM };
            let k = from.read(&mut self.part[self.n..want]);
            (self.n, self.owed) = (self.n + k, self.owed + k as i32);
            if self.n < want {
                return;
            }
            self.n = 0;
            if !self.wide {
                let pcm: [i32; PCM / 2] = core::array::from_fn(|i| (i16::from_le_bytes([self.part[2 * i], self.part[2 * i + 1]]) as i32) << 16);
                let n = pass(&mut self.up, &pcm, &mut out);
                put(&out[..n]);
                continue;
            }
            // Un pezzo comincia col suo segno. Chi lo perde lo cerca, e intanto copre.
            let starts = |b: &[u8]| b[0] == 1 && b.get(1).is_none_or(|x| x & 15 == 8) && b.get(2).is_none_or(|x| *x == 0xAD);
            let at = (0..want).find(|&i| starts(&self.part[i..want])).unwrap_or(want);
            self.ear.frame(if at == 0 { &self.part[2..] } else { &[] }, &mut out);
            if at > 0 {
                self.part.copy_within(at..want, 0);
                self.n = want - at;
            }
            put(&out);
        }
    }
}

pub struct Blue {
    name: String,
    port: [Port; 2],
    air: Arc<Air>,
    path: Path,
    music: Music,
    /// L'orologio, in µs, e chi manda ciò che è nel tubo: si chiama a ogni giro, anche quando nessun altro può.
    now: Box<dyn Fn() -> u64 + Send>,
    kick: fn(),
    ring: Box<[u8]>,
    pcm: Box<[i32]>,
    msg: Box<[u8]>,
    /// Blocchi per messaggio, e quanti ce ne sono già. In AAC è uno, e si dice se è da finire.
    per: usize,
    k: usize,
    opened: u64,
    /// L'orologio dell'uscita: l'ultima volta che si è guardato, e i fotogrammi passati (in milionesimi). Corre dal
    /// risveglio della cuffia, così l'inizio del suono non si perde.
    last: Option<u64>,
    past: u64,
    /// Fotogrammi già presi.
    done: u64,
    seq: u16,
    talk: Option<Box<Talk>>,
    /// Il collegamento della voce dell'ultimo giro, e di quanto si corre per stargli dietro (milionesimi).
    voice: u8,
    lean: i64,
    /// Il microfono: anello, fotogrammi passati, e fin quando.
    mic: Box<[u8]>,
    took: u64,
    until: u64,
}

impl Blue {
    pub fn new(name: String, music: Music, path: Path, air: Arc<Air>, now: Box<dyn Fn() -> u64 + Send>, kick: fn()) -> Blue {
        let (rate, ch, frames) = (music.rate(), music.ch(), music.frames());
        let (per, msg) = match &music {
            Music::Sbc(s) => {
                let per = ((path.mtu.min(AIR) + 4).saturating_sub(HEAD + 1) / s.conf().bytes()).clamp(1, 15);
                (per, HEAD + 1 + per * s.conf().bytes())
            }
            Music::Aac(..) => (1, 4 + AIR3),
        };
        let out = Port { input: false, kind: Kind::Bluetooth, ch: 1 << (ch - 1), loose: false, rates: rates(&[rate]), fmts: Fmt::S32.bit(), plugged: true, fifo: (LEAD_US as u64 * rate as u64 / 1_000_000) as u16 };
        let input = Port { input: true, ch: 1, rates: rates(&[MIC]), plugged: false, fifo: 0, ..out };
        Blue {
            name,
            port: [out, input],
            air,
            path,
            music,
            now,
            kick,
            ring: vec![0; RING / frames * frames * ch * 4].into(),
            pcm: vec![0; frames * ch].into(),
            msg: vec![0; msg].into(),
            per,
            k: 0,
            opened: 0,
            last: None,
            past: 0,
            done: 0,
            seq: 0,
            talk: None,
            voice: 0,
            lean: 0,
            mic: vec![0; MIC_RING * 4].into(),
            took: 0,
            until: 0,
        }
    }

    /// Il microfono: `pcm` nell'anello, se qualcuno lo ascolta.
    fn put(ring: &mut [u8], took: &mut u64, pcm: &[i32]) {
        for v in pcm {
            let at = (*took as usize % MIC_RING) * 4;
            ring[at..at + 4].copy_from_slice(&v.to_le_bytes());
            *took += 1;
        }
    }

    /// Un giro della voce, se c'è: ciò che è arrivato, e altrettanto che parte.
    fn speak(&mut self, now: u64) {
        let (voice, ear) = (self.air.voice.load(Acquire), self.air.ear.load(Relaxed));
        if let Some(t) = &mut self.talk {
            if voice != self.voice {
                // Comincia, o finisce: ciò che è rimasto nel tubo è di prima.
                (self.voice, self.lean, self.k) = (voice, 0, 0);
                self.air.heard.clear();
                t.begin(voice == 2);
            }
            if voice != 0 {
                let (mic, took, until) = (&mut self.mic, &mut self.took, &mut self.until);
                t.hear(&self.air.heard, |pcm| {
                    if ear {
                        Self::put(mic, took, pcm);
                    }
                    *until = now;
                });
                if let Some(off) = t.send(&self.air.said, self.air.dry.swap(false, Relaxed)) {
                    // Scorta bassa: l'uscita corre un po', fino a un centesimo.
                    self.lean = (-off * if t.wide { 50 } else { 100 }).clamp(-10_000, 10_000);
                }
            }
        }
        // Prima della voce, e quando la radio tace, chi registra riceve silenzio: il suo tempo non si ferma.
        if ear && (self.voice == 0 || now - self.until > STALL_US) {
            let n = (now - self.until) * MIC as u64 / 1_000_000;
            (0..n.min(MIC_RING as u64)).for_each(|_| Self::put(&mut self.mic, &mut self.took, &[0]));
            self.until += n * 1_000_000 / MIC as u64;
        }
    }

    /// `n` fotogrammi da `done` in poi; col messaggio pieno, via.
    fn block(&mut self, n: usize) {
        let ch = self.music.ch();
        let (pcm, at) = (&mut self.pcm[..n * ch], self.done as usize * ch * 4 % self.ring.len());
        Fmt::S32.read(&self.ring[at..at + pcm.len() * 4], pcm);
        if let Some(t) = self.talk.as_mut().filter(|_| self.voice != 0) {
            return t.say(pcm, ch);
        }
        // Di solito il blocco di prima è finito da un pezzo.
        while self.k != 0 && matches!(self.music, Music::Aac(..)) {
            self.work();
        }
        if self.k == 0 {
            let m = &mut self.msg;
            m[2..4].copy_from_slice(&self.path.cid.to_le_bytes());
            // In AAC il segno dice che il messaggio è intero (RFC 6416, §5.1).
            m[4..6].copy_from_slice(&[0x80, if matches!(self.music, Music::Aac(..)) { 0x80 | 96 } else { 96 }]);
            m[6..8].copy_from_slice(&self.seq.to_be_bytes());
            m[8..12].copy_from_slice(&(self.done as u32).to_be_bytes());
            m[12..16].copy_from_slice(&1u32.to_be_bytes());
            m[16] = self.per as u8;
            self.seq = self.seq.wrapping_add(1);
        }
        match &mut self.music {
            Music::Sbc(s) => {
                s.frame(&self.pcm, &mut self.msg[HEAD + 1 + self.k * s.conf().bytes()..]);
                self.k = (self.k + 1) % self.per;
                if self.k == 0 {
                    self.send(self.msg.len());
                }
            }
            Music::Aac(e, _) => {
                e.push(&self.pcm);
                self.k = 1;
            }
        }
    }

    /// Un pezzetto di un blocco AAC, se ce n'è uno da finire; alla fine parte.
    fn work(&mut self) {
        if let Music::Aac(e, head) = &mut self.music {
            if self.k != 0 && e.step() {
                self.k = 0;
                let n = latm(*head, e.data(), &mut self.msg[HEAD..]);
                self.send(HEAD + n);
            }
        }
    }

    /// Il messaggio, lungo `n`, nel tubo. Senza posto si butta: meglio un buco che un ritardo che cresce.
    fn send(&mut self, n: usize) {
        self.msg[..2].copy_from_slice(&(n as u16 - 4).to_le_bytes());
        let (m, p) = (&self.msg[..n], &self.air.pipe);
        if p.room() < n + 4 * n.div_ceil(self.path.acl) {
            return;
        }
        for (i, x) in m.chunks(self.path.acl).enumerate() {
            p.write(&(self.path.handle | if i == 0 { 2 } else { 1 } << 12).to_le_bytes());
            p.write(&(x.len() as u16).to_le_bytes());
            p.write(x);
        }
    }
}

impl Card for Blue {
    fn name(&self) -> &str {
        &self.name
    }
    fn ports(&self) -> &[Port] {
        &self.port
    }
    fn open(&mut self, p: usize, _: Config) -> Result<(), Error> {
        let now = (self.now)();
        if p == 1 {
            self.mic.fill(0);
            (self.took, self.until) = (0, now);
            self.air.ear.store(true, Release);
        } else {
            self.ring.fill(0);
            (self.opened, self.last, self.past, self.done, self.k) = (now, None, 0, 0, 0);
            self.air.want.store(true, Release);
        }
        Ok(())
    }
    fn close(&mut self, p: usize) {
        if p == 1 { &self.air.ear } else { &self.air.want }.store(false, Release);
    }
    fn ring(&mut self, p: usize) -> &mut [u8] {
        if p == 1 { &mut self.mic } else { &mut self.ring }
    }
    fn pos(&mut self, p: usize) -> Result<u64, Error> {
        let (now, live, rate) = ((self.now)(), self.air.live.load(Acquire), self.music.rate());
        if p == 1 {
            self.speak(now);
            (self.kick)();
            return Ok(self.took);
        }
        let awake = live || self.air.voice.load(Acquire) != 0;
        if self.last.is_none() && !awake && now - self.opened <= WAKE_US {
            return Ok(0);
        }
        let last = self.last.replace(now).unwrap_or(now);
        self.past += (now - last) * (rate as u64 * (1_000_000 + self.lean) as u64 / 1_000_000);
        let at = self.past / 1_000_000;
        // La voce va a pezzi corti; un blocco di musica comincia sempre a un suo multiplo.
        let frames = self.music.frames();
        let n = if self.voice != 0 { frames.min(128) } else { frames } as u64;
        self.done = self.done.next_multiple_of(n);
        // Rimasto indietro di mezzo anello: quei fotogrammi non ci sono più.
        if at.saturating_sub(self.done) > RING as u64 / 2 {
            self.done = at / n * n;
        }
        self.work();
        while self.done + n <= at {
            if live || self.voice != 0 {
                self.block(n as usize);
            }
            self.done += n;
        }
        self.speak(now);
        (self.kick)();
        Ok(at)
    }
    fn after(&self, p: usize) -> u32 {
        match (p, self.voice) {
            (1, _) => TALK_IN_US,
            // Il motore conta due volte l'anticipo: come suo, e come già preso da qui.
            (_, 0) => {
                // L'AAC guarda avanti, e ci mette qualche giro.
                let (own, work) = if matches!(self.music, Music::Aac(..)) { (DELAY, 10_000) } else { (0, 0) };
                (self.air.late.load(Relaxed) + work + (self.per * self.music.frames() + own) as u32 * 1000 / (self.music.rate() / 1000)).saturating_sub(LEAD_US)
            }
            _ => TALK_OUT_US - LEAD_US,
        }
    }
    fn own_volume(&self, _: usize) -> bool {
        self.air.loud.load(Relaxed)
    }
    fn alive(&self) -> bool {
        !self.air.gone.load(Acquire)
    }
    fn poll(&mut self) -> bool {
        let mic = self.air.mic.load(Acquire);
        if mic && self.talk.is_none() {
            self.talk = Talk::new(self.music.rate()).map(Box::new);
        }
        let was = core::mem::replace(&mut self.port[1].plugged, mic && self.talk.is_some());
        was != self.port[1].plugged
    }
}
