//! Una ripresa aperta: il fotogramma giusto a ogni istante, e il suo suono. Del file si legge solo ciò che serve.
use alloc::{boxed::Box, collections::BTreeMap, rc::Rc, vec, vec::Vec};
use haiku_moviola::tempo::{Cadenza, Tempo, SECONDO};
use prisma::{
    audio::{self, Stream},
    codec::{self, AudioDecoder},
    container::{self, Codec, Place, Reader, Track},
    image,
    video::{Decoder, Shot},
    Error, Result,
};

/// Un file dato da chi usa il programma: si legge a pezzi, da dove si vuole.
pub trait File {
    fn lungo(&self) -> u64;
    /// Riempie `b` da `da`; dice quanti byte ha letto.
    fn leggi(&self, da: u64, b: &mut [u8]) -> usize;
}

impl File for Vec<u8> {
    fn lungo(&self) -> u64 {
        self.len() as u64
    }
    fn leggi(&self, da: u64, b: &mut [u8]) -> usize {
        container::from_slice(self)(da, b)
    }
}

/// Un file che non si può leggere a pezzi entra tutto in memoria, se è più piccolo di così.
const INTERO: u64 = 1 << 30;

fn intero(f: &dyn File) -> Result<Vec<u8>> {
    if f.lungo() > INTERO {
        return Err(Error::Unsupported);
    }
    let mut b = vec![0; f.lungo() as usize];
    let n = f.leggi(0, &mut b);
    b.truncate(n);
    Ok(b)
}

/// Com'è fatto un filmato, e dove stanno i suoi pacchetti.
pub struct Filmato {
    file: Rc<dyn File>,
    /// 0 = un'immagine ferma.
    pub lungo: Tempo,
    /// L'ora del primo fotogramma, come l'ha scritta la camera.
    pub tc: Tempo,
    pub immagini: Option<Immagini>,
    pub suono: Option<Suono>,
    /// Il formato delle immagini, se non si sa leggere.
    pub ignoto: Option<&'static str>,
}

pub struct Immagini {
    pub traccia: Track,
    pub fps: Cadenza,
    /// Come si vedono, già girate dritte.
    pub larga: u32,
    pub alta: u32,
    /// In ordine di decodifica; `tempo` dice che posto ha ognuno in `ordine`.
    posti: Vec<Place>,
    tempo: Vec<u32>,
    /// In ordine di tempo: l'istante e il posto in `posti`.
    ordine: Vec<(Tempo, u32)>,
    /// Da dove si può ripartire, in ordine di decodifica.
    chiavi: Vec<u32>,
    ferma: Option<Rc<Shot>>,
}

pub struct Suono {
    pub traccia: Track,
    pub hz: u32,
    pub canali: usize,
    /// Campioni per canale.
    pub lungo: i64,
    posti: Vec<Place>,
    /// Campioni d'avvio che non si ascoltano, quando li dice il formato e non i tempi dei pacchetti.
    avvio: i64,
    /// Campioni di un pacchetto, se il file arrotonda i tempi ai millesimi: si rimettono in fila contando quelli, se no a ogni
    /// taglio si sente uno scatto. 0 = i tempi sono precisi.
    passo: i64,
    /// Il file intero, per i formati che non si leggono a pezzi.
    tutto: Option<Rc<Vec<u8>>>,
}

fn tempo(pts: i64, ticks: u32) -> Tempo {
    let t = ticks.max(1) as i128;
    ((pts as i128 * SECONDO as i128 + t / 2).div_euclid(t)) as Tempo
}

/// Le cadenze che si incontrano; un filmato fatto col telefono ci gira attorno.
const CADENZE: [(u32, u32); 12] = [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (48000, 1001), (48, 1), (50, 1), (60000, 1001), (60, 1), (100, 1), (120, 1)];

fn cadenza(ordine: &[(Tempo, u32)]) -> Cadenza {
    let n = ordine.len() as i64 - 1;
    let lungo = ordine.last().map_or(0, |x| x.0) - ordine.first().map_or(0, |x| x.0);
    if n < 1 || lungo <= 0 {
        return Cadenza { n: 25, d: 1 };
    }
    let v = n as f64 * SECONDO as f64 / lungo as f64;
    let vicina = |&&(n, d): &&(u32, u32)| (v * d as f64 / n as f64 - 1.0).abs();
    let c = CADENZE.iter().min_by(|a, b| vicina(a).total_cmp(&vicina(b))).unwrap();
    // Fra 24 e 23,976 passa un millesimo: con pochi fotogrammi scritti in millisecondi non si distinguono, e va bene il più vicino.
    if vicina(&c) < 0.004 {
        return Cadenza { n: c.0, d: c.1 };
    }
    Cadenza { n: ((v * 100.0 + 0.5) as u32).clamp(1, 1_000_000), d: 100 }
}

impl Filmato {
    pub fn apri(file: Rc<dyn File>) -> Result<Filmato> {
        let mut testa = [0; 64];
        let n = file.leggi(0, &mut testa);
        let testa = &testa[..n];
        let mut leggi = |da: u64, b: &mut [u8]| file.leggi(da, b);
        if let Ok((t, da, byte, ora)) = audio::wav::open(file.lungo(), &mut leggi) {
            let uno = t.bits.div_ceil(8) as u64 * t.channels as u64;
            let pezzo = uno * 4096;
            let posti = (0..byte.div_ceil(pezzo)).map(|i| {
                let pts = (i * 4096) as i64;
                Place { track: 0, pts, dts: pts, key: true, off: da + i * pezzo, len: pezzo.min(byte - i * pezzo) as usize }
            });
            let suono = Suono { hz: t.rate, canali: t.channels as usize, lungo: (byte / uno) as i64, posti: posti.collect(), avvio: 0, passo: 0, tutto: None, traccia: t };
            return Ok(Filmato { lungo: tempo(suono.lungo, suono.hz), tc: tempo(ora as i64, suono.hz), immagini: None, suono: Some(suono), ignoto: None, file });
        }
        if image::sniff(testa).is_some() && !matches!(container::sniff(testa), Some(container::Format::Mp4 | container::Format::Avi)) {
            let i = image::decode(&intero(&*file)?)?;
            let (larga, alta) = (i.w, i.h);
            let traccia = Track { video: true, w: larga, h: alta, codec: Codec::Png, ..Default::default() };
            let immagini = Immagini { traccia, fps: Cadenza { n: 25, d: 1 }, larga, alta, posti: vec![], tempo: vec![], ordine: vec![(0, 0)], chiavi: vec![], ferma: Some(Rc::new(Shot::Rgb(i))) };
            return Ok(Filmato { lungo: 0, tc: 0, immagini: Some(immagini), suono: None, ignoto: None, file });
        }
        if container::sniff(testa).is_none() {
            // MP3, FLAC, AIFF…
            return Filmato::solo_suono(file);
        }
        let aperto = Reader::open(file.lungo(), &mut leggi).ok().and_then(|mut r| r.places().map(|v| (r.tracks, v, r.time)));
        let (tracce, posti, tc, file) = match aperto {
            Some((t, v, tc)) => (t, v, tc, file),
            // Gli altri contenitori si scorrono una volta: dei pacchetti si fa un file solo, in memoria.
            None => {
                let d = container::demux(&intero(&*file)?)?;
                let mut m = Vec::with_capacity(d.packets.iter().map(|p| p.data.len()).sum());
                let posti = d.packets.iter().map(|p| {
                    m.extend_from_slice(&p.data);
                    Place { track: p.track, pts: p.pts, dts: p.dts, key: p.key, off: (m.len() - p.data.len()) as u64, len: p.data.len() }
                });
                let posti: Vec<_> = posti.collect();
                (d.tracks, posti, None, Rc::new(m) as Rc<dyn File>)
            }
        };
        let di = |t: &Track| posti.iter().filter(|p| p.track == t.id).copied().collect::<Vec<_>>();
        let immagini = tracce.iter().find(|t| t.video && codec::can_decode(t.codec)).and_then(|t| Immagini::nuove(t, di(t)));
        let suono = tracce.iter().filter(|t| !t.video).find_map(|t| Suono::nuovo(t, di(t), &*file));
        let lungo = match &immagini {
            Some(i) => i.lungo(),
            None => suono.as_ref().map_or(tracce.first().ok_or(Error::Format)?.duration_ms as Tempo * (SECONDO / 1000), |s| tempo(s.lungo, s.hz)),
        };
        let ignoto = tracce.iter().find(|t| t.video && immagini.is_none()).map(|t| codec::name(t.codec));
        let tc = tc.map_or(0, |c| c.frame as Tempo * (SECONDO / c.rate.0.max(1) as Tempo) * c.rate.1 as Tempo);
        Ok(Filmato { file, lungo, tc, immagini, suono, ignoto })
    }

    fn solo_suono(file: Rc<dyn File>) -> Result<Filmato> {
        let b = Rc::new(intero(&*file)?);
        let s = Stream::open(Tutto(b.clone()))?;
        let traccia = Track { rate: s.rate, channels: s.channels, timescale: s.rate, ..Default::default() };
        let suono = Suono { hz: s.rate, canali: s.channels as usize, lungo: s.frames as i64, posti: vec![], avvio: 0, passo: 0, tutto: Some(b), traccia };
        Ok(Filmato { lungo: tempo(suono.lungo, suono.hz), tc: 0, immagini: None, suono: Some(suono), ignoto: None, file })
    }

    /// Per ritrovarlo se si sposta: i primi byte, quelli in mezzo e gli ultimi.
    pub fn impronta(&self) -> u64 {
        let n = self.file.lungo();
        let mut b = [0; 4096];
        [0, n / 2, n.saturating_sub(4096)].iter().fold(0xcbf2_9ce4_8422_2325, |h, &da| {
            let k = self.file.leggi(da, &mut b);
            b[..k].iter().fold(h, |h, &x| (h ^ x as u64).wrapping_mul(0x100_0000_01b3))
        })
    }
    pub fn byte(&self) -> u64 {
        self.file.lungo()
    }
}

impl Immagini {
    fn nuove(t: &Track, mut posti: Vec<Place>) -> Option<Immagini> {
        if posti.windows(2).any(|w| w[1].dts < w[0].dts) {
            posti.sort_by_key(|p| p.dts);
        }
        let mut ordine: Vec<_> = posti.iter().enumerate().map(|(i, p)| (tempo(p.pts, t.timescale), i as u32)).collect();
        ordine.sort_by_key(|x| x.0);
        let mut tempo = vec![0; posti.len()];
        ordine.iter().enumerate().for_each(|(i, x)| tempo[x.1 as usize] = i as u32);
        let chiavi = (0..posti.len() as u32).filter(|&i| i == 0 || posti[i as usize].key).collect();
        let (larga, alta) = if t.turns % 2 == 1 { (t.h, t.w) } else { (t.w, t.h) };
        (!posti.is_empty() && larga > 0 && alta > 0).then(|| Immagini { traccia: t.clone(), fps: cadenza(&ordine), larga, alta, posti, tempo, ordine, chiavi, ferma: None })
    }
    fn lungo(&self) -> Tempo {
        self.ordine.last().map_or(0, |x| x.0 + self.fps.fot())
    }
    /// Il fotogramma che si vede all'istante `t`. Chi scrive i tempi in millesimi arrotonda: gliene si concede uno.
    pub fn numero(&self, t: Tempo) -> usize {
        self.ordine.partition_point(|x| x.0 <= t + SECONDO / 900).saturating_sub(1)
    }
    /// L'istante del fotogramma `n`.
    pub fn quando(&self, n: usize) -> Tempo {
        self.ordine[n.min(self.ordine.len() - 1)].0
    }
    /// Il fotogramma `n` sta da sé, o il più vicino prima di lui che ci sta.
    pub fn chiave(&self, n: usize) -> usize {
        self.tempo.get(self.riparti(n)).map_or(0, |&k| k as usize)
    }
    /// Da che pacchetto si riparte per arrivare al fotogramma `n`.
    fn riparti(&self, n: usize) -> usize {
        let Some(&(t, posto)) = self.ordine.get(n) else { return 0 };
        let i = self.chiavi.partition_point(|&k| k <= posto);
        self.chiavi[..i].iter().rev().find(|&&k| self.ordine[self.tempo[k as usize] as usize].0 <= t).map_or(0, |&k| k as usize)
    }
}

/// Chi decodifica le immagini di un filmato. Ne serve uno per ogni punto che si guarda insieme: in una dissolvenza fra due
/// pezzi della stessa ripresa sono due.
pub struct Proiettore {
    di: Rc<Filmato>,
    dec: Option<Decoder>,
    /// Il prossimo pacchetto.
    a: usize,
    /// Fotogrammi pronti, per numero; `None` = rovinato.
    pronti: BTreeMap<usize, Option<Rc<Shot>>>,
    /// Quanti se ne tengono.
    tengo: usize,
}

impl Proiettore {
    pub fn nuovo(di: Rc<Filmato>) -> Option<Proiettore> {
        let i = di.immagini.as_ref()?;
        let dec = if i.ferma.is_none() { Some(Decoder::new(&i.traccia).ok()?) } else { None };
        // Circa 64 MB; mai meno di quanti ne servono a rimettere in ordine quelli che arrivano prima del loro turno.
        let tengo = ((64 << 20) / (i.larga as usize * i.alta as usize * 3 / 2).max(1)).clamp(8, 48);
        Some(Proiettore { dec, a: 0, pronti: BTreeMap::new(), tengo, di })
    }
    /// Quanti pacchetti mancano al fotogramma `n`.
    pub fn manca(&self, n: usize) -> usize {
        let i = self.di.immagini.as_ref().unwrap();
        if i.ferma.is_some() || self.pronti.contains_key(&n) {
            return 0;
        }
        let (posto, da) = (i.ordine.get(n).map_or(0, |x| x.1 as usize), i.riparti(n));
        posto + 1 - if posto < self.a || da > self.a { da } else { self.a }
    }
    /// Un passo verso il fotogramma `n`: decodifica al più un pacchetto. Vero quando c'è.
    pub fn verso(&mut self, n: usize) -> bool {
        let di = self.di.clone();
        let i = di.immagini.as_ref().unwrap();
        let (Some(dec), Some(&(_, posto))) = (&mut self.dec, i.ordine.get(n)) else { return true };
        if self.pronti.contains_key(&n) {
            return true;
        }
        let da = i.riparti(n);
        if (posto as usize) < self.a || da > self.a {
            // Nuovo, non azzerato: qualche decodificatore si porta dietro qualcosa da dove stava.
            if let Ok(d) = Decoder::new(&i.traccia) {
                *dec = d;
            }
            self.a = da;
        }
        let (p, k) = (&i.posti[self.a], i.tempo[self.a] as usize);
        self.a += 1;
        let mut b = vec![0; p.len];
        let letto = di.file.leggi(p.off, &mut b) == p.len;
        // Quelli lontani da ciò che si cerca servono solo ai prossimi: non se ne fa un'immagine.
        if letto && k + self.tengo < n && dec.skip(&b) {
            return false;
        }
        let s = if letto { dec.decode(&b).ok().flatten().map(Rc::new) } else { None };
        self.pronti.insert(k, s);
        while self.pronti.len() > self.tengo {
            let via = [self.pronti.keys().next(), self.pronti.keys().next_back()].into_iter().flatten().max_by_key(|k| k.abs_diff(n)).copied();
            via.map(|k| self.pronti.remove(&k));
        }
        k == n
    }
    /// Il fotogramma `n`; finché non c'è, il più vicino che si ha.
    pub fn foto(&self, n: usize) -> Option<(usize, &Rc<Shot>)> {
        if let Some(s) = self.di.immagini.as_ref().and_then(|i| i.ferma.as_ref()) {
            return Some((0, s));
        }
        let buono = |(k, s): (&usize, &'_ Option<Rc<Shot>>)| s.is_some().then_some(*k);
        let k = self.pronti.range(..=n).rev().find_map(buono).or(self.pronti.range(n..).find_map(buono))?;
        Some((k, self.pronti[&k].as_ref()?))
    }
    pub fn filmato(&self) -> &Rc<Filmato> {
        &self.di
    }
}

// ------------------------------------------------------------ il suono

/// I byte di un file intero, divisi fra chi li legge.
struct Tutto(Rc<Vec<u8>>);
impl AsRef<[u8]> for Tutto {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Suono {
    fn nuovo(t: &Track, posti: Vec<Place>, file: &dyn File) -> Option<Suono> {
        let mut t = t.clone();
        let pcm = matches!(t.codec, Codec::Pcm | Codec::PcmBe | Codec::PcmF32);
        // Dolby Digital si descrive da sé: canali e frequenza stanno in ogni pacchetto.
        if matches!(t.codec, Codec::Ac3 | Codec::Eac3) {
            t.codec_private = pacchetto(file, posti.first()?)?;
        }
        let ultimo = *posti.last()?;
        let (hz, canali, dopo, avvio, passo) = if pcm {
            (t.rate, t.channels as usize, ultimo.len as i64 / (t.bits.div_ceil(8) as i64 * t.channels as i64).max(1), 0, 0)
        } else {
            let d = codec::audio_decoder(&t).ok()?;
            let n = |p: &Place| Some(d.samples(&pacchetto(file, p)?) as i64);
            (d.rate(), d.channels() as usize, n(&ultimo)?, d.delay() as i64, if t.timescale < d.rate() { n(&posti[0])? } else { 0 })
        };
        if hz == 0 || canali == 0 {
            return None;
        }
        let mut s = Suono { traccia: t, hz, canali, lungo: 0, posti, avvio, passo, tutto: None };
        s.lungo = s.dove(&ultimo) + dopo;
        Some(s)
    }
    /// A che campione comincia un pacchetto. L'avvio di alcuni formati sta prima dello zero.
    fn dove(&self, p: &Place) -> i64 {
        let primo = self.posti[0].pts;
        let campioni = |t: i64| (t as i128 * self.hz as i128).div_euclid(self.traccia.timescale.max(1) as i128) as i64;
        let da = campioni(if self.avvio > 0 { primo.max(0) } else { primo }) - self.avvio;
        let mut x = campioni(p.pts - primo);
        if self.passo > 0 {
            let y = (x + self.passo / 2).div_euclid(self.passo) * self.passo;
            x = if (x - y).abs() <= self.hz as i64 / 500 { y } else { x };
        }
        da + x
    }
}

fn pacchetto(f: &dyn File, p: &Place) -> Option<Vec<u8>> {
    let mut b = vec![0; p.len];
    (f.leggi(p.off, &mut b) == p.len).then_some(b)
}

enum Voce {
    Pacchi(Box<dyn AudioDecoder>),
    Pcm,
    Intero(Box<Stream<Tutto>>),
}

/// Chi legge il suono di un filmato. Costa poco se si va avanti; se si salta riparte da lì.
pub struct Lettore {
    di: Rc<Filmato>,
    voce: Voce,
    /// Il prossimo pacchetto.
    i: usize,
    /// Campioni interlacciati già decodificati, e a che campione comincia il primo.
    pronti: Vec<f32>,
    da: i64,
}

impl Lettore {
    pub fn nuovo(di: Rc<Filmato>) -> Option<Lettore> {
        let s = di.suono.as_ref()?;
        let voce = match (&s.tutto, s.traccia.codec) {
            (Some(b), _) => Voce::Intero(Stream::open(Tutto(b.clone())).ok()?.into()),
            (_, Codec::Pcm | Codec::PcmBe | Codec::PcmF32) => Voce::Pcm,
            _ => Voce::Pacchi(codec::audio_decoder(&s.traccia).ok()?),
        };
        Some(Lettore { voce, i: 0, pronti: Vec::new(), da: 0, di })
    }

    /// `n` campioni per canale da `da`, interlacciati; fuori dal filmato è silenzio.
    pub fn leggi(&mut self, da: i64, n: usize, out: &mut Vec<f32>) {
        let di = self.di.clone();
        let s = di.suono.as_ref().unwrap();
        let ch = s.canali;
        out.clear();
        out.resize(n * ch, 0.0);
        let (x, y) = (da.max(0), (da + n as i64).min(s.lungo));
        if x >= y {
            return;
        }
        let fine = |l: &Lettore| l.da + (l.pronti.len() / ch) as i64;
        if x < self.da || x > fine(self) + s.hz as i64 {
            // Chi va all'indietro chiede ogni volta un po' prima: gliene si prepara mezzo secondo.
            let indietro = x < self.da && y + s.hz as i64 > self.da;
            self.salta(s, if indietro { (x - s.hz as i64 / 2).max(0) } else { x });
        }
        while fine(self) < y && self.avanti(s, &*di.file) {}
        let (a, b) = (x.max(self.da), y.min(fine(self)));
        if a < b {
            let (p, q) = ((a - da) as usize * ch, (a - self.da) as usize * ch);
            let k = (b - a) as usize * ch;
            out[p..p + k].copy_from_slice(&self.pronti[q..q + k]);
        }
        // Se ne tiene un secondo, per chi torna un po' indietro.
        let via = (x - self.da - s.hz as i64).max(0) as usize;
        if via > s.hz as usize {
            self.pronti.drain(..via * ch);
            self.da += via as i64;
        }
    }

    fn salta(&mut self, s: &Suono, t: i64) {
        self.pronti.clear();
        self.da = t;
        match &mut self.voce {
            Voce::Intero(x) => x.seek(t as u64),
            v => {
                let (prima, pacchi) = if let Voce::Pacchi(d) = v { d.warm() } else { (0, 0) };
                let i = s.posti.partition_point(|p| s.dove(p) <= t - prima as i64).saturating_sub(1);
                self.i = i.saturating_sub(pacchi);
                if let Voce::Pacchi(d) = v {
                    d.reset();
                }
            }
        }
    }

    /// Decodifica un altro pezzo in fondo a `pronti`. Falso alla fine.
    fn avanti(&mut self, s: &Suono, file: &dyn File) -> bool {
        const Q: f32 = 1.0 / 2_147_483_648.0;
        let ch = s.canali;
        let fine = self.da + (self.pronti.len() / ch) as i64;
        let mut w = Vec::new();
        let dove = match &mut self.voce {
            Voce::Intero(x) => {
                let Some(d) = x.next_q31() else { return false };
                self.pronti.extend(d.iter().map(|&v| v as f32 * Q));
                return true;
            }
            v => {
                let Some(p) = s.posti.get(self.i) else { return false };
                let dove = s.dove(p);
                self.i += 1;
                let b = pacchetto(file, p).unwrap_or_default();
                match v {
                    Voce::Pacchi(d) => {
                        if d.decode(&b, &mut w).is_err() {
                            // Un pacchetto rotto tace, ma il tempo passa lo stesso.
                            w.clear();
                            w.resize(d.samples(&b) * ch, 0);
                        }
                    }
                    _ => pcm(&s.traccia, &b, &mut w),
                }
                dove
            }
        };
        // Un buco fra due pacchetti è silenzio; ciò che c'è già, o sta prima del punto cercato, si salta.
        if dove > fine {
            self.pronti.resize(self.pronti.len() + (dove - fine).min(10 * s.hz as i64) as usize * ch, 0.0);
        }
        let via = ((fine - dove).max(0) as usize * ch).min(w.len());
        self.pronti.extend(w[via..].iter().map(|&v| v as f32 * Q));
        true
    }
}

fn pcm(t: &Track, b: &[u8], o: &mut Vec<i32>) {
    let n = t.bits.div_ceil(8).max(1) as usize;
    let int = |i: &mut dyn Iterator<Item = &u8>| i.fold(0u32, |v, &x| v >> 8 | (x as u32) << 24) as i32;
    o.extend(b.chunks_exact(n).map(|c| match t.codec {
        Codec::PcmF32 => (f32::from_le_bytes([c[0], c[1], c[2], c[3]]) * 2_147_483_648.0) as i32,
        _ if n == 1 && t.codec == Codec::Pcm => (c[0] as i32 - 128) << 24,
        Codec::PcmBe => int(&mut c.iter().rev()),
        _ => int(&mut c.iter()),
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::{format, fs, string::String};

    fn dati(n: &str) -> Vec<u8> {
        fs::read(format!("{}/../../prisma/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }
    fn dado(s: &mut u32) -> usize {
        *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*s >> 8) as usize
    }

    /// Saltando avanti e indietro a caso si vede sempre lo stesso fotogramma che si vedrebbe andando in fila.
    #[test]
    fn il_fotogramma_giusto() {
        let mut provati = 0;
        for f in fs::read_dir(format!("{}/../../prisma/tests/data", env!("CARGO_MANIFEST_DIR"))).unwrap() {
            let nome: String = f.unwrap().file_name().into_string().unwrap();
            if !["mp4", "mov", "mkv", "webm", "avi", "ts"].iter().any(|e| nome.ends_with(&format!(".{e}"))) {
                continue;
            }
            let b = dati(&nome);
            let (Ok(d), Ok(di)) = (container::demux(&b), Filmato::apri(Rc::new(b.clone()))) else { continue };
            let di = Rc::new(di);
            let (Some(i), Some(mut p)) = (&di.immagini, Proiettore::nuovo(di.clone())) else { continue };
            let mut pk: Vec<_> = d.packets.into_iter().filter(|p| p.track == i.traccia.id).collect();
            pk.sort_by_key(|p| p.dts);
            let mut dec = Decoder::new(&i.traccia).unwrap();
            let mut veri: Vec<_> = pk.iter().map(|p| (p.pts, dec.decode(&p.data).ok().flatten())).collect();
            veri.sort_by_key(|x| x.0);
            let (mut s, n) = (7, veri.len());
            for k in 0..30 {
                let q = if k < 8 { k % n } else { dado(&mut s) % n };
                let mut passi = 0;
                while !p.verso(q) {
                    passi += 1;
                    assert!(passi <= n, "{nome}: non arriva");
                }
                if let Some(v) = &veri[q].1 {
                    let (k, foto) = p.foto(q).unwrap();
                    assert!(k == q && **foto == *v, "{nome}: fotogramma {q}");
                    assert_eq!(i.numero(i.quando(q)), q, "{nome}");
                }
            }
            provati += 1;
        }
        assert!(provati > 10, "{provati}");
    }

    /// Un tratto di suono preso da un punto qualunque è uguale a quello che si sente andando in fila.
    #[test]
    fn il_suono_giusto() {
        for nome in ["ct_h264_aac.mp4", "ct_mjpeg_pcm.mov", "ct_vp8_opus.webm"] {
            let b = dati(nome);
            let di = Rc::new(Filmato::apri(Rc::new(b.clone())).unwrap());
            let s = di.suono.as_ref().unwrap();
            let mut vero = Vec::new();
            let mut st = Stream::track(&mut container::demux(&b).unwrap()).unwrap();
            while let Some(x) = st.next_q31() {
                vero.extend(x.iter().map(|&v| v as f32 / 2_147_483_648.0));
            }
            let (mut l, mut v, mut k) = (Lettore::nuovo(di.clone()).unwrap(), Vec::new(), 3);
            assert!((s.lungo - (vero.len() / s.canali) as i64).abs() <= 1, "{nome}: {} {}", s.lungo, vero.len() / s.canali);
            for giro in 0..80 {
                let da = if giro < 20 { giro * 700 } else { dado(&mut k) as i64 % (s.lungo + 2000) - 1000 };
                l.leggi(da, 900, &mut v);
                assert_eq!(v.len(), 900 * s.canali);
                for (i, x) in v.iter().enumerate() {
                    let q = da * s.canali as i64 + i as i64;
                    let y = if q < 0 { 0.0 } else { vero.get(q as usize).copied().unwrap_or(0.0) };
                    // I decodificatori che si portano dietro qualcosa dal pacchetto prima ci mettono poco a tornare uguali.
                    assert!((x - y).abs() < 0.02, "{nome}: campione {q}, {x} invece di {y}");
                }
            }
        }
    }
}
