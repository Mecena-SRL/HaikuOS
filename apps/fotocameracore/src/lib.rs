//! Cuore della Fotocamera (docs/fotocamera.md): Foto e Video semplici; Pro come le Sony, con
//! quattro livelli: Ripresa (poche misure), Big 6 (sei tessere), Fn (menu rapido di 12 caselle),
//! MENU (impostazioni avanzate: contenitore, codec, risoluzione, fotogrammi, rallentatore, audio).
//! Ciò che l'hardware non sa fare non compare (`formati::Capacita`). Grammatica unica: frecce,
//! Conferma (Invio), Indietro (Esc); Spazio scatta. Disegno a comandi come `haiku-testo`.
#![no_std]
extern crate alloc;

mod draw;
pub mod avi;
pub mod dng;
pub mod formati;
pub mod immagine;
#[cfg(test)]
mod tests;
pub mod wav;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use formati::*;
pub use haiku_testo::{Metrics, K_CLICK, K_DOWN, K_LEFT, K_MENU, K_RIGHT, K_SYS, K_UP, SYS_FONT, SYS_WHEEL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modo {
    Foto,
    Video,
}

/// Una misura che si sceglie da un elenco (Big 6, Fn).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misura {
    Fps,
    Otturatore,
    Ei,
    Nd,
    Bianco,
    Look,
    Tempo,
    Ev,
    Fuoco,
    Formato,
    Peaking,
    Falsi,
    Onda,
    Zebra,
    Cornice,
    Griglia,
    Livella,
    Timer,
    Raffica,
}
const N_MISURE: usize = 19;

use Misura::*;
pub const BIG6_VIDEO: [Misura; 6] = [Fps, Otturatore, Ei, Nd, Bianco, Look];
pub const BIG6_FOTO: [Misura; 6] = [Ei, Tempo, Ev, Bianco, Fuoco, Formato];
pub const FN_VIDEO: [Misura; 6] = [Fuoco, Peaking, Falsi, Onda, Zebra, Cornice];
pub const FN_FOTO: [Misura; 6] = [Griglia, Livella, Peaking, Zebra, Timer, Raffica];
const ISO: [u32; 9] = [50, 100, 200, 400, 800, 1600, 3200, 6400, 12800];
const SPENTO: &[&str] = &["Spento", "Acceso"];

impl Misura {
    pub fn nome(self) -> &'static str {
        ["FPS", "OTTURATORE", "EI / ISO", "ND", "BIANCO", "LOOK", "TEMPO", "EV", "FUOCO", "FORMATO", "PEAKING", "FALSI COLORI", "FORMA D'ONDA", "ZEBRA", "CORNICE", "GRIGLIA", "LIVELLA", "TIMER", "RAFFICA"][self as usize]
    }
    fn fissi(self) -> &'static [&'static str] {
        match self {
            Otturatore => &["Auto", "45°", "90°", "144°", "172,8°", "180°", "270°", "360°"],
            Nd => &["Spento", "0.6", "0.9", "1.2", "1.5"],
            Bianco => &["Auto", "2800 K", "3200 K", "4300 K", "5600 K", "6500 K"],
            Look => &["709", "Carta", "Piatto"],
            Tempo => &["Auto", "1/30", "1/60", "1/125", "1/250", "1/500", "1/1000", "1/4000"],
            Ev => &["−2,0", "−1,0", "−0,3", "0,0", "+0,3", "+1,0", "+2,0"],
            Fuoco => &["Auto", "Continuo", "Manuale"],
            Formato => &["JPEG", "RAW", "RAW+JPEG"],
            Zebra => &["Spento", "70%", "95%", "100%"],
            Cornice => &["Nessuna", "2.39", "1.85", "9:16"],
            Timer => &["Spento", "3 s", "10 s"],
            _ => SPENTO,
        }
    }
    /// Valore di partenza: 180°, 0 EV, peaking acceso; il resto il primo (Auto o Spento).
    fn base(self) -> u8 {
        match self {
            Otturatore => 5,
            Ev => 3,
            Peaking => 1,
            _ => 0,
        }
    }
}

/// Voci del MENU (impostazioni avanzate), per scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voce {
    Contenitore,
    Codec,
    Bit,
    Risoluzione,
    Fotogrammi,
    Rallentatore,
    CodecAudio,
    Campioni,
    BitAudio,
    Canali,
    WavAParte,
    FormatoFoto,
    Posizione,
    Ripristina,
}
pub const SCHEDE: [&str; 4] = ["Ripresa", "Audio", "Foto", "Sistema"];

pub fn voci(scheda: usize) -> &'static [Voce] {
    use Voce::*;
    match scheda {
        0 => &[Contenitore, Codec, Bit, Risoluzione, Fotogrammi, Rallentatore],
        1 => &[CodecAudio, Campioni, BitAudio, Canali, WavAParte],
        2 => &[FormatoFoto, Posizione],
        _ => &[Ripristina],
    }
}

impl Voce {
    pub fn nome(self) -> &'static str {
        ["Contenitore", "Codec", "Profondità", "Risoluzione", "Fotogrammi del progetto", "Rallentatore", "Codec audio", "Campionamento", "Bit audio", "Canali", "Copia WAV a parte", "Formato delle foto", "Posizione nelle foto", "Riporta tutto su Auto"][self as usize]
    }
}

/// Pagina di Pro (e la scelta aperta sopra, se c'è).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pagina {
    Ripresa,
    Big6,
    Fn,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lista {
    Misura(Misura),
    Voce(Voce),
}

/// Ciò che la scrivania deve fare dopo un tasto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evento {
    /// Scatto da salvare con questo nome (in Immagini/Fotocamera).
    Foto(String),
    /// Inizio e fine della registrazione (nome del file).
    Inizio(String),
    Fine(String, u32),
}

pub struct Fotocamera {
    pub m: Metrics,
    pub modo: Modo,
    pub pro: bool,
    pub pag: Pagina,
    /// Casella col fuoco in Big 6 e Fn (0-11).
    pub cur: usize,
    /// Elenco aperto e riga col fuoco.
    pub lista: Option<(Lista, usize)>,
    pub scheda: usize,
    /// Nel MENU: false = schede a sinistra, true = voci a destra.
    pub nelle_voci: bool,
    pub voce: usize,
    pub imp: Impostazioni,
    pub cap: Capacita,
    pub posizione: bool,
    idx: [u8; N_MISURE],
    /// Ms del sistema e inizio della registrazione.
    pub ora: u32,
    pub rec: Option<u32>,
    pub n: u32,
    pub nota: String,
    pub eventi: Vec<Evento>,
    /// Zone toccabili dell'ultimo disegno: rettangolo e tasto da mandare.
    hits: Vec<([i32; 4], u32)>,
    pub dirty: bool,
    /// Sensore vero: la scena finta non si disegna e chi ospita mette l'immagine in `vista`.
    pub vivo: bool,
    /// Rettangolo dell'immagine nell'ultimo disegno (x, y, w, h).
    pub vista: [i32; 4],
    /// Autoscatto: quando scattare (ms del sistema). Raffica: scatti rimasti e il prossimo.
    pub attesa: Option<u32>,
    raffica: (u8, u32),
    /// Istogramma della luminosità (32 colonne, 0-255) e inclinazione in decimi di grado,
    /// dati da chi ospita (dal fotogramma e dal sensore di posizione, se c'è).
    pub istogramma: [u8; 32],
    pub inclinazione: Option<i32>,
    /// Nel disegno: i comandi prima di questo indice vanno sotto l'immagine viva, gli altri sopra.
    pub taglio: usize,
}

impl Fotocamera {
    pub fn new(cap: Capacita) -> Fotocamera {
        let mut imp = Impostazioni::default();
        imp.aggiusta(&cap);
        let mut idx = [0; N_MISURE];
        for (i, v) in idx.iter_mut().enumerate() {
            *v = [Fps, Otturatore, Ei, Nd, Bianco, Look, Tempo, Ev, Fuoco, Formato, Peaking, Falsi, Onda, Zebra, Cornice, Griglia, Livella, Timer, Raffica][i].base();
        }
        Fotocamera { m: Metrics::default(), modo: Modo::Foto, pro: false, pag: Pagina::Ripresa, cur: 0, lista: None, scheda: 0, nelle_voci: false, voce: 0, imp, cap, posizione: false, idx, ora: 0, rec: None, n: 0, nota: String::new(), eventi: Vec::new(), hits: Vec::new(), dirty: false, vivo: false, vista: [0; 4], attesa: None, raffica: (0, 0), istogramma: [0; 32], inclinazione: None, taglio: 0 }
    }

    pub fn big6(&self) -> [Misura; 6] {
        if self.modo == Modo::Video { BIG6_VIDEO } else { BIG6_FOTO }
    }
    /// Le 12 caselle di Fn: il Big 6 e sei strumenti.
    pub fn fn12(&self) -> [Misura; 12] {
        let (a, b) = (self.big6(), if self.modo == Modo::Video { FN_VIDEO } else { FN_FOTO });
        core::array::from_fn(|i| if i < 6 { a[i] } else { b[i - 6] })
    }

    /// Valori possibili di una misura, filtrati da ciò che c'è.
    pub fn valori(&self, m: Misura) -> Vec<String> {
        match m {
            Fps => self.imp.riprese(&self.cap).map(|f| if f > self.imp.fps { format!("{f} ×{}", f / self.imp.fps) } else { format!("{f}") }).collect(),
            Ei => core::iter::once("Auto".into()).chain(ISO.iter().filter(|&&i| i >= self.cap.iso.0 && i <= self.cap.iso.1).map(|i| format!("{i}"))).collect(),
            Nd if !self.cap.nd => alloc::vec!["—".into()],
            Formato if !self.cap.raw => alloc::vec!["JPEG".into()],
            _ => m.fissi().iter().map(|s| String::from(*s)).collect(),
        }
    }
    pub fn indice(&self, m: Misura) -> usize {
        match m {
            Fps => self.imp.riprese(&self.cap).position(|f| f == self.imp.ripresa).unwrap_or(0),
            Formato => self.idx[Formato as usize] as usize,
            _ => self.idx[m as usize] as usize,
        }
    }
    pub fn valore(&self, m: Misura) -> String {
        self.valori(m).get(self.indice(m)).cloned().unwrap_or_default()
    }
    pub fn imposta(&mut self, m: Misura, i: usize) {
        match m {
            Fps => {
                if let Some(f) = self.imp.riprese(&self.cap).nth(i) {
                    self.imp.ripresa = f;
                }
            }
            _ => self.idx[m as usize] = i.min(self.valori(m).len().saturating_sub(1)) as u8,
        }
    }
    /// Cosa chiedere al sensore: tempo in 100 µs, ISO, bianco in kelvin (0 = automatico) e fuoco
    /// automatico (1) o manuale (0). In Video il tempo viene dall'otturatore in gradi.
    pub fn sensore(&self) -> [i32; 4] {
        let num = |s: String| s.chars().filter(char::is_ascii_digit).collect::<String>().parse::<i32>().unwrap_or(0);
        let den = match self.modo {
            Modo::Foto => num(self.valore(Tempo).replace("1/", "")),
            Modo::Video => {
                let deci = [0u16, 450, 900, 1440, 1728, 1800, 2700, 3600][self.indice(Otturatore)];
                if deci == 0 { 0 } else { tempo_da_angolo(deci, self.imp.ripresa) as i32 }
            }
        };
        let tempo = if den > 0 { (10_000 / den).max(1) } else { 0 };
        [tempo, num(self.valore(Ei)), num(self.valore(Bianco)), (self.valore(Fuoco) != "Manuale") as i32]
    }

    /// Strumenti accesi sull'immagine viva (`immagine::elabora`).
    pub fn strumenti(&self) -> immagine::Strumenti {
        let on = |m| self.valore(m) == "Acceso";
        immagine::Strumenti { zebra: self.valore(Zebra).trim_end_matches('%').parse().unwrap_or(0), peaking: on(Peaking), falsi: on(Falsi), onda: on(Onda) }
    }

    /// Otturatore in secondi accanto ai gradi, «= 1/50 s».
    pub fn secondi(&self) -> String {
        let deci = [0u16, 450, 900, 1440, 1728, 1800, 2700, 3600][self.indice(Otturatore)];
        if deci == 0 { "auto".into() } else { format!("= 1/{} s", tempo_da_angolo(deci, self.imp.ripresa)) }
    }

    pub fn opzioni(&self, v: Voce) -> Vec<String> {
        let (i, c) = (&self.imp, &self.cap);
        use Voce::*;
        match v {
            Contenitore => i.contenitori(c).map(|k| k.nome().into()).collect(),
            Codec => i.codec_video(c).map(|k| k.nome().into()).collect(),
            Bit => i.video.profondita().map(|b| format!("{b} bit")).collect(),
            Risoluzione => i.risoluzioni(c).map(|(w, h)| format!("{w}×{h}")).collect(),
            Fotogrammi => i.fotogrammi(c).map(|f| format!("{f}p")).collect(),
            Rallentatore => i.riprese(c).map(|f| if f == i.fps { "Spento".into() } else { format!("{f} fps (×{})", f / i.fps) }).collect(),
            CodecAudio => i.codec_audio(c).map(|a| a.nome().into()).collect(),
            Campioni => i.campionamenti(c).map(|h| format!("{},{} kHz", h / 1000, h % 1000 / 100)).collect(),
            BitAudio if !i.audio.ha_bit() => alloc::vec!["del codec".into()],
            BitAudio => i.bit_audio(c).map(|b| if b == 32 { "32 bit virgola mobile".into() } else { format!("{b} bit") }).collect(),
            Canali => alloc::vec!["Mono".into(), "Stereo".into()],
            WavAParte | Posizione => SPENTO.iter().map(|s| String::from(*s)).collect(),
            FormatoFoto => Misura::Formato.fissi().iter().map(|s| String::from(*s)).collect(),
            Ripristina => alloc::vec!["Riporta".into()],
        }
    }
    pub fn scelta(&self, v: Voce) -> usize {
        let (i, c) = (&self.imp, &self.cap);
        use Voce::*;
        let p = match v {
            Contenitore => i.contenitori(c).position(|k| k == i.contenitore),
            Codec => i.codec_video(c).position(|k| k == i.video),
            Bit => i.video.profondita().position(|b| b == i.bit),
            Risoluzione => i.risoluzioni(c).position(|r| r == i.ris),
            Fotogrammi => i.fotogrammi(c).position(|f| f == i.fps),
            Rallentatore => i.riprese(c).position(|f| f == i.ripresa),
            CodecAudio => i.codec_audio(c).position(|a| a == i.audio),
            Campioni => i.campionamenti(c).position(|h| h == i.hz),
            BitAudio => i.bit_audio(c).position(|b| b == i.bit_audio),
            Canali => Some(i.canali as usize - 1),
            WavAParte => Some(i.wav_a_parte as usize),
            Posizione => Some(self.posizione as usize),
            FormatoFoto => Some(self.indice(Misura::Formato)),
            Ripristina => Some(0),
        };
        p.unwrap_or(0)
    }
    pub fn valore_voce(&self, v: Voce) -> String {
        self.opzioni(v).get(self.scelta(v)).cloned().unwrap_or_default()
    }
    fn scegli(&mut self, v: Voce, n: usize) {
        let c = self.cap;
        let i = &mut self.imp;
        use Voce::*;
        match v {
            Contenitore => i.contenitore = i.contenitori(&c).nth(n).unwrap_or(i.contenitore),
            Codec => i.video = i.codec_video(&c).nth(n).unwrap_or(i.video),
            Bit => i.bit = i.video.profondita().nth(n).unwrap_or(i.bit),
            Risoluzione => i.ris = i.risoluzioni(&c).nth(n).unwrap_or(i.ris),
            Fotogrammi => {
                i.fps = i.fotogrammi(&c).nth(n).unwrap_or(i.fps);
                i.ripresa = i.fps;
            }
            Rallentatore => i.ripresa = i.riprese(&c).nth(n).unwrap_or(i.ripresa),
            CodecAudio => i.audio = i.codec_audio(&c).nth(n).unwrap_or(i.audio),
            Campioni => i.hz = i.campionamenti(&c).nth(n).unwrap_or(i.hz),
            BitAudio => i.bit_audio = i.bit_audio(&c).nth(n).unwrap_or(i.bit_audio),
            Canali => i.canali = n as u8 + 1,
            WavAParte => i.wav_a_parte = n == 1,
            Posizione => self.posizione = n == 1,
            FormatoFoto => self.idx[Misura::Formato as usize] = n as u8,
            Ripristina => {
                let cap = self.cap;
                *self = Fotocamera { m: self.m, modo: self.modo, pro: self.pro, pag: Pagina::Menu, scheda: 3, nelle_voci: true, ..Fotocamera::new(cap) };
                self.nota = "Tutto su Auto".into();
            }
        }
        self.imp.aggiusta(&c);
    }

    /// Ora del sistema in ms: vero se il tempo di registrazione a schermo è cambiato.
    pub fn set_now(&mut self, ms: u32) -> bool {
        let prima = self.durata() / 1000;
        self.ora = ms;
        if let Some(t) = self.attesa {
            let resto = t.saturating_sub(ms).div_ceil(1000);
            if resto == 0 {
                self.attesa = None;
                self.foto();
            } else {
                self.nota = format!("Scatto tra {resto} s");
            }
            return true;
        }
        if self.raffica.0 > 0 && ms >= self.raffica.1 {
            let resto = self.raffica.0 - 1;
            self.foto();
            self.raffica = (resto, ms + 125);
            return true;
        }
        self.rec.is_some() && self.durata() / 1000 != prima
    }

    /// Una foto ora: il primo scatto della raffica (8 foto, una ogni 125 ms) se è accesa.
    fn foto(&mut self) {
        self.n += 1;
        let ext = ["jpg", "dng", "dng"][self.indice(Formato)];
        let nome = format!("FOTO_{:04}.{ext}", self.n);
        self.nota = format!("Salvata {nome}");
        self.eventi.push(Evento::Foto(nome));
        if self.raffica.0 == 0 && self.valore(Raffica) == "Acceso" {
            self.raffica = (7, self.ora + 125);
        }
    }
    pub fn durata(&self) -> u32 {
        self.rec.map_or(0, |t| self.ora.wrapping_sub(t))
    }

    /// Scatta (foto) o avvia/ferma la registrazione (video).
    pub fn scatta(&mut self) {
        match (self.modo, self.rec) {
            // Autoscatto: il primo tocco conta i secondi, il secondo annulla.
            (Modo::Foto, _) if self.attesa.take().is_some() => self.nota = "Autoscatto annullato".into(),
            (Modo::Foto, _) => match self.valore(Timer).trim_end_matches(" s").parse::<u32>() {
                Ok(s) => {
                    self.attesa = Some(self.ora + s * 1000);
                    self.nota = format!("Scatto tra {s} s");
                }
                Err(_) => self.foto(),
            },
            (Modo::Video, None) => {
                self.n += 1;
                self.rec = Some(self.ora);
                self.eventi.push(Evento::Inizio(format!("VIDEO_{:04}.{}", self.n, self.imp.contenitore.estensione())));
            }
            (Modo::Video, Some(_)) => {
                let d = self.durata();
                self.rec = None;
                let nome = format!("VIDEO_{:04}.{}", self.n, self.imp.contenitore.estensione());
                self.nota = format!("Salvato {nome}");
                self.eventi.push(Evento::Fine(nome, d));
            }
        }
    }

    /// Un tasto (codici di `haiku-testo`): `Some(dati cambiati)` se usato.
    pub fn key(&mut self, k: u32) -> Option<bool> {
        let used = if k & K_SYS != 0 {
            let f = |s: u32, n: u32| (k >> s & n) as i32;
            if k & SYS_FONT != 0 {
                (self.m.adv64, self.m.lh, self.m.fs) = (f(12, 0xFFF), f(6, 63), f(0, 63));
            } else if k & SYS_WHEEL == 0 {
                (self.m.w, self.m.h) = (f(12, 0xFFF), f(0, 0xFFF));
            }
            true
        } else if k & K_MENU != 0 {
            self.menu(k as u16)
        } else if k & K_CLICK != 0 {
            let (x, y) = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
            let hit = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).map(|h| h.1);
            hit.is_some_and(|c| self.tocco(c))
        } else {
            self.press(k)
        };
        used.then(|| core::mem::take(&mut self.dirty))
    }

    /// Voci del ☰ (id della dichiarazione).
    pub fn menu(&mut self, id: u16) -> bool {
        match id {
            1 => self.scatta(),
            2 => self.cambia_modo(),
            3 => self.pro = !self.pro,
            4 => self.vai(Pagina::Big6),
            5 => self.vai(Pagina::Fn),
            6 => self.vai(Pagina::Menu),
            _ => return false,
        }
        true
    }

    fn cambia_modo(&mut self) {
        if self.rec.is_none() {
            self.modo = if self.modo == Modo::Foto { Modo::Video } else { Modo::Foto };
            self.cur = self.cur.min(11);
        }
    }

    fn vai(&mut self, p: Pagina) {
        self.pro = true;
        self.lista = None;
        self.pag = if self.pag == p { Pagina::Ripresa } else { p };
        self.cur = 0;
    }

    fn press(&mut self, k: u32) -> bool {
        self.nota.clear();
        // Spazio scatta sempre; la lettera apre le pagine di Pro anche da fuori.
        match k {
            32 => {
                self.scatta();
                return true;
            }
            9 => {
                self.cambia_modo();
                return true;
            }
            0x70 | 0x50 => {
                self.pro = !self.pro;
                self.pag = Pagina::Ripresa;
                self.lista = None;
                return true;
            }
            0x62 | 0x42 => {
                self.vai(Pagina::Big6);
                return true;
            }
            0x66 | 0x46 => {
                self.vai(Pagina::Fn);
                return true;
            }
            0x6D | 0x4D => {
                self.vai(Pagina::Menu);
                return true;
            }
            _ => {}
        }
        if let Some((l, r)) = self.lista {
            let n = match l {
                Lista::Misura(m) => self.valori(m).len(),
                Lista::Voce(v) => self.opzioni(v).len(),
            };
            match k {
                K_UP => self.lista = Some((l, r.saturating_sub(1))),
                K_DOWN => self.lista = Some((l, (r + 1).min(n.saturating_sub(1)))),
                13 => {
                    match l {
                        Lista::Misura(m) => self.imposta(m, r),
                        Lista::Voce(v) => self.scegli(v, r),
                    }
                    self.lista = None;
                }
                27 => self.lista = None,
                _ => return false,
            }
            return true;
        }
        if !self.pro || self.pag == Pagina::Ripresa {
            return match k {
                13 => {
                    self.scatta();
                    true
                }
                K_LEFT | K_RIGHT => {
                    self.cambia_modo();
                    true
                }
                K_DOWN if self.pro => {
                    self.vai(Pagina::Big6);
                    true
                }
                _ => false,
            };
        }
        let cols = if self.pag == Pagina::Big6 { 3 } else { 6 };
        let tot = if self.pag == Pagina::Big6 { 6 } else { 12 };
        match (self.pag, k) {
            (_, 27) if self.pag != Pagina::Menu || !self.nelle_voci => self.pag = Pagina::Ripresa,
            (Pagina::Menu, 27) => self.nelle_voci = false,
            (Pagina::Menu, K_UP) if self.nelle_voci => self.voce = self.voce.saturating_sub(1),
            (Pagina::Menu, K_DOWN) if self.nelle_voci => self.voce = (self.voce + 1).min(voci(self.scheda).len() - 1),
            (Pagina::Menu, K_UP) => self.scheda = self.scheda.saturating_sub(1),
            (Pagina::Menu, K_DOWN) => self.scheda = (self.scheda + 1).min(SCHEDE.len() - 1),
            (Pagina::Menu, K_RIGHT | 13) if !self.nelle_voci => (self.nelle_voci, self.voce) = (true, 0),
            (Pagina::Menu, K_LEFT) => self.nelle_voci = false,
            (Pagina::Menu, 13) => {
                let v = voci(self.scheda)[self.voce];
                self.lista = Some((Lista::Voce(v), self.scelta(v)));
            }
            (_, K_LEFT) => self.cur = self.cur.saturating_sub(1),
            (_, K_RIGHT) => self.cur = (self.cur + 1).min(tot - 1),
            (_, K_UP) => self.cur = self.cur.saturating_sub(cols),
            (_, K_DOWN) if self.cur + cols < tot => self.cur += cols,
            (Pagina::Big6 | Pagina::Fn, 13) => {
                let m = if self.pag == Pagina::Big6 { self.big6()[self.cur] } else { self.fn12()[self.cur] };
                self.lista = Some((Lista::Misura(m), self.indice(m)));
            }
            _ => return false,
        }
        true
    }
}
