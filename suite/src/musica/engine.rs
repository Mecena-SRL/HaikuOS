//! Motore di ascolto di Musica: due «piatti» (il brano e il successivo già aperto) per
//! dissolvenza incrociata e passaggi senza pause, velocità senza cambio d'intonazione
//! (WSOLA), equalizzatore a 10 bande, guadagno Sound Check, oscilloscopio per il
//! visualizzatore. Le sorgenti sono i flussi di prisma (MP3 e Vorbis a pezzi), l'audio
//! dentro i video (PCM, MP3, FLAC, Vorbis) o un brano di esempio sintetizzato.
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use prisma::audio::dsp::{Effect, GraphicEq, Loudness, Stretch};
use prisma::audio::math::{cos, db, sin, sqrt};
use prisma::audio::mix::Mixer;
use prisma::audio::resample::{Quality, Resampler};
use prisma::audio::Stream;
use prisma::container::{self as c, Codec};
use prisma::Pcm;

/// Sorgente di un brano.
pub enum Src {
    Stream(Stream<Vec<u8>>),
    /// Brano di esempio e la sua durata in fotogrammi.
    Synth(Box<Mixer>, u64),
}

impl Src {
    /// File audio, o la traccia audio di un video.
    pub fn open(b: Vec<u8>) -> Option<Src> {
        if prisma::audio::sniff(&b).is_some() {
            return Stream::open(b).ok().map(Src::Stream);
        }
        video_audio(&b).and_then(|b| Stream::open(b).ok()).or_else(|| video_pcm(&b).map(Stream::pcm))
            // AAC e gli altri codec a pacchetti del registro di sistema (prisma::codec)
            .or_else(|| Stream::from_container(&b).ok())
            .map(Src::Stream)
    }

    pub fn rate(&self) -> u32 {
        match self {
            Src::Stream(s) => s.rate.max(1),
            Src::Synth(m, _) => m.rate(),
        }
    }
    pub fn frames(&self) -> u64 {
        match self {
            Src::Stream(s) => s.frames,
            Src::Synth(_, n) => *n,
        }
    }
}

/// Traccia audio di un contenitore riscritta come file che `Stream` sa leggere
/// (MP3/MP2 così com'è, FLAC con l'intestazione, Vorbis in Ogg).
fn video_audio(b: &[u8]) -> Option<Vec<u8>> {
    let d = c::demux(b).ok()?;
    let t = d.tracks.iter().find(|t| !t.video)?;
    let pk: Vec<c::Packet> = d.packets.iter().filter(|p| p.track == t.id).cloned().collect();
    let cat = |head: &[u8]| pk.iter().fold(head.to_vec(), |mut v, p| (v.extend_from_slice(&p.data), v).1);
    match t.codec {
        Codec::Mp3 | Codec::Mp2 => Some(cat(&[])),
        Codec::Flac if t.codec_private.starts_with(b"fLaC") => Some(cat(&t.codec_private)),
        Codec::Flac => Some(cat(&[b"fLaC".as_slice(), &t.codec_private].concat())),
        Codec::Vorbis => c::mux_ogg(core::slice::from_ref(t), &pk, &Default::default()).ok(),
        _ => None,
    }
}

/// PCM grezzo di un contenitore (WAV dentro AVI/MOV/MKV): 8, 16, 24 bit o float.
pub fn video_pcm(b: &[u8]) -> Option<Pcm> {
    let d = c::demux(b).ok()?;
    let t = d.tracks.iter().find(|t| !t.video && matches!(t.codec, Codec::Pcm | Codec::PcmBe | Codec::PcmF32))?;
    let raw: Vec<u8> = d.packets.iter().filter(|p| p.track == t.id).flat_map(|p| p.data.iter().copied()).collect();
    let n = (t.bits.max(8) / 8) as usize;
    let data = match t.codec {
        Codec::PcmF32 => raw.chunks_exact(4).map(|s| (f32::from_le_bytes([s[0], s[1], s[2], s[3]]).clamp(-1.0, 1.0) * 32767.0) as i16).collect(),
        _ if n == 1 => raw.iter().map(|&x| (x as i16 - 128) << 8).collect(),
        Codec::PcmBe => raw.chunks_exact(n).map(|s| i16::from_be_bytes([s[0], s[1]])).collect(),
        _ => raw.chunks_exact(n).map(|s| i16::from_le_bytes([s[n - 2], s[n - 1]])).collect(),
    };
    Some(Pcm { rate: t.rate, channels: t.channels.max(1), data })
}

/// Un brano aperto, reso stereo f32 alla frequenza dell'uscita.
struct Deck<K> {
    key: K,
    src: Src,
    rs: Option<Resampler>,
    /// Coppie L,R pronte.
    buf: Vec<f32>,
    /// Fotogrammi (frequenza d'uscita) già dati e totali.
    pos: u64,
    total: u64,
    end: bool,
    gain: f32,
    rate: u32,
}

impl<K> Deck<K> {
    fn new(key: K, src: Src, rate: u32, gain: f32) -> Deck<K> {
        let from = src.rate();
        let rs = (from != rate).then(|| Resampler::new(2, from, rate, Quality::Fast).ok()).flatten();
        let total = src.frames() * rate as u64 / from as u64;
        Deck { key, src, rs, buf: Vec::new(), pos: 0, total, end: false, gain, rate }
    }

    /// Decodifica un altro pezzo; falso a fine brano.
    fn refill(&mut self) -> bool {
        if self.end {
            return false;
        }
        let from = self.src.rate() as usize;
        let mut st: Vec<f32> = Vec::new();
        match &mut self.src {
            Src::Stream(s) => {
                let ch = s.channels.max(1) as usize;
                match s.next_frame() {
                    Some(x) => {
                        // 5.1 (L R C LFE Ls Rs) → stereo: L + 0,707·(C + Ls), senza LFE
                        let k = |f: &[i16], i: usize| f[i] as f32 / 32768.0;
                        for f in x.chunks_exact(ch) {
                            let (c, sl, sr) = if ch >= 6 { (k(f, 2), k(f, 4), k(f, 5)) } else { (0.0, 0.0, 0.0) };
                            st.push(k(f, 0) + 0.707 * (c + sl));
                            st.push(k(f, 1.min(ch - 1)) + 0.707 * (c + sr));
                        }
                    }
                    None => self.end = true,
                }
            }
            Src::Synth(m, n) => {
                let k = n.saturating_sub(m.pos()).min(1024) as usize;
                if k == 0 {
                    self.end = true;
                } else {
                    st = vec![0.0; 2 * k];
                    m.render_f32(&mut st);
                }
            }
        }
        match &mut self.rs {
            None => self.buf.extend_from_slice(&st),
            Some(r) => {
                let mut out = vec![0.0; st.len() * (self.rate as usize + 1) / from + 64];
                let mut i = &st[..];
                loop {
                    let (a, b) = if self.end { (0, r.flush(&mut out)) } else { r.process(i, &mut out) };
                    self.buf.extend_from_slice(&out[..b * 2]);
                    i = &i[a * 2..];
                    if (self.end && b == 0) || (!self.end && i.is_empty()) {
                        break;
                    }
                }
            }
        }
        !self.end || !self.buf.is_empty()
    }

    /// Riempie `l`, `r` (moltiplicando per il guadagno); ritorna i fotogrammi dati.
    fn read(&mut self, l: &mut [f32], r: &mut [f32]) -> usize {
        let n = l.len();
        while self.buf.len() / 2 < n && self.refill() {}
        let k = n.min(self.buf.len() / 2);
        for (i, f) in self.buf.drain(..k * 2).collect::<Vec<f32>>().chunks_exact(2).enumerate() {
            l[i] = f[0] * self.gain;
            r[i] = f[1] * self.gain;
        }
        self.pos += k as u64;
        if k < n {
            self.total = self.pos; // la durata dichiarata era sbagliata: vale quella vera
        }
        k
    }

    fn seek(&mut self, f: u64) {
        let from = self.src.rate() as u64;
        match &mut self.src {
            Src::Stream(s) => s.seek(f * from / self.rate as u64),
            Src::Synth(m, _) => m.seek(f * from / self.rate as u64),
        }
        if let Some(r) = &mut self.rs {
            r.reset();
        }
        (self.buf, self.pos, self.end) = (Vec::new(), f, false);
    }
}

/// Loudness integrata (LUFS) da otto finestre di mezzo secondo sparse nel brano:
/// basta per Sound Check e costa poco anche sugli MP3.
pub fn loudness(src: Src) -> f32 {
    let rate = src.rate();
    let mut d = Deck::new((), src, rate, 1.0);
    let mut m = Loudness::new(rate, 2);
    let total = d.total.max(1);
    let n = (rate / 2) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for k in 0..8u64 {
        d.seek(total * (2 * k + 1) / 16);
        let got = d.read(&mut l, &mut r);
        m.push(&l[..got], &r[..got]);
    }
    m.integrated()
}

/// Guadagno Sound Check (lineare) per portare il brano a -16 LUFS.
pub fn sound_check(lufs: f32) -> f32 {
    if lufs < -70.0 { 1.0 } else { db((-16.0 - lufs).clamp(-12.0, 9.0)) }
}

/// Motore: `K` identifica i brani (un `Id` di desk, un percorso per l'MCP).
pub struct Engine<K> {
    pub rate: u32,
    cur: Option<Deck<K>>,
    next: Option<Deck<K>>,
    /// Dissolvenza in ms (0 = nessuna) e passaggio senza pause.
    pub crossfade: u32,
    pub gapless: bool,
    eq: GraphicEq,
    eq_on: bool,
    pre: f32,
    speed: f32,
    st: Stretch,
    /// Contenuto già prodotto (dopo la velocità), coppie L,R.
    ready: Vec<f32>,
    gap: u64,
    switched: Option<K>,
    ended: bool,
    /// Ultimi campioni in uscita (mono), per il visualizzatore; `scope_w` è la testa.
    pub scope: Vec<f32>,
    scope_w: usize,
}

const SCOPE: usize = 2048;

impl<K: Clone> Engine<K> {
    pub fn new(rate: u32) -> Engine<K> {
        let rate = rate.max(8000);
        Engine {
            rate,
            cur: None,
            next: None,
            crossfade: 0,
            gapless: true,
            eq: GraphicEq::new(rate as f32),
            eq_on: false,
            pre: 1.0,
            speed: 1.0,
            st: Stretch::new(2, rate, 1.0),
            ready: Vec::new(),
            gap: 0,
            switched: None,
            ended: false,
            scope: vec![0.0; SCOPE],
            scope_w: 0,
        }
    }

    /// Suona subito `src` (ferma il brano di prima e scorda il successivo).
    pub fn play(&mut self, key: K, src: Src, gain: f32) {
        self.cur = Some(Deck::new(key, src, self.rate, gain));
        self.next = None;
        self.flush();
        self.ended = false;
    }

    /// Prepara il brano che segue (dissolvenza, senza pause).
    pub fn queue(&mut self, key: K, src: Src, gain: f32) {
        self.next = Some(Deck::new(key, src, self.rate, gain));
    }
    pub fn unqueue(&mut self) {
        self.next = None;
    }
    pub fn stop(&mut self) {
        (self.cur, self.next) = (None, None);
        self.flush();
    }

    pub fn key(&self) -> Option<&K> {
        self.cur.as_ref().map(|d| &d.key)
    }
    pub fn next_key(&self) -> Option<&K> {
        self.next.as_ref().map(|d| &d.key)
    }
    /// Il successivo è diventato il brano corrente (una volta sola).
    pub fn take_switched(&mut self) -> Option<K> {
        self.switched.take()
    }
    /// Finito tutto, senza un successivo.
    pub fn ended(&self) -> bool {
        self.ended
    }

    fn flush(&mut self) {
        self.ready.clear();
        self.st.reset();
        self.eq.reset();
        self.gap = 0;
    }

    pub fn seek(&mut self, ms: u32) {
        let r = self.rate as u64;
        if let Some(d) = &mut self.cur {
            d.seek((ms as u64 * r / 1000).min(d.total.max(1)));
            self.ended = false;
        }
        self.flush();
    }

    /// Posizione del brano corrente in ms (meno quel che è ancora nel motore).
    pub fn pos_ms(&self) -> u32 {
        let Some(d) = &self.cur else { return 0 };
        let back = (self.ready.len() / 2) as f32 * self.speed;
        ((d.pos as f32 - back).max(0.0) as u64 * 1000 / self.rate as u64) as u32
    }
    pub fn dur_ms(&self) -> u32 {
        self.cur.as_ref().map_or(0, |d| (d.total * 1000 / self.rate as u64) as u32)
    }
    /// Ms che mancano alla fine del brano corrente.
    pub fn left_ms(&self) -> u32 {
        self.dur_ms().saturating_sub(self.pos_ms())
    }

    pub fn set_eq(&mut self, on: bool, gains: &[f32; 10], preamp: f32) {
        for (i, g) in gains.iter().enumerate() {
            if self.eq.gains()[i] != *g {
                self.eq.set_gain(i, *g);
            }
        }
        self.eq_on = on;
        self.pre = if on { db(preamp) } else { 1.0 };
    }

    pub fn set_speed(&mut self, s: f32) {
        let s = s.clamp(0.25, 4.0);
        if s != self.speed {
            self.speed = s;
            self.st.set_speed(s);
            self.st.reset();
            self.ready.clear();
        }
    }

    /// Guadagno del brano corrente (Sound Check).
    pub fn set_gain(&mut self, g: f32) {
        if let Some(d) = &mut self.cur {
            d.gain = g;
        }
    }

    /// Contenuto (prima della velocità): mescola i piatti, gestisce dissolvenza e cambi.
    fn content(&mut self, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len();
        let xf = self.crossfade as u64 * self.rate as u64 / 1000;
        let mut k = 0;
        while k < n {
            if self.gap > 0 {
                let m = (self.gap as usize).min(n - k);
                (self.gap, k) = (self.gap - m as u64, k + m);
                continue;
            }
            let Some(cur) = &mut self.cur else { break };
            let left = cur.total.saturating_sub(cur.pos);
            let fading = xf > 0 && self.next.is_some() && left <= xf && cur.total > 2 * xf;
            let can_fade = xf > 0 && self.next.is_some() && cur.total > 2 * xf;
            let want = match () {
                _ if fading => (n - k).min(left.max(1) as usize),
                _ if can_fade => (n - k).min((left - xf) as usize),
                _ => n - k,
            };
            let got = cur.read(&mut l[k..k + want], &mut r[k..k + want]);
            if fading {
                let nx = self.next.as_mut().unwrap();
                let (mut a, mut b) = (vec![0.0; got], vec![0.0; got]);
                let g2 = nx.read(&mut a, &mut b);
                for j in 0..got {
                    let t = (1.0 - (left as f32 - j as f32) / xf as f32).clamp(0.0, 1.0) * core::f32::consts::FRAC_PI_2;
                    let (fo, fi) = (cos(t), sin(t));
                    let (x, y) = if j < g2 { (a[j], b[j]) } else { (0.0, 0.0) };
                    l[k + j] = l[k + j] * fo + x * fi;
                    r[k + j] = r[k + j] * fo + y * fi;
                }
            }
            k += got;
            // durata dichiarata troppo corta: finita la dissolvenza si cambia subito
            if got < want || (got == 0 && cur.end) || (fading && left == 0) {
                // fine del brano: passa al successivo, se c'è
                match self.next.take() {
                    Some(nx) => {
                        self.switched = Some(nx.key.clone());
                        let faded = nx.pos > 0;
                        self.cur = Some(nx);
                        if !self.gapless && !faded {
                            self.gap = self.rate as u64 * 2 / 5;
                        }
                    }
                    None => {
                        self.cur = None;
                        self.ended = true;
                    }
                }
            }
        }
    }

    /// Riempie `out` (coppie L,R i16) con il suono pronto; `vol` 0..=1.
    pub fn render(&mut self, out: &mut [i16], vol: f32) {
        let n = out.len() / 2;
        let block = 512;
        while self.ready.len() / 2 < n {
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            self.content(&mut l, &mut r);
            let mut lr: Vec<f32> = l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect();
            if self.speed == 1.0 {
                self.ready.append(&mut lr);
                continue;
            }
            let mut o = vec![0.0; block * 2 * 5];
            let mut i = &lr[..];
            while !i.is_empty() {
                let (a, b) = self.st.process(i, &mut o);
                self.ready.extend_from_slice(&o[..b * 2]);
                i = &i[a * 2..];
                if a == 0 && b == 0 {
                    break;
                }
            }
        }
        let (mut l, mut r): (Vec<f32>, Vec<f32>) = self.ready.drain(..n * 2).collect::<Vec<f32>>().chunks_exact(2).map(|f| (f[0], f[1])).unzip();
        if self.eq_on {
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x *= self.pre;
            }
            self.eq.process(&mut l, &mut r);
        }
        for i in 0..n {
            let (a, b) = ((l[i] * vol).clamp(-1.0, 1.0), (r[i] * vol).clamp(-1.0, 1.0));
            out[2 * i] = (a * 32767.0) as i16;
            out[2 * i + 1] = (b * 32767.0) as i16;
            self.scope[self.scope_w] = (a + b) * 0.5;
            self.scope_w = (self.scope_w + 1) % SCOPE;
        }
    }

    /// Ultimi `n` campioni in ordine di tempo.
    pub fn wave(&self, n: usize) -> Vec<f32> {
        let n = n.min(SCOPE);
        (0..n).map(|i| self.scope[(self.scope_w + SCOPE - n + i) % SCOPE]).collect()
    }

    /// Energia in `n` bande logaritmiche (50 Hz fino a 12 kHz o quasi Nyquist) dagli ultimi
    /// campioni, 0..=1: tre filtri di Goertzel per banda su 1024 campioni con finestra di Hann.
    pub fn bands(&self, n: usize) -> Vec<f32> {
        use prisma::audio::math::{log10, pow};
        let w = self.wave(1024);
        let len = w.len() as f32;
        let hann: Vec<f32> = w.iter().enumerate().map(|(i, x)| x * (0.5 - 0.5 * cos(core::f32::consts::TAU * i as f32 / len))).collect();
        let top = (self.rate as f32 * 0.45).min(12000.0);
        let probe = |f: f32| {
            let k = 2.0 * cos(core::f32::consts::TAU * f / self.rate as f32);
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for x in &hann {
                (s2, s1) = (s1, x + k * s1 - s2);
            }
            (s1 * s1 + s2 * s2 - k * s1 * s2).max(0.0)
        };
        (0..n)
            .map(|b| {
                let p: f32 = (0..3).map(|j| probe(50.0 * pow(top / 50.0, (b as f32 + (j as f32 + 0.5) / 3.0) / n as f32))).sum::<f32>() / 3.0;
                let a = sqrt(p) / (len / 4.0);
                // da -66 a -12 dB su 0..1
                ((20.0 * log10(a.max(1e-6)) + 66.0) / 54.0).clamp(0.0, 1.0)
            })
            .collect()
    }
}

/// Brano di esempio sintetizzato (per la libreria dimostrativa): tonalità, tempo, accordi e
/// strumenti dipendono dal seme; `style` 0 calmo (piano e archi), 1 pop, 2 elettronico.
pub fn demo(seed: u32, secs: u32, style: u8, rate: u32) -> Src {
    use prisma::audio::dsp::Limiter;
    use prisma::audio::synth::*;
    let mut rng = prisma::audio::math::Rng(seed.wrapping_mul(2654435761) | 1);
    let bpm = [72u64, 104, 122][style as usize % 3] + (rng.bits() % 12) as u64;
    let beat = rate as u64 * 60 / bpm;
    let root = 45 + (rng.bits() % 7) as u8;
    let progs: [[u8; 4]; 4] = [[0, 5, 3, 4], [0, 3, 4, 4], [5, 3, 0, 4], [0, 4, 5, 3]];
    let prog = progs[(rng.bits() % 4) as usize];
    let scale = [0u8, 2, 4, 5, 7, 9, 11];
    let chord = |d: u8| -> [u8; 3] { [0, 2, 4].map(|k| root + 12 + scale[((d + k) % 7) as usize] + 12 * ((d + k) / 7)) };
    let bars = (secs as u64 * rate as u64 / (4 * beat)).max(1);
    let n = |p: u8, at: u64, len: u64, vel: u8| Note { pitch: p, vel, start: at, len };
    let (mut keys, mut bass, mut lead, mut drums) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for bar in 0..bars {
        let c = chord(prog[(bar % 4) as usize]);
        let t0 = bar * 4 * beat;
        // intro e finale più leggeri
        let full = bar >= 2 && bar + 2 < bars;
        for p in c {
            keys.push(n(p, t0, 4 * beat - beat / 8, 70));
        }
        for b in 0..4 {
            bass.push(n(c[0] - 24 + if b == 3 { 7 } else { 0 }, t0 + b * beat, beat * 9 / 10, 95));
            if full && style > 0 {
                drums.push(n(if b % 2 == 0 { 36 } else { 38 }, t0 + b * beat, beat / 2, 100));
                drums.push(n(42, t0 + b * beat + beat / 2, beat / 4, 60));
            }
        }
        if full {
            for e in 0..8 {
                if rng.bits() % 3 != 0 {
                    let p = c[(rng.bits() % 3) as usize] + 12 + if rng.bits() % 4 == 0 { 2 } else { 0 };
                    lead.push(n(p, t0 + e * beat / 2, beat / 2, 80 + (rng.bits() % 30) as u8));
                }
            }
        }
    }
    let fs = rate as f32;
    let mut m = Mixer::new(rate, 512);
    let mut add = |inst: Box<dyn Instrument>, notes: Vec<Note>, gain: f32, pan: f32| {
        let t = m.add_track();
        m.tracks[t].source = Some(Box::new(Part::new(inst, notes)));
        (m.tracks[t].strip.gain, m.tracks[t].pan) = (gain, pan);
    };
    match style % 3 {
        0 => {
            add(Box::new(epiano(fs)), keys, 0.5, -0.2);
            add(Box::new(strings(fs)), bass, 0.35, 0.2);
            add(Box::new(pluck(fs, Pluck::harp())), lead, 0.45, 0.3);
        }
        1 => {
            add(Box::new(epiano(fs)), keys, 0.4, -0.3);
            add(Box::new(analog(fs, Analog::bass(), 4)), bass, 0.5, 0.0);
            add(Box::new(pluck(fs, Pluck::guitar())), lead, 0.5, 0.3);
            add(Box::new(Kit::new(fs)), drums, 0.5, 0.0);
        }
        _ => {
            add(Box::new(analog(fs, Analog::pad(), 8)), keys, 0.3, -0.2);
            add(Box::new(analog(fs, Analog::bass(), 4)), bass, 0.5, 0.0);
            add(Box::new(analog(fs, Analog::lead(), 6)), lead, 0.25, 0.25);
            add(Box::new(Kit::new(fs)), drums, 0.55, 0.0);
        }
    }
    m.master.fx.push(Box::new(Limiter::new(fs, -1.0, 1.5, 80.0)));
    Src::Synth(Box::new(m), secs as u64 * rate as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, secs: u32, amp: f32) -> Src {
        let n = (rate * secs) as usize;
        let data = (0..n).map(|i| (sin(core::f32::consts::TAU * 440.0 * i as f32 / rate as f32) * amp * 32767.0) as i16).collect();
        Src::Stream(Stream::pcm(Pcm { rate, channels: 1, data }))
    }

    fn run(e: &mut Engine<u32>, ms: u32) -> Vec<i16> {
        let mut out = vec![0i16; (e.rate * ms / 1000) as usize * 2];
        e.render(&mut out, 1.0);
        out
    }

    #[test]
    fn gapless_switch_and_end() {
        let mut e = Engine::new(48000);
        e.play(1, tone(24000, 1, 0.5), 1.0);
        e.queue(2, tone(48000, 1, 0.5), 1.0);
        assert_eq!(e.dur_ms(), 1000);
        let a = run(&mut e, 1500);
        assert_eq!(e.take_switched(), Some(2));
        assert_eq!(e.key(), Some(&2));
        // niente buco al passaggio
        assert!(a[2 * 47_990..2 * 48_010].iter().any(|&x| x.abs() > 1000));
        assert!(e.pos_ms() >= 490 && e.pos_ms() <= 510, "{}", e.pos_ms());
        run(&mut e, 600);
        assert!(e.ended());
    }

    #[test]
    fn crossfade_overlaps() {
        let mut e = Engine::new(8000);
        e.crossfade = 500;
        e.play(1, tone(8000, 2, 0.5), 1.0);
        e.queue(2, tone(8000, 2, 0.5), 1.0);
        run(&mut e, 2000);
        assert_eq!(e.take_switched(), Some(2));
        // il secondo è partito mezzo secondo prima della fine del primo
        assert!((e.pos_ms() as i32 - 500).abs() < 20, "{}", e.pos_ms());
    }

    #[test]
    fn speed_eq_seek_and_bands() {
        let mut e = Engine::new(16000);
        e.play(1, tone(16000, 4, 0.5), 1.0);
        e.set_speed(2.0);
        run(&mut e, 1000);
        assert!((e.pos_ms() as i32 - 2000).abs() < 150, "{}", e.pos_ms());
        e.set_speed(1.0);
        e.seek(500);
        assert_eq!(e.pos_ms(), 500);
        let flat = run(&mut e, 300);
        let mut g = [0.0; 10];
        g[4] = -12.0; // 500 Hz, vicino al La
        e.set_eq(true, &g, 0.0);
        let cut = run(&mut e, 300);
        let peak = |v: &[i16]| v[v.len() / 2..].iter().map(|x| x.unsigned_abs()).max().unwrap();
        assert!(peak(&cut) < peak(&flat) * 2 / 3);
        let b = e.bands(16);
        let top = (0..16).max_by(|&i, &j| b[i].partial_cmp(&b[j]).unwrap()).unwrap();
        let f = 50.0 * prisma::audio::math::pow(7200.0 / 50.0, (top as f32 + 0.5) / 16.0);
        assert!((300.0..700.0).contains(&f), "{f}");
    }

    #[test]
    fn sound_check_and_demo() {
        let loud = loudness(tone(16000, 5, 0.9));
        let soft = loudness(tone(16000, 5, 0.1));
        assert!(loud - soft > 15.0);
        assert!(sound_check(loud) < 1.0 && sound_check(soft) > 1.0);
        let mut e = Engine::new(22050);
        e.play(7, demo(3, 6, 1, 22050), 1.0);
        let a = run(&mut e, 4000);
        assert!(a.iter().any(|x| x.abs() > 2000));
        assert_eq!(e.dur_ms(), 6000);
    }

    #[test]
    fn audio_from_video() {
        let webm = include_bytes!("../../../prisma/tests/data/clip.webm");
        let avi = include_bytes!("../../../prisma/tests/data/ct_mjpeg_pcm.avi");
        for b in [&webm[..], &avi[..]] {
            if let Some(s) = Src::open(b.to_vec()) {
                assert!(s.rate() > 0);
            }
        }
        assert!(Src::open(avi.to_vec()).is_some());
    }
}
