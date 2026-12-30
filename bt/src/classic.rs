//! Bluetooth classico: cuffie e casse, tastiere, mouse e gamepad. Un collegamento porta canali L2CAP; su questi i
//! cartellini (SDP), il suono (A2DP: AVDTP su due canali, comandi e pacchetti), i tasti col volume (AVRCP) e i
//! rapporti degli ingressi (HID, comandi e rapporti). A ciò che l'altro chiede si
//! risponde subito (`Link::hear`); ciò che vogliamo noi è la procedura `Link::play`, che si legge dall'alto in
//! basso. I pacchetti del suono li fa e li manda chi ha `Sound`: di qui non passano. Il microfono è in `voice.rs`.
//!
//! La musica va in AAC a chi lo sa leggere, se no in SBC. Fuori: gli altri codec, il computer come cassa di un telefono.
use alloc::{string::String, vec, vec::Vec};
use core::convert::Infallible;
use core::future::{poll_fn, Future};
use core::pin::pin;

use haiku_gamepad::Out;

use crate::host::{kind_of, Bond, Link, Shared, Step, Tell, What, Why, FORGOT, LOST, PERSON_MS, REPLY_MS, SILENT, WAIT};
use crate::input::Map;
use crate::voice::{record, Phone, RFCOMM};
use crate::{op, sdp};

const SIGNAL: u16 = 1;
pub(crate) const SDP: u16 = 1;
const CONTROL: u16 = 0x11;
const REPORTS: u16 = 0x13;
const AVCTP: u16 = 0x17;
const AVDTP: u16 = 0x19;
/// Il messaggio più lungo che prendiamo su un canale.
const MTU: u16 = 672;
/// Quanto si lascia a chi si è collegato da sé per aprire i canali, prima di farlo noi.
pub(crate) const POLITE_MS: u64 = 2_000;
/// Dall'ultimo pacchetto di musica alla domanda di fermarsi.
const HUSH_MS: u64 = 20;
const REFUSED: Why = "ha rifiutato il suono";
const NOT_SOUND: Why = "non ha un'uscita per la musica";
const UNKNOWN: Why = "non sappiamo ancora usarlo";

/// Dove mandare il suono, e com'è fatto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    pub handle: u16,
    /// Il canale, e il messaggio più lungo che accetta.
    pub cid: u16,
    pub mtu: usize,
    pub codec: Codec,
}

/// Come si comprime, coi byte di A2DP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// Frequenza e canali, blocchi e bande, bit (uguali).
    Sbc([u8; 4]),
    /// Tipo, frequenze (dodici bit) e canali, bit al secondo al massimo (ventitré, il primo dice se possono variare).
    Aac([u8; 6]),
}

/// Ciò che sappiamo fare: ogni codec ha la sua sorgente, numerata da 1. L'AAC fino a 320 kbit/s.
const OURS: [Codec; 2] = [Codec::Sbc([0x3F, 0xF5, 2, 53]), Codec::Aac([0xC0, 0x01, 0x8C, 0x84, 0xE2, 0x00])];

/// Un tasto delle cuffie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Suona o pausa: loro non sanno sempre a che punto siamo, chi riceve inverte.
    Play,
    Stop,
    Next,
    Previous,
    Louder,
    Softer,
    Mute,
}

pub(crate) struct Chan {
    psm: u16,
    /// Il numero del canale da noi e da lui (0: non ancora).
    mine: u16,
    pub his: u16,
    mtu: usize,
    /// Condizioni accettate: le sue da noi, le nostre da lui.
    agreed: (bool, bool),
    /// Chiesto da lui prima della cifratura: il numero della domanda.
    held: Option<u8>,
}

impl Chan {
    fn up(&self) -> bool {
        self.agreed == (true, true)
    }
}

/// Il flusso del suono, come lo vede AVDTP.
#[derive(Clone, Copy, PartialEq)]
struct Stream {
    /// La sua uscita.
    seid: u8,
    codec: Codec,
    open: bool,
    playing: bool,
    /// Sta per fermarsi, o si è fermato: non deve partire più niente.
    hush: bool,
}

#[derive(Default)]
pub(crate) struct Classic {
    chans: Vec<Chan>,
    cid: u16,
    id: u8,
    label: u8,
    /// Che cosa sembra; e quanti codici di fabbrica si sono provati.
    pub what: What,
    pins: u8,
    /// Chiave, schermo dell'altro (3: niente), esito della prova delle chiavi, byte della chiave di cifratura.
    pub key: Option<[u8; 16]>,
    pub io: u8,
    pub auth: Option<u8>,
    pub size: Option<u8>,
    /// Comandi HCI da mandare.
    pub asks: Vec<(u16, Vec<u8>)>,
    stream: Option<Stream>,
    /// Qualcuno suona; prima di quest'ora non si insiste.
    pub want: bool,
    pub retry: u64,
    /// Ritardo detto da lui, in decimi di millisecondo.
    pub late: Option<u16>,
    pub keys: Vec<Key>,
    /// Quando aprire noi il canale dei tasti; e se gli si è già chiesto del volume.
    dial: Option<u64>,
    greeted: bool,
    /// Volume delle cuffie (0-127), se si comanda da qui.
    pub volume: Option<u8>,
    /// Vuole sapere quando si suona o si smette: l'etichetta della sua domanda, e che cosa gli si è detto.
    tell: Option<(u8, u8)>,
    pub phone: Phone,
}

impl Classic {
    fn id(&mut self) -> u8 {
        self.id = self.id.max(1).wrapping_add(1).max(1);
        self.id
    }
    pub fn chan(&mut self, mine: u16) -> Option<&mut Chan> {
        self.chans.iter_mut().find(|c| c.mine == mine)
    }
    /// Il canale aperto numero `n` di questo servizio.
    pub fn open(&self, psm: u16, n: usize) -> Option<&Chan> {
        self.chans.iter().filter(|c| c.psm == psm).nth(n).filter(|c| c.up())
    }
    /// Il servizio ha un canale, anche se non ancora aperto.
    pub fn has(&self, psm: u16) -> bool {
        self.chans.iter().any(|c| c.psm == psm)
    }
    fn add(&mut self, psm: u16, his: u16) -> &mut Chan {
        self.cid = if self.cid == 0 || self.cid > 0xFFF { 0x40 } else { self.cid + 1 };
        self.chans.push(Chan { psm, mine: self.cid, his, mtu: MTU as usize, agreed: (false, false), held: None });
        self.chans.last_mut().unwrap()
    }
    pub fn sound(&self, handle: u16) -> Option<Sound> {
        let s = self.stream.filter(|s| s.open)?;
        self.open(AVDTP, 1).map(|c| Sound { handle, cid: c.his, mtu: c.mtu, codec: s.codec })
    }
    pub fn playing(&self) -> bool {
        self.stream.is_some_and(|s| s.playing)
    }
    /// Prende ciò che le si manda.
    pub fn hears(&self) -> bool {
        self.stream.is_some_and(|s| s.playing && !s.hush)
    }
}

fn u16le(m: &[u8], i: usize) -> u16 {
    m.get(i..i + 2).map_or(0, |x| u16::from_le_bytes([x[0], x[1]]))
}

pub(crate) fn u16be(m: &[u8], i: usize) -> u16 {
    u16le(m, i).swap_bytes()
}

impl Shared {
    /// Un comando L2CAP.
    fn signal(&mut self, code: u8, id: u8, words: &[u16]) {
        let mut m = vec![code, id];
        m.extend_from_slice(&(words.len() as u16 * 2).to_le_bytes());
        m.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        self.out.push_back((SIGNAL, m));
    }

    /// Le nostre condizioni per il canale `mine`: quanto può essere lungo un messaggio.
    fn configure(&mut self, his: u16) {
        let id = self.classic.id();
        self.signal(4, id, &[his, 0, 0x0201, MTU]);
    }

    /// Comandi L2CAP: aprire, accordarsi, chiudere.
    fn signals(&mut self, mut m: &[u8]) {
        while m.len() >= 4 {
            let (code, id, n) = (m[0], m[1], u16le(m, 2) as usize);
            let Some(p) = m.get(4..4 + n) else { return };
            m = &m[4 + n..];
            let (a, b) = (u16le(p, 0), u16le(p, 2));
            match code {
                2 if n >= 4 => {
                    let secure = self.crypt == Some(0);
                    let c = &mut self.classic;
                    let n = c.chans.iter().filter(|c| c.psm == a).count();
                    // Per il suono: un canale di comandi, poi quello dei pacchetti.
                    let ok = match a {
                        SDP => n < 4,
                        AVCTP | RFCOMM => n == 0,
                        AVDTP => n == 0 || n == 1 && c.stream.is_some_and(|s| s.open),
                        // Un ingresso, o chi ancora non si sa.
                        CONTROL | REPORTS => n == 0 && c.what != What::Sound,
                        _ => false,
                    };
                    if !ok {
                        self.signal(3, id, &[0, b, if matches!(a, SDP | AVCTP | AVDTP | RFCOMM) { 4 } else { 2 }, 0]);
                        continue;
                    }
                    let (hold, c) = (!secure && a != SDP, c.add(a, b));
                    let mine = c.mine;
                    c.held = hold.then_some(id);
                    self.signal(3, id, &[mine, b, hold as u16, hold as u16]);
                    if !hold {
                        self.configure(b);
                    }
                }
                3 if n >= 6 => {
                    let result = u16le(p, 4);
                    if result == 0 && self.classic.chan(b).map(|c| c.his = a).is_some() {
                        self.configure(a);
                    } else if result > 1 {
                        self.classic.chans.retain(|c| c.mine != b);
                    }
                }
                4 if n >= 4 => {
                    let Some(c) = self.classic.chan(a) else {
                        self.signal(1, id, &[2, a, 0]);
                        continue;
                    };
                    let (his, mut o, mut bad) = (c.his, &p[4..], None);
                    while let [t, len, rest @ ..] = o {
                        let Some(v) = rest.get(..*len as usize) else { break };
                        match t & 0x7F {
                            1 if v.len() == 2 => c.mtu = u16le(v, 0).max(48) as usize,
                            // Ritrasmissioni o flusso: solo il modo di base.
                            4 if v.first() != Some(&0) => bad = Some((1, [&[4, 9][..], &[0; 9]].concat())),
                            1..=7 => {}
                            _ if t & 0x80 == 0 => bad = Some((3, vec![*t])),
                            _ => {}
                        }
                        o = &rest[*len as usize..];
                    }
                    let (more, result) = (b & 1, bad.as_ref().map_or(0, |b| b.0));
                    c.agreed.0 |= more == 0 && result == 0;
                    let extra = bad.map_or(Vec::new(), |b| b.1);
                    let mut m = vec![5, id];
                    m.extend_from_slice(&(6 + extra.len() as u16).to_le_bytes());
                    [his, more, result].iter().for_each(|w| m.extend_from_slice(&w.to_le_bytes()));
                    m.extend_from_slice(&extra);
                    self.out.push_back((SIGNAL, m));
                }
                5 if n >= 6 => match u16le(p, 4) {
                    0 => {
                        if let Some(c) = self.classic.chan(a) {
                            c.agreed.1 = true;
                        }
                    }
                    4 => {}
                    _ => self.hang(a),
                },
                6 if n >= 4 => {
                    self.signal(7, id, &[a, b]);
                    self.lost(a);
                }
                7 if n >= 4 => self.lost(b),
                8 => self.out.push_back((SIGNAL, [&[9, id, n as u8, (n >> 8) as u8], p].concat())),
                // Che cosa sappiamo fare in più: niente.
                10 if a == 2 => self.signal(11, id, &[2, 0, 0, 0]),
                10 => self.signal(11, id, &[a, 1]),
                1 | 9 | 11 => {}
                _ => self.signal(1, id, &[0]),
            }
        }
    }

    /// Chiede un canale: il suo numero.
    fn dial(&mut self, psm: u16) -> u16 {
        let (id, mine) = (self.classic.id(), self.classic.add(psm, 0).mine);
        self.signal(2, id, &[psm, mine]);
        mine
    }

    /// Chiude un canale.
    pub(crate) fn hang(&mut self, mine: u16) {
        let id = self.classic.id();
        if let Some(his) = self.classic.chan(mine).map(|c| c.his) {
            self.signal(6, id, &[his, mine]);
        }
        self.lost(mine);
    }

    /// Un canale non c'è più: senza uno dei suoi due il flusso è finito.
    fn lost(&mut self, mine: u16) {
        let c = &mut self.classic;
        if c.chans.iter().any(|x| x.mine == mine && x.psm == AVDTP) {
            c.stream = None;
        }
        if c.chans.iter().any(|x| x.mine == mine && x.psm == RFCOMM) {
            c.phone.reset();
        }
        c.greeted &= !c.chans.iter().any(|x| x.mine == mine && x.psm == AVCTP);
        c.chans.retain(|x| x.mine != mine);
    }

    /// La cifratura è accesa: si risponde a chi aspettava.
    fn admit(&mut self) {
        let held: Vec<_> = self.classic.chans.iter_mut().filter_map(|c| Some((c.held.take()?, c.mine, c.his))).collect();
        for (id, mine, his) in held {
            self.signal(3, id, &[mine, his, 0, 0]);
            self.configure(his);
        }
    }

    /// Un messaggio sul canale `mine`.
    fn channel(&mut self, mine: u16, m: &[u8]) {
        let Some(c) = self.classic.chan(mine).filter(|c| c.up()) else { return };
        let (psm, his, mtu) = (c.psm, c.his, c.mtu);
        let first = self.classic.open(psm, 0).is_some_and(|c| c.mine == mine);
        let reply = match psm {
            // La risposta a una domanda nostra.
            SDP if matches!(m[0], 1 | 3 | 5 | 7) => {
                self.classic.phone.card = Some(m.to_vec());
                None
            }
            SDP => card(m, mtu),
            // Prima che la cifratura sia accesa non si ascolta nessuno.
            REPORTS if self.crypt == Some(0) && m.first() == Some(&0xA1) => {
                let (id, r) = match self.inputs.maps.first().map(Map::numbered) {
                    None => return,
                    Some(true) => (m.get(1).copied().unwrap_or(0), m.get(2..).unwrap_or(&[])),
                    Some(false) => (0, &m[1..]),
                };
                match &mut self.game {
                    Some(g) => _ = g.report(&m[1..]),
                    None => self.inputs.read(0, id, r, &mut self.input),
                }
                None
            }
            // Un rapporto chiesto (`Out::Get`).
            CONTROL if self.crypt == Some(0) && m[0] == 0xA3 => {
                self.game.iter_mut().for_each(|g| g.answer(&m[1..]));
                None
            }
            RFCOMM => {
                self.serial(mine, m);
                None
            }
            AVCTP => self.avctp(m),
            AVDTP if first => match m {
                // A pezzi non serve a nessuno di quelli che ci interessano.
                [h, _, ..] if h & 0xC != 0 => None,
                [h, sig, p @ ..] if h & 3 == 0 => Some(self.avdtp(*h, sig & 0x3F, p)),
                _ => {
                    if self.inbox.len() < 16 {
                        self.inbox.push_back((mine, m.to_vec()));
                    }
                    None
                }
            },
            _ => None,
        };
        if let Some(r) = reply {
            self.out.push_back((his, r));
        }
    }

    /// Un comando AVDTP a noi, che siamo una sorgente per codec (`OURS`): la risposta.
    fn avdtp(&mut self, h: u8, sig: u8, p: &[u8]) -> Vec<u8> {
        let (now, open) = (self.now, self.classic.open(AVDTP, 1).is_some());
        let c = &mut self.classic;
        let yes = |more: &[u8]| [&[h | 2, sig], more].concat();
        let no = |more: &[u8]| [&[h | 3, sig], more].concat();
        // La sorgente di cui parla; e se è quella del flusso che c'è.
        let which = p.first().and_then(|s| OURS.iter().find(|c| c.id() == s >> 2));
        let ours = which.is_some_and(|w| c.stream.is_none_or(|s| s.codec.id() == w.id()));
        match (sig, &mut c.stream) {
            (1, s) => yes(&OURS.iter().rev().flat_map(|c| [c.id() << 2 | (s.is_some() as u8) << 1, 0]).collect::<Vec<u8>>()),
            (2 | 12, _) if which.is_some() => {
                let all: &[u8] = if sig == 12 { &[8, 0] } else { &[] };
                yes(&[&[1, 0], &which.unwrap().bytes()[..], all].concat())
            }
            (3, None) if ours && p.len() >= 2 => match codec(&p[2..]).filter(|c| c.id() == p[0] >> 2 && c.sound()) {
                Some(codec) => {
                    let codec = match codec {
                        Codec::Sbc(s) => Codec::Sbc([s[0], s[1], s[3].min(53), s[3].min(53)]),
                        aac => aac,
                    };
                    c.stream = Some(Stream { seid: p[1] >> 2, codec, open: false, playing: false, hush: false });
                    yes(&[])
                }
                None => no(&[7, 0x29]),
            },
            (3, _) => no(&[0, 0x13]),
            (4, Some(s)) if ours => yes(&[&[1, 0], &s.codec.bytes()[..]].concat()),
            (6, Some(s)) if ours && !s.open => {
                s.open = true;
                yes(&[])
            }
            (7, Some(s)) if ours && open => {
                (s.playing, s.hush) = (true, false);
                yes(&[])
            }
            (7, _) => no(&[p.first().copied().unwrap_or(0), 0x31]),
            (9, Some(s)) if ours && s.playing => {
                // L'ha voluto lui (una telefonata, un altro dispositivo): non si insiste subito.
                s.playing = false;
                c.retry = now + 5_000;
                yes(&[])
            }
            (9, _) => no(&[p.first().copied().unwrap_or(0), 0x31]),
            (8 | 10, s) if ours => {
                *s = None;
                yes(&[])
            }
            (13, _) if ours && p.len() >= 3 => {
                c.late = Some(u16be(p, 1));
                yes(&[])
            }
            (1..=13, _) => no(&[0x31]),
            _ => vec![h | 1, sig],
        }
    }

    /// Tasti e volume: AV/C dentro AVCTP.
    fn avctp(&mut self, m: &[u8]) -> Option<Vec<u8>> {
        let [h, p0, p1, kind, sub, opcode, d @ ..] = m else { return None };
        if h & 0xC != 0 {
            return None;
        }
        if [*p0, *p1] != [0x11, 0x0E] {
            return (h & 2 == 0).then(|| vec![h | 3, *p0, *p1]);
        }
        let vendor = *opcode == 0 && d.len() >= 7 && d[..3] == [0, 0x19, 0x58];
        if h & 2 != 0 {
            // Una sua risposta: sa dire il volume, eccolo, o è cambiato.
            if vendor && matches!(kind, 0x09 | 0x0C | 0x0D | 0x0F) {
                match (d[3], &d[7..]) {
                    (0x10, [3, _, list @ ..]) if list.contains(&0x0D) => self.watch(),
                    (0x31, [0x0D, v, ..]) => {
                        self.classic.volume = Some(v & 0x7F);
                        // Detto una volta: per il prossimo cambio si chiede di nuovo.
                        if *kind == 0x0D {
                            self.watch();
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }
        let answer = |kind: u8, d: &[u8]| Some([&[h | 2, 0x11, 0x0E, kind, *sub, *opcode], d].concat());
        match (*opcode, d) {
            (0x7C, [k, ..]) => {
                let key = match k & 0x7F {
                    0x44 | 0x46 => Key::Play,
                    0x45 => Key::Stop,
                    0x4B => Key::Next,
                    0x4C => Key::Previous,
                    0x41 => Key::Louder,
                    0x42 => Key::Softer,
                    0x43 => Key::Mute,
                    _ => return answer(8, d),
                };
                if k & 0x80 == 0 && self.classic.keys.len() < 16 {
                    self.classic.keys.push(key);
                }
                answer(9, d)
            }
            (0x30, _) => answer(0x0C, &[7, 0x48, 0, 0x19, 0x58]),
            (0x31, _) => answer(0x0C, &[7, 0x48, 0xFF, 0xFF, 0xFF]),
            (0, _) if vendor => {
                let reply = |kind, pdu: u8, d: &[u8]| answer(kind, &[&[0, 0x19, 0x58, pdu, 0, 0, d.len() as u8], d].concat());
                let playing = self.classic.want as u8;
                match (d[3], &d[7..]) {
                    (0x10, [2, ..]) => reply(0x0C, 0x10, &[2, 1, 0, 0x19, 0x58]),
                    (0x10, [3, ..]) => reply(0x0C, 0x10, &[3, 1, 1]),
                    (0x30, _) => reply(0x0C, 0x30, &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 2 - playing]),
                    (0x31, [1, ..]) => {
                        self.classic.tell = Some((*h, 2 - playing));
                        reply(0x0F, 0x31, &[1, 2 - playing])
                    }
                    (p, _) => reply(0x0A, p, &[0]),
                }
            }
            _ => answer(8, d),
        }
    }

    /// Un messaggio AVRCP nostro (`kind` 0 fai, 1 dimmi, 3 avvisami), sul canale dei tasti.
    pub(crate) fn avrcp(&mut self, kind: u8, pdu: u8, d: &[u8]) {
        let c = &mut self.classic;
        c.label = (c.label + 1) & 15;
        let (h, Some(his)) = (c.label << 4, c.open(AVCTP, 0).map(|c| c.his)) else { return };
        self.out.push_back((his, [&[h, 0x11, 0x0E, kind, 0x48, 0, 0, 0x19, 0x58, pdu, 0, 0, d.len() as u8], d].concat()));
    }

    fn watch(&mut self) {
        self.avrcp(3, 0x31, &[0x0D, 0, 0, 0, 0]);
    }

    /// Il volume delle cuffie, se lo sanno prendere.
    pub fn set_volume(&mut self, v: u8) {
        if self.classic.volume.is_some_and(|x| x != v & 0x7F) {
            self.classic.volume = Some(v & 0x7F);
            if self.classic.phone.link.is_some() { self.louder() } else { self.avrcp(0, 0x50, &[v & 0x7F]) }
        }
    }
}

/// Il codec in un elenco di capacità AVDTP; `None` se non è audio che sappiamo fare.
fn codec(mut p: &[u8]) -> Option<Codec> {
    while let [t, n, rest @ ..] = p {
        match (*t, rest.get(..*n as usize)?) {
            (7, [0, 0, sbc @ ..]) => return Some(Codec::Sbc(sbc.get(..4)?.try_into().ok()?)),
            (7, [0, 2, aac @ ..]) => return Some(Codec::Aac(aac.get(..6)?.try_into().ok()?)),
            _ => p = &rest[*n as usize..],
        }
    }
    None
}

/// Il primo di questi bit che c'è.
fn first<const N: usize>(v: u8, of: [u8; N]) -> Option<u8> {
    of.into_iter().find(|b| v & b != 0)
}

impl Codec {
    /// Il numero della nostra sorgente che lo fa.
    fn id(&self) -> u8 {
        1 + matches!(self, Codec::Aac(_)) as u8
    }

    /// Come sta in un elenco di capacità.
    fn bytes(&self) -> Vec<u8> {
        match self {
            Codec::Sbc(b) => [&[7, 6, 0, 0], &b[..]].concat(),
            Codec::Aac(b) => [&[7, 8, 0, 2], &b[..]].concat(),
        }
    }

    /// Una scelta che sappiamo suonare: una cosa per tipo; in SBC otto bande e divisione «loudness».
    fn sound(&self) -> bool {
        match *self {
            Codec::Sbc(c) => [c[0] >> 4, c[0] & 15, c[1] >> 4].iter().all(|b| b.count_ones() == 1) && c[1] & 15 == 5 && (2..=c[3]).contains(&c[2]),
            Codec::Aac(c) => c[0] & 0xC0 != 0 && c[1].count_ones() + (c[2] >> 4).count_ones() == 1 && (c[1] & 1 != 0 || c[2] & 0x80 != 0) && matches!(c[2] & 15, 4 | 8),
        }
    }

    /// Il meglio fra ciò che sa leggere: 44,1 kHz (o 48) e stereo. In SBC congiunto, a blocchi lunghi e qualità alta.
    fn best(self) -> Option<Codec> {
        let c = match self {
            Codec::Sbc(c) => {
                let (rate, mode, blocks) = (first(c[0], [0x20, 0x10, 0x40, 0x80])?, first(c[0], [1, 2, 4, 8])?, first(c[1], [0x10, 0x20, 0x40, 0x80])?);
                let top = match (mode < 4, rate == 0x10) {
                    (true, false) => 53,
                    (true, true) => 51,
                    (false, false) => 31,
                    (false, true) => 29,
                };
                let most = c[3].min(top);
                if c[1] & 5 != 5 || c[2] > most {
                    return None;
                }
                Codec::Sbc([rate | mode, blocks | 5, most, most])
            }
            Codec::Aac(c) => {
                let rate = if c[1] & 1 != 0 { [1, 0] } else { [0, c[2] & 0x80] };
                // Chi non dice quanti bit prende, o ne dice troppo pochi, prende i nostri.
                let most = u32::from_be_bytes([0, c[3] & 0x7F, c[4], c[5]]);
                let [_, b @ ..] = if most < 64_000 { 320_000 } else { most.min(320_000) }.to_be_bytes();
                Codec::Aac([first(c[0], [0x80, 0x40])?, rate[0], rate[1] | first(c[2], [4, 8])?, c[3] & 0x80 | b[0], b[1], b[2]])
            }
        };
        c.sound().then_some(c)
    }
}

/// Il nostro cartellino: di ogni servizio gli attributi (numero, valore) e i nomi con cui lo si cerca.
fn records() -> [(Vec<u16>, Vec<(u16, Vec<u8>)>); 4] {
    let rec = |handle: u8, classes: &[u16], psm: u16, proto: u16, ver: u8, profile: u16, pver: u8, does: u8| {
        let uuid = |u: u16| [&[0x19][..], &u.to_be_bytes()].concat();
        let list = |v: &[Vec<u8>]| -> Vec<u8> { seq(&v.concat()) };
        let attrs = vec![
            (0, vec![0x0A, 0, 1, 0, handle]),
            (1, list(&classes.iter().map(|c| uuid(*c)).collect::<Vec<_>>())),
            (4, list(&[list(&[uuid(0x100), vec![9, 0, psm as u8]]), list(&[uuid(proto), vec![9, 1, ver]])])),
            (5, list(&[uuid(0x1002)])),
            (9, list(&[list(&[uuid(profile), vec![9, 1, pver]])])),
            (0x311, vec![9, 0, does]),
        ];
        ([classes, &[0x100, proto, profile, 0x1002]].concat(), attrs)
    };
    [rec(1, &[0x110A], AVDTP, 0x19, 3, 0x110D, 3, 1), rec(2, &[0x110C], AVCTP, 0x17, 4, 0x110E, 5, 1), rec(3, &[0x110E, 0x110F], AVCTP, 0x17, 4, 0x110E, 5, 2), record(4)]
}

pub(crate) fn seq(v: &[u8]) -> Vec<u8> {
    let n = (v.len() as u16).to_be_bytes();
    let head = if v.len() < 256 { &[0x35, n[1]][..] } else { &[0x36, n[0], n[1]] };
    [head, v].concat()
}

/// Un elenco SDP: che cosa contiene, e ciò che viene dopo.
fn list(m: &[u8]) -> Option<(&[u8], &[u8])> {
    let (n, m) = match m {
        [0x35, n, m @ ..] => (*n as usize, m),
        [0x36, a, b, m @ ..] => (u16::from_be_bytes([*a, *b]) as usize, m),
        _ => return None,
    };
    m.split_at_checked(n)
}

/// Risponde a una domanda sul cartellino.
pub(crate) fn card(m: &[u8], mtu: usize) -> Option<Vec<u8>> {
    let (&[pdu, t0, t1, ..], p) = (m, m.get(5..)?) else { return None };
    let reply = |pdu: u8, d: Vec<u8>| Some([&[pdu, t0, t1][..], &(d.len() as u16).to_be_bytes(), &d].concat());
    let answer = (|| {
        // Chi cerca (per nome o per numero), poi quanto al più, quali attributi, da dove si riprende.
        let mut names = Vec::new();
        let (handle, p) = if pdu == 4 {
            (Some(u16be(p, 2)), p.get(4..)?)
        } else {
            let (mut l, rest) = list(p)?;
            while let [t, x @ ..] = l {
                let n = match t {
                    0x19 => 2,
                    0x1A => 4,
                    0x1C => 16,
                    _ => return None,
                };
                names.push(u16be(x.get(..n)?, if n == 2 { 0 } else { 2 }));
                l = &x[n..];
            }
            (None, rest)
        };
        let all = records();
        let found = all.iter().enumerate().filter(|(k, r)| handle.map_or(names.iter().all(|n| r.0.contains(n)), |h| h as usize == k + 1));
        let most = p.get(..2).map(|_| u16be(p, 0) as usize)?;
        if pdu == 2 {
            let ids: Vec<u8> = found.take(most).flat_map(|(k, _)| [0, 1, 0, k as u8 + 1]).collect();
            let n = (ids.len() as u16 / 4).to_be_bytes();
            return reply(3, [&n[..], &n, &ids, &[0]].concat());
        }
        let (want, rest) = list(&p[2..])?;
        let mut ranges = Vec::new();
        let mut w = want;
        while let [t, x @ ..] = w {
            let (a, b, n) = match t {
                9 => (u16be(x, 0), u16be(x, 0), 2),
                0x0A => (u16be(x, 0), u16be(x, 2), 4),
                _ => return None,
            };
            ranges.push(a..=b);
            w = x.get(n..)?;
        }
        let records: Vec<Vec<u8>> = found
            .map(|(_, r)| seq(&r.1.iter().filter(|a| ranges.iter().any(|r| r.contains(&a.0))).flat_map(|a| [&[9][..], &a.0.to_be_bytes(), &a.1].concat()).collect::<Vec<u8>>()))
            .collect();
        let body = match pdu {
            4 => records.into_iter().next()?,
            6 => seq(&records.concat()),
            _ => return None,
        };
        let from = if rest.first() == Some(&2) { u16be(rest, 1) as usize } else { 0 };
        let part = body.get(from..)?;
        let n = part.len().min(most).min(mtu.saturating_sub(10));
        let next = (from + n) as u16;
        let more = if n < part.len() { vec![2, (next >> 8) as u8, next as u8] } else { vec![0] };
        reply(pdu + 1, [&(n as u16).to_be_bytes()[..], &part[..n], &more].concat())
    })();
    answer.or_else(|| reply(1, vec![0, 3]))
}

impl Link {
    /// Un messaggio intero da un classico.
    pub(crate) fn hear(&self, cid: u16, m: &[u8]) {
        let b = &mut *self.b.borrow_mut();
        if cid == SIGNAL { b.signals(m) } else { b.channel(cid, m) }
    }

    /// Un collegamento classico: chiavi, canali, suono. `ours`: l'abbiamo voluto noi.
    pub(crate) async fn play(&self, handle: u16, known: Option<Bond>, name: String, ours: bool) -> Result<Infallible, Why> {
        let new = known.is_none();
        if new {
            self.step(Step::Working);
        }
        self.secure(handle, new, ours).await?;
        self.b.borrow_mut().admit();
        let what = self.b.borrow().classic.what;
        // Le cuffie si riconoscono da lontano; degli altri si chiede. Chi si conosce si sa già.
        let map = match &known {
            Some(b) => b.map.clone(),
            None if what == What::Sound => Vec::new(),
            None => self.services().await?,
        };
        if let Some(m) = Map::new(&map) {
            let mut id = known.as_ref().and_then(|b| b.id);
            if id.is_none() && m.pad() {
                id = self.who().await.ok().flatten();
            }
            return self.hid(m, map, id, name, new, ours).await;
        }
        let (mut music, mut voice) = (pin!(self.music(known, name, ours)), pin!(self.voice(handle)));
        poll_fn(|cx| {
            _ = voice.as_mut().poll(cx);
            music.as_mut().poll(cx)
        })
        .await
    }

    /// Il flusso della musica: lo apre, lo serve, e se finisce lo rifà.
    async fn music(&self, known: Option<Bond>, name: String, mut ours: bool) -> Result<Infallible, Why> {
        let new = known.is_none();
        loop {
            self.stream(ours).await?;
            {
                let b = &mut *self.b.borrow_mut();
                b.ready = Some(What::Sound);
                // I tasti: di solito li apre lui.
                b.classic.dial = Some(b.now + POLITE_MS);
                if let Some(k) = b.classic.key.filter(|_| new && ours) {
                    (b.bond, b.step) = (Some(Bond::classic(self.addr, name.clone(), What::Sound, k, Vec::new(), None)), Some(Step::Done));
                }
            }
            self.serve().await?;
            self.b.borrow_mut().ready = None;
            ours = false;
        }
    }

    /// Un ingresso: i suoi due canali, poi i rapporti arrivano da soli (`Shared::channel`); qui restano le luci.
    async fn hid(&self, m: Map, map: Vec<u8>, id: Option<(u16, u16)>, name: String, new: bool, ours: bool) -> Result<Infallible, Why> {
        let what = kind_of(core::slice::from_ref(&m)).ok_or(UNKNOWN)?;
        {
            let b = &mut *self.b.borrow_mut();
            b.game = haiku_gamepad::Dev::radio(id.unwrap_or_default(), &m.fields, b.player).filter(|_| m.pad());
            b.inputs.maps = vec![m];
        }
        for psm in [CONTROL, REPORTS] {
            // Chi ha chiamato apre lui, di solito; se ha già cominciato lo si lascia finire.
            let has = |b: &mut Shared| b.classic.chans.iter().any(|c| c.psm == psm).then_some(());
            if self.wait(if ours { 0 } else { POLITE_MS }, has).await.is_some() {
                self.wait(REPLY_MS, |b| b.classic.open(psm, 0).map(|_| ())).await.ok_or(SILENT)?;
            } else {
                self.channel(psm).await?;
            }
        }
        {
            let b = &mut *self.b.borrow_mut();
            b.ready = Some(what);
            if new {
                let k = b.classic.key.ok_or("non sa ricordare l'abbinamento")?;
                (b.bond, b.step) = (Some(Bond::classic(self.addr, name, what, k, map, id)), Some(Step::Done));
            }
        }
        let mut lit = 0;
        loop {
            let tell = self.wait(u64::MAX / 2, |b| match b.classic.open(REPORTS, 0) {
                None => Some(None),
                Some(_) if b.leds != lit => Some(Some(Tell::Leds(b.leds))),
                Some(_) => b.game_out().map(|o| Some(Tell::Game(o))),
            });
            let tell = tell.await.flatten().ok_or(LOST)?;
            let b = &mut *self.b.borrow_mut();
            lit = match tell {
                Tell::Leds(on) => on,
                Tell::Game(o) => {
                    let (psm, m) = match o {
                        Out::Send(v) => (REPORTS, [&[0xA2][..], &v].concat()),
                        Out::Get(_, value, ..) => (CONTROL, vec![0x43, value as u8]),
                        Out::Put(_, value, _, v) => (CONTROL, [&[0x50 | (value >> 8) as u8 & 3][..], &v].concat()),
                    };
                    if let Some(his) = b.classic.open(psm, 0).map(|c| c.his) {
                        b.out.push_back((his, m));
                    }
                    continue;
                }
            };
            if let (Some((id, r)), Some(his)) = (b.inputs.maps[0].leds(lit), b.classic.open(REPORTS, 0).map(|c| c.his)) {
                b.out.push_back((his, [&[0xA2, id][..1 + (id != 0) as usize], &r].concat()));
            }
        }
    }

    /// Produttore e modello. Chi non lo dice resta un controller qualunque.
    async fn who(&self) -> Result<Option<(u16, u16)>, Why> {
        let mine = self.channel(SDP).await?;
        let r = self.query(200, mine, sdp::PNP, &[sdp::VENDOR, sdp::PRODUCT, sdp::NUMBERS]).await?;
        self.b.borrow_mut().hang(mine);
        Ok(sdp::who(&r))
    }

    /// Che cosa offre: il descrittore HID, vuoto se suona e basta.
    async fn services(&self) -> Result<Vec<u8>, Why> {
        let mine = self.channel(SDP).await?;
        let hid = self.query(1, mine, sdp::HID, &[sdp::DESCRIPTORS]).await?;
        let map = sdp::descriptor(&hid).filter(|d| Map::new(d).is_some()).unwrap_or(&[]).to_vec();
        let sink = map.is_empty() && sdp::attribute(&self.query(100, mine, sdp::SINK, &[1]).await?, 1).is_some();
        self.b.borrow_mut().hang(mine);
        if map.is_empty() && !sink { Err(UNKNOWN) } else { Ok(map) }
    }

    /// Gli attributi `ids` del servizio `uuid`, a pezzi quanti ne servono.
    async fn query(&self, first: u16, mine: u16, uuid: u16, ids: &[u16]) -> Result<Vec<u8>, Why> {
        let (mut all, mut more) = (Vec::new(), Vec::new());
        for tid in first..first + 64 {
            {
                let b = &mut *self.b.borrow_mut();
                let his = b.classic.chan(mine).map(|c| c.his).ok_or(LOST)?;
                b.classic.phone.card = None;
                b.out.push_back((his, sdp::ask(tid, uuid, ids, &more)));
            }
            let m = self.wait(REPLY_MS, |b| b.classic.chan(mine).map_or(Some(Err(LOST)), |_| None).or_else(|| b.classic.phone.card.take().map(Ok))).await.ok_or(SILENT)??;
            // Un errore vale come «non ce l'ho».
            let Some((p, c)) = sdp::part(tid, &m) else { return Ok(Vec::new()) };
            all.extend_from_slice(p);
            if c.is_empty() || all.len() > 16_384 {
                break;
            }
            more = c.to_vec();
        }
        Ok(all)
    }

    /// Suona e si ferma quando serve, finché il flusso c'è.
    async fn serve(&self) -> Result<(), Why> {
        loop {
            // Il flusso è finito, o qualcuno vuole (o non vuole più) suonare.
            let go = self
                .wait(u64::MAX / 2, |b| {
                    let now = b.now;
                    if b.classic.dial.take_if(|t| now >= *t).is_some() && !b.classic.chans.iter().any(|c| c.psm == AVCTP) {
                        b.dial(AVCTP);
                    }
                    if !b.classic.greeted && b.classic.open(AVCTP, 0).is_some() {
                        b.classic.greeted = true;
                        b.avrcp(1, 0x10, &[3]);
                    }
                    let c = &mut b.classic;
                    if let Some((h, was)) = c.tell.filter(|t| t.1 != 2 - c.want as u8) {
                        c.tell = None;
                        if let Some(his) = c.open(AVCTP, 0).map(|c| c.his) {
                            b.out.push_back((his, vec![h | 2, 0x11, 0x0E, 0x0D, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 2, 1, 3 - was]));
                        }
                    }
                    let c = &b.classic;
                    let Some(s) = c.stream.filter(|s| s.open && c.open(AVDTP, 1).is_some()) else { return Some(None) };
                    // Mentre si ascolta dal microfono la musica tace.
                    let want = c.want && !c.phone.holds(b.now);
                    (s.playing != want && (s.playing || b.now >= c.retry)).then_some(Some((want, s.seid)))
                })
                .await
                .flatten();
            let Some((on, seid)) = go else { return Ok(()) };
            self.b.borrow_mut().classic.stream.iter_mut().for_each(|s| s.hush = !on);
            if !on {
                // Prima finisce di partire ciò che è già in coda: dopo la pausa non deve arrivarle più niente.
                self.wait(HUSH_MS, |_| None::<()>).await;
            }
            let ok = self.ask(if on { 7 } else { 9 }, &[seid << 2]).await?.is_ok();
            let b = &mut *self.b.borrow_mut();
            if let Some(s) = &mut b.classic.stream {
                // Se non vuole fermarsi, da noi il suono finisce lo stesso.
                s.playing = on && ok;
            }
            b.classic.retry = b.now + if ok { 0 } else { 2_000 };
        }
    }

    /// Prova le chiavi (o le fa) e accende la cifratura.
    async fn secure(&self, handle: u16, new: bool, ours: bool) -> Result<(), Why> {
        let [h0, h1] = handle.to_le_bytes();
        let ask = |op, p: Vec<u8>| self.b.borrow_mut().classic.asks.push((op, p));
        // Cuffie e casse che chiamano di solito fanno da sé; una tastiera aspetta noi.
        let done = !ours && self.b.borrow().classic.what == What::Sound && self.wait(POLITE_MS, |b| b.crypt.filter(|c| *c == 0)).await.is_some();
        if !done {
            let status = loop {
                self.b.borrow_mut().classic.auth = Some(WAIT);
                ask(op::AUTHENTICATE, vec![h0, h1]);
                let status = loop {
                    let r = self.wait(PERSON_MS, |b| b.classic.auth.filter(|a| *a != WAIT).map(Ok).or_else(|| b.answer.take().map(Err))).await;
                    match r.ok_or(SILENT)? {
                        Ok(s) => break s,
                        Err(yes) => {
                            if yes {
                                self.step(Step::Working);
                            }
                            ask(if yes { op::CONFIRM } else { op::CONFIRM_NONE }, self.addr.to_vec());
                        }
                    }
                };
                // Il primo codice di fabbrica non era il suo: si prova l'altro.
                if status != 5 || self.b.borrow().classic.pins != 1 {
                    break status;
                }
            };
            match status {
                0 => {}
                // Le due parti si sono mosse insieme: vince lui, e la cifratura arriva.
                0x23 | 0x2A => {}
                5 | 6 if !new => return Err(FORGOT),
                _ if !new => return Err(LOST),
                5 => return Err("il codice non è giusto"),
                _ => return Err("ha rifiutato l'abbinamento"),
            }
            if self.b.borrow().crypt != Some(0) {
                self.b.borrow_mut().crypt = Some(WAIT);
                ask(op::ENCRYPT, vec![h0, h1, 1]);
                match self.wait(REPLY_MS, |b| b.crypt.filter(|c| *c != WAIT)).await.ok_or(SILENT)? {
                    0 => {}
                    _ => return Err("la cifratura non si accende"),
                }
            }
        }
        // Una chiave corta si indovina.
        ask(op::READ_KEY_SIZE, vec![h0, h1]);
        match self.wait(REPLY_MS, |b| b.classic.size).await.ok_or(SILENT)? {
            7.. => Ok(()),
            _ => Err("non sa fare un abbinamento sicuro"),
        }
    }

    /// Apre un canale: il suo numero.
    pub(crate) async fn channel(&self, psm: u16) -> Result<u16, Why> {
        let mine = self.b.borrow_mut().dial(psm);
        match self.wait(REPLY_MS, |b| b.classic.chan(mine).map_or(Some(false), |c| c.up().then_some(true))).await {
            Some(true) => Ok(mine),
            Some(false) => Err(REFUSED),
            None => {
                self.b.borrow_mut().hang(mine);
                Err(SILENT)
            }
        }
    }

    /// Una domanda AVDTP: la risposta, o il motivo del rifiuto.
    async fn ask(&self, sig: u8, p: &[u8]) -> Result<Result<Vec<u8>, u8>, Why> {
        let h = {
            let b = &mut *self.b.borrow_mut();
            let Some(his) = b.classic.open(AVDTP, 0).map(|c| c.his) else { return Err(LOST) };
            b.classic.label = (b.classic.label + 1) & 15;
            let h = b.classic.label << 4;
            b.out.push_back((his, [&[h, sig], p].concat()));
            h
        };
        let m = self
            .wait(REPLY_MS, |b| {
                if b.classic.open(AVDTP, 0).is_none() {
                    return Some(None);
                }
                b.inbox.pop_front().filter(|m| m.1[0] & 0xF0 == h).map(|m| Some(m.1))
            })
            .await
            .ok_or(SILENT)?
            .ok_or(LOST)?;
        Ok(if m[0] & 3 == 2 { Ok(m[2..].to_vec()) } else { Err(m.last().copied().unwrap_or(0)) })
    }

    /// Porta il flusso ad aperto: aspetta che lo faccia lui, o lo fa.
    async fn stream(&self, ours: bool) -> Result<(), Why> {
        let up = |b: &mut Shared| b.classic.stream.filter(|s| s.open && b.classic.open(AVDTP, 1).is_some()).map(|_| ());
        if !ours {
            if self.wait(POLITE_MS, up).await.is_some() {
                return Ok(());
            }
            // Ha cominciato: lo si lascia finire.
            if self.b.borrow().classic.stream.is_some() {
                return self.wait(REPLY_MS, up).await.ok_or(SILENT);
            }
        }
        if self.b.borrow().classic.open(AVDTP, 0).is_none() {
            self.channel(AVDTP).await?;
        }
        let list = self.ask(1, &[]).await?.map_err(|_| REFUSED)?;
        let mut can = Vec::new();
        for s in list.chunks_exact(2) {
            // Un'uscita (cuffie) audio, libera.
            if s[0] & 2 != 0 || s[1] & 0xF8 != 8 {
                continue;
            }
            let seid = s[0] & 0xFC;
            let caps = match self.ask(12, &[seid]).await? {
                Ok(c) => c,
                // Prima del 2007 quella domanda non c'era.
                Err(_) => self.ask(2, &[seid]).await?.unwrap_or_default(),
            };
            if let Some(c) = codec(&caps).and_then(Codec::best) {
                // Se sa dire quanto ritarda, lo dica.
                can.push((c, seid, caps_has(&caps, 8)));
            }
        }
        // L'AAC prima; se lo rifiuta, SBC.
        can.sort_by_key(|c| core::cmp::Reverse(c.0.id()));
        for (i, &(codec, seid, late)) in can.iter().enumerate() {
            let late: &[u8] = if late { &[8, 0] } else { &[] };
            let set = [&[seid, codec.id() << 2, 1, 0], &codec.bytes()[..], late].concat();
            let set = self.ask(3, &set).await?.is_ok();
            if !set && i + 1 < can.len() && self.b.borrow().classic.stream.is_none() {
                continue;
            }
            if !set || self.ask(6, &[seid]).await?.is_err() {
                // Forse intanto l'ha fatto lui.
                let his = self.b.borrow().classic.stream.is_some();
                return if his { self.wait(REPLY_MS, up).await.ok_or(SILENT) } else { Err(REFUSED) };
            }
            self.b.borrow_mut().classic.stream = Some(Stream { seid: seid >> 2, codec, open: true, playing: false, hush: false });
            self.channel(AVDTP).await?;
            return Ok(());
        }
        Err(NOT_SOUND)
    }
}

fn caps_has(mut p: &[u8], what: u8) -> bool {
    while let [t, n, rest @ ..] = p {
        if *t == what {
            return true;
        }
        p = rest.get(*n as usize..).unwrap_or(&[]);
    }
    false
}

/// Le domande delle chiavi, che arrivano dal controller: il comando con cui si risponde. `bond` è la chiave che si
/// sa, `pairing` se è il momento di farne una.
pub(crate) fn secure(code: u8, addr: &[u8; 6], data: &[u8], bond: Option<[u8; 16]>, pairing: bool, b: Option<&mut Shared>, rnd: fn() -> [u8; 32]) -> Option<(u16, Vec<u8>)> {
    let with = |op: u16, more: &[u8]| Some((op, [&addr[..], more].concat()));
    let num = || Some(u32::from_le_bytes(data.get(..4)?.try_into().ok()?));
    match code {
        0x17 => match b.as_ref().and_then(|b| b.classic.key).or(bond.filter(|_| !pairing)) {
            Some(k) => with(op::LINK_KEY_REPLY, &k),
            None => with(op::LINK_KEY_NONE, &[]),
        },
        // Quelli di prima del 2007 vogliono un codice: una tastiera lo scrive, gli altri ne hanno uno di fabbrica.
        0x16 if pairing => {
            let b = b?;
            if matches!(b.classic.what, What::Keyboard | What::Input) {
                let n = (u64::from_le_bytes(core::array::from_fn(|i| rnd()[i])) % 1_000_000) as u32;
                b.step = Some(Step::Type(n));
                return with(op::PIN_REPLY, &[&[6][..], alloc::format!("{n:06}").as_bytes(), &[0; 10]].concat());
            }
            b.classic.pins += 1;
            with(op::PIN_REPLY, &[&[4][..], if b.classic.pins % 2 == 1 { b"0000" } else { b"1234" }, &[0; 12]].concat())
        }
        0x16 => with(op::PIN_NONE, &[]),
        // Schermo e sì o no; niente fuori banda; ricordare, controllando se si può.
        0x31 if pairing => with(op::IO_REPLY, &[1, 0, 5]),
        0x31 => with(op::IO_NONE, &[0x18]),
        0x34 => with(op::PASSKEY_NONE, &[]),
        0x33 if !pairing => with(op::CONFIRM_NONE, &[]),
        _ => {
            let b = b?;
            match code {
                0x18 => b.classic.key = data.get(..16).and_then(|k| k.try_into().ok()),
                0x32 => b.classic.io = *data.first()?,
                // Senza schermo né tasti dall'altra parte non c'è niente da confrontare.
                0x33 if b.classic.io == 3 => return with(op::CONFIRM, &[]),
                0x33 => {
                    b.answer = None;
                    b.step = num().map(|n| Step::Compare(n % 1_000_000));
                }
                0x3B => b.step = num().map(|n| Step::Type(n % 1_000_000)),
                _ => {}
            }
            None
        }
    }
}
