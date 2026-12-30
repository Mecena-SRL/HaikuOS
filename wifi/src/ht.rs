//! Oltre 802.11g: canali larghi, due flussi, trame a gruppi (802.11n e 802.11ac). Sans-io e uguale per ogni chip:
//! - `Air`: cosa sa fare l'AP, dai suoi elementi; `Caps`: cosa sa fare la scheda; `Plan`: cosa si usa;
//! - `BlockAck`: le richieste dell'AP di mandarci gruppi, e il riordino delle trame che ne segue.
//!
//! Formati da IEEE 802.11-2020 §9.4.2.55-57 (HT), §9.4.2.157-158 (VHT), §9.6.4 (Block Ack), §10.25 (riordino).
//! Limiti voluti: 20 MHz a 2,4 GHz (la banda è di tutti), fino a 80 a 5 GHz, due flussi.

use crate::he::{self, He};

/// Cosa sa fare la scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    /// Flussi (1 o 2) e larghezza massima in MHz.
    pub streams: u8,
    pub width: u8,
    pub vht: bool,
    pub ldpc: bool,
    pub stbc: bool,
    /// 802.11ax, per la banda in uso.
    pub he: Option<he::Base>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    /// 802.11a/b/g.
    #[default]
    Legacy,
    /// 802.11n.
    Ht,
    /// 802.11ac.
    Vht,
    /// 802.11ax: solo in un `Plan`, un AP lo dice in `Air::he`.
    He,
}

/// Cosa annuncia l'AP, o cosa si è deciso di usare con lui.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Air {
    pub mode: Mode,
    /// Larghezza in MHz e centro del canale largo (numero di canale).
    pub width: u8,
    pub center: u8,
    /// MCS che l'AP riceve, un bit l'uno, per primo e secondo flusso.
    pub mcs: [u16; 2],
    /// Intervallo breve a 20, 40 e 80 MHz (bit 0, 1, 2).
    pub short_gi: u8,
    pub ldpc: bool,
    pub stbc: bool,
    /// Gruppi che l'AP riceve (8 KB per 2 elevato a questo) e distanza minima tra le trame.
    pub group: u8,
    pub spacing: u8,
    /// Trame più lunghe che accetta (più pacchetti riuniti): 0 da 4 KB, 1 da 8, 2 da 11.
    pub big: u8,
    /// Protezione chiesta dall'AP per le schede vecchie (0 nessuna, 2 solo per i canali larghi).
    pub protect: u8,
    pub he: Option<He>,
}

/// Come `Air`, già limitato alla scheda.
pub type Plan = Air;

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

/// Centro del blocco da 80 MHz che contiene il canale `c`, se esiste.
fn center80(c: u8) -> Option<u8> {
    match c {
        36..=128 => Some(42 + (c - 36) / 16 * 16).filter(|m| !(74..100).contains(m)),
        132..=144 => Some(138),
        149..=161 => Some(155),
        _ => None,
    }
}

/// MCS di una mappa VHT per il flusso `n` (0..): 0-7, 0-8, 0-9 o niente.
fn vht_mcs(map: u16, n: usize) -> u16 {
    [0xff, 0x1ff, 0x3ff, 0][(map >> (2 * n) & 3) as usize]
}

impl Air {
    /// Dagli elementi di un beacon (o di una risposta) dell'AP sul canale `channel`.
    pub fn parse<'a>(channel: u8, elements: impl Iterator<Item = (u8, &'a [u8])>) -> Air {
        let (mut cap, mut op, mut vcap, mut vop, mut wmm) = (None, None, None, None, false);
        let mut he = [None; 3];
        for (id, v) in elements {
            match id {
                45 if v.len() >= 26 => cap = Some(v),
                61 if v.len() >= 22 => op = Some(v),
                191 if v.len() >= 12 => vcap = Some(v),
                192 if v.len() >= 5 => vop = Some(v),
                255 if matches!(v.first(), Some(35 | 36 | 38)) => he[(v[0] as usize - 34) / 2] = Some(&v[1..]),
                221 if v.len() >= 6 && v[..4] == [0, 0x50, 0xf2, 2] && v[4] <= 1 => wmm = true,
                _ => {}
            }
        }
        // Le trame a gruppi vogliono il campo di priorità: senza WMM si resta a 802.11g.
        let (Some(cap), Some(op), true) = (cap, op, wmm) else { return Air::default() };
        let info = le16(cap, 0);
        let mut a = Air {
            mode: Mode::Ht,
            width: 20,
            center: channel,
            mcs: [cap[3] as u16, cap[4] as u16],
            short_gi: (info >> 5 & 3) as u8,
            ldpc: info & 1 != 0,
            stbc: info >> 8 & 3 != 0,
            group: cap[2] & 3,
            spacing: cap[2] >> 2 & 7,
            big: 0,
            protect: op[2] & 3,
            he: None,
        };
        if a.mcs[0] == 0 {
            return Air::default();
        }
        let he = he[0].zip(he[1]).and_then(|(c, o)| He::parse(c, o, he[2]));
        if channel <= 14 {
            a.he = he;
            return a;
        }
        if info & 2 != 0 && op[1] & 4 != 0 {
            match op[1] & 3 {
                1 => (a.width, a.center) = (40, channel + 2),
                3 => (a.width, a.center) = (40, channel - 2),
                _ => {}
            }
        }
        if let (Some(c), Some(o)) = (vcap, vop) {
            let (info, map) = (u32::from_le_bytes([c[0], c[1], c[2], c[3]]), le16(c, 4));
            a.mode = Mode::Vht;
            a.mcs = [vht_mcs(map, 0), vht_mcs(map, 1)];
            a.short_gi |= (info >> 5 & 1) as u8 * 4;
            a.big = (info & 3).min(2) as u8;
            a.ldpc |= info & 1 << 4 != 0;
            a.stbc |= info >> 8 & 7 != 0;
            a.group = a.group.max((info >> 23 & 7) as u8);
            // 1: 80 MHz (o più, e il nostro blocco da 80 c'è comunque); 2 e 3: i modi vecchi per 160 e 80+80.
            if let (40, 1..=3, Some(m)) = (a.width, o[0], center80(channel)) {
                if o[0] > 1 || o[1] == m {
                    (a.width, a.center) = (80, m);
                }
            }
            if a.mcs[0] == 0 {
                return Air::default();
            }
            // A 5 GHz 802.11ax sta sopra ad ac: larghezza e centro si leggono da lì.
            a.he = he;
        }
        a
    }

    /// Quello che sanno fare tutti e due, su un canale largo al massimo `width` per le regole del paese.
    pub fn plan(mut self, c: &Caps, channel: u8, width: u8) -> Plan {
        if self.mode == Mode::Legacy {
            return self;
        }
        self.he = self.he.filter(|h| c.he.is_some() && (self.mode == Mode::Vht && c.vht || channel <= 14) && (h.ldpc() || self.width == 20));
        if let Some(h) = self.he {
            (self.mode, self.mcs) = (Mode::He, h.mcs);
            (self.ldpc, self.stbc) = (h.ldpc(), h.stbc());
            self.group += h.group();
            if self.width > 20 && !h.wide() {
                (self.width, self.center) = (20, channel);
            }
        }
        if self.mode == Mode::Vht && !c.vht {
            self.mode = Mode::Ht;
            self.mcs = self.mcs.map(|m| m & 0xff);
            self.group = self.group.min(3);
        }
        let most = c.width.min(width).min(if self.mode >= Mode::Vht { 80 } else { 40 });
        if self.width > 40 && most < 80 {
            // La metà del blocco da 80 in cui sta il canale.
            self.width = 40;
            self.center = if channel > self.center { self.center + 4 } else { self.center - 4 };
        }
        if self.width > 20 && most < 40 {
            (self.width, self.center) = (20, channel);
        }
        // MCS 9 a 20 MHz non esiste con uno o due flussi, prima di 802.11ax.
        if self.width == 20 && self.mode != Mode::He {
            self.mcs = self.mcs.map(|m| m & 0x1ff);
        }
        if c.streams < 2 {
            self.mcs[1] = 0;
        }
        self.short_gi &= [1, 3, 7][(self.width / 40) as usize];
        self.ldpc &= c.ldpc;
        self.stbc &= c.stbc && c.streams > 1;
        self
    }

    pub fn streams(&self) -> u8 {
        1 + (self.mcs[1] != 0) as u8
    }

    /// Velocità massima in Mbit/s (arrotondata), con l'intervallo che si usa.
    pub fn top(&self) -> u32 {
        let n = self.streams() as u32;
        let Some(best) = (0..12).rev().find(|i| self.mcs[n as usize - 1] >> i & 1 != 0) else { return 54 };
        if self.mode == Mode::He {
            // Simbolo di 12,8 µs più 0,8 di intervallo.
            let tones = match self.width { 80 => 980, 40 => 468, _ => 234 };
            return (n * tones * [15, 30, 45, 60, 90, 120, 135, 150, 180, 200, 225, 250][best] + 204) / 408;
        }
        // Sottoportanti di dati per bit utili (in trentesimi) per simbolo, di 4 µs o 3,6 con l'intervallo breve.
        let tones = match self.width { 80 => 234, 40 => 108, _ => 52 };
        let bits = [15, 30, 45, 60, 90, 120, 135, 150, 180, 200][best];
        let short = self.short_gi >> (self.width / 40) & 1 != 0;
        n * tones * bits / if short { 108 } else { 120 }
    }
}

/// Elementi della richiesta di associazione. `caps` è della scheda, il resto di quello che si usa.
pub fn elements(p: &Plan, c: &Caps, out: &mut [u8]) -> Option<usize> {
    if p.mode == Mode::Legacy {
        return Some(0);
    }
    let wide = p.width > 20;
    let two = c.streams > 1;
    let mut n = 0;
    let mut put = |b: &[u8]| -> Option<()> {
        out.get_mut(n..n + b.len())?.copy_from_slice(b);
        n += b.len();
        Some(())
    };
    let mut h = [0u8; 28];
    (h[0], h[1]) = (45, 26);
    // Niente risparmio sulle antenne (3), intervallo breve, un flusso ricevuto con due antenne.
    let info = c.ldpc as u16 | (wide as u16) << 1 | 3 << 2 | 1 << 5 | (wide as u16) << 6 | (c.stbc as u16) << 8;
    h[2..4].copy_from_slice(&info.to_le_bytes());
    h[4] = 3 | 5 << 2; // gruppi da 64 KB, 4 µs tra le trame
    (h[5], h[6]) = (0xff, if two { 0xff } else { 0 });
    h[17] = 1; // gli stessi MCS in trasmissione
    put(&h)?;
    if p.mode == Mode::Vht || p.mode == Mode::He && p.center > 14 {
        let mut v = [0u8; 14];
        (v[0], v[1]) = (191, 12);
        let info = (c.ldpc as u32) << 4 | ((p.width == 80) as u32) << 5 | (c.stbc as u32) << 8 | 7 << 23;
        let map: u16 = if two { 0xfffa } else { 0xfffe };
        v[2..6].copy_from_slice(&info.to_le_bytes());
        v[6..8].copy_from_slice(&map.to_le_bytes());
        v[10..12].copy_from_slice(&map.to_le_bytes());
        put(&v)?;
    }
    if let (Mode::He, Some(b)) = (p.mode, &c.he) {
        put(&he::element(b, c.streams))?;
    }
    put(&[221, 7, 0, 0x50, 0xf2, 2, 0, 1, 0])?;
    Some(n)
}

/// Trame da parte in tutto, e finestra che si concede all'AP.
pub const POOL: usize = 128;
pub const WINDOW: u16 = 64;
/// Quante priorità possono avere una finestra: insieme non superano `POOL`.
const SESSIONS: usize = 2;
/// Una trama che manca si aspetta fin qui.
const HOLE_MS: u64 = 100;

/// Trama ricevuta, vista dal riordino. `store`: il posto in cui il driver l'ha copiata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub tid: u8,
    pub sn: u16,
    pub store: u8,
    pub len: u16,
    /// Numero di pacchetto (0: in chiaro).
    pub pn: u64,
}

/// Cosa fare di una trama appena arrivata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    /// In ordine: si consegna subito.
    Pass,
    /// Copiarla nel posto dato, poi chiamare `pop`.
    Store(u8),
    /// Vecchia o doppia.
    Drop,
}

#[derive(Clone, Copy)]
struct Window {
    tid: u8,
    /// Prossima trama attesa, e limite sotto cui non si aspetta più.
    head: u16,
    floor: u16,
    /// Da quando ne manca una.
    hole: Option<u64>,
    closing: bool,
}

/// Le finestre aperte dall'AP e le trame arrivate fuori ordine.
pub struct BlockAck {
    win: [Option<Window>; SESSIONS],
    held: [Option<Held>; POOL],
}

impl Default for BlockAck {
    fn default() -> Self {
        BlockAck { win: [None; SESSIONS], held: [None; POOL] }
    }
}

/// Quanto `a` sta davanti a `b` nei numeri di sequenza (12 bit).
fn ahead(a: u16, b: u16) -> u16 {
    a.wrapping_sub(b) & 0xfff
}

/// Richiesta riguardo ai gruppi, da una trama di gestione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// L'AP vuole mandarci gruppi per `tid`, da `first`. Va risposto con [`BlockAck::answer`].
    Open { tid: u8, first: u16, token: u8, params: u16 },
    Close { tid: u8 },
    /// Risposta a [`request`]: finestra concessa da chi riceve, 0 se rifiuta; `joined`: anche con più
    /// pacchetti riuniti in una trama.
    Granted { tid: u8, token: u8, window: u16, joined: bool },
    /// L'AP non riceve più i nostri gruppi.
    Stop { tid: u8 },
}

/// Corpo della richiesta di mandare gruppi fino a `window` trame per `tid`, a partire dal numero
/// `first`; `joined`: anche con più pacchetti riuniti in una trama.
pub fn request(token: u8, tid: u8, first: u16, window: u16, joined: bool) -> [u8; 9] {
    // Conferma immediata.
    let (p, s) = ((joined as u16 | 2 | (tid as u16) << 2 | window << 6).to_le_bytes(), (first << 4).to_le_bytes());
    [3, 0, token, p[0], p[1], 0, 0, s[0], s[1]]
}

/// Corpo di una trama di azione (dopo i 24 byte d'intestazione).
pub fn ask(b: &[u8]) -> Option<Ask> {
    match *b {
        [3, 0, token, a, c, _, _, s, t, ..] => {
            let params = u16::from_le_bytes([a, c]);
            Some(Ask::Open { tid: (params >> 2 & 15) as u8, first: u16::from_le_bytes([s, t]) >> 4, token, params })
        }
        [3, 1, token, s, t, a, c, ..] => {
            let p = u16::from_le_bytes([a, c]);
            let window = if [s, t] == [0, 0] { p >> 6 } else { 0 };
            Some(Ask::Granted { tid: (p >> 2 & 15) as u8, token, window, joined: p & 1 != 0 })
        }
        // Chi chiude: chi trasmette (bit 11) o chi riceve.
        [3, 2, a, c, ..] => {
            let p = u16::from_le_bytes([a, c]);
            let tid = (p >> 12) as u8;
            Some(if p & 1 << 11 != 0 { Ask::Close { tid } } else { Ask::Stop { tid } })
        }
        _ => None,
    }
}

impl BlockAck {
    /// Finestra da concedere per `tid`; `None`: si rifiuta (risposta con `granted` 0).
    pub fn grant(&self, tid: u8, params: u16) -> Option<u16> {
        let room = self.win.iter().any(|w| w.is_none_or(|w| w.tid == tid));
        // Solo la conferma immediata (bit 1).
        (tid < 8 && room && params & 2 != 0).then(|| match params >> 6 {
            0 => WINDOW,
            n => n.min(WINDOW),
        })
    }

    pub fn open(&mut self, tid: u8, first: u16) {
        self.forget(tid);
        if let Some(w) = self.win.iter_mut().find(|w| w.is_none()) {
            *w = Some(Window { tid, head: first & 0xfff, floor: first & 0xfff, hole: None, closing: false });
        }
    }

    fn forget(&mut self, tid: u8) {
        self.win.iter_mut().filter(|w| w.is_some_and(|w| w.tid == tid)).for_each(|w| *w = None);
        self.held.iter_mut().filter(|h| h.is_some_and(|h| h.tid == tid)).for_each(|h| *h = None);
    }

    /// L'AP chiude: quello che c'è si consegna, senza aspettare altro.
    pub fn close(&mut self, tid: u8) {
        if let Some(w) = self.window(tid) {
            w.closing = true;
        }
    }

    pub fn active(&self, tid: u8) -> bool {
        self.win.iter().flatten().any(|w| w.tid == tid && !w.closing)
    }

    fn window(&mut self, tid: u8) -> Option<&mut Window> {
        self.win.iter_mut().flatten().find(|w| w.tid == tid)
    }

    /// Le trame prima di `to` non arriveranno più (lo dice la scheda, o una richiesta dell'AP).
    pub fn release(&mut self, tid: u8, to: u16) {
        if let Some(w) = self.window(tid) {
            if ahead(to, w.floor) < 2048 {
                w.floor = to;
            }
        }
    }

    /// Butta quello che aspetta, senza chiudere: con una chiave nuova i numeri vecchi non valgono più.
    pub fn drop_held(&mut self) {
        for i in 0..POOL {
            if let Some(h) = self.held[i].take() {
                self.release(h.tid, (h.sn + 1) & 0xfff);
            }
        }
    }

    /// Una trama con campo di priorità, diretta a noi, della priorità `tid`. Prima vanno prese tutte quelle di `pop`.
    pub fn put(&mut self, h: Held, now_ms: u64) -> Put {
        let any = self.held.iter().flatten().any(|x| x.tid == h.tid);
        let Some(w) = self.window(h.tid) else { return Put::Pass };
        let d = ahead(h.sn, w.head);
        if d >= 2048 {
            return Put::Drop;
        }
        if d == 0 && !any && ahead(w.head, w.floor) < 2048 {
            w.head = (h.sn + 1) & 0xfff;
            w.floor = w.head;
            return Put::Pass;
        }
        if d >= WINDOW {
            // Oltre la finestra: l'AP non ripeterà quelle uscite dal fondo.
            let f = h.sn.wrapping_sub(WINDOW - 1) & 0xfff;
            if ahead(f, w.floor) < 2048 {
                w.floor = f;
            }
        }
        w.hole.get_or_insert(now_ms);
        if self.held.iter().flatten().any(|x| (x.tid, x.sn) == (h.tid, h.sn)) {
            return Put::Drop;
        }
        let Some(i) = self.held.iter().position(Option::is_none) else { return Put::Drop };
        self.held[i] = Some(Held { store: i as u8, ..h });
        Put::Store(i as u8)
    }

    /// Prossima trama che si può consegnare. Il suo posto torna libero: va letto prima di un altro `put`.
    pub fn pop(&mut self, now_ms: u64) -> Option<Held> {
        for w in self.win.iter_mut() {
            let Some(x) = w else { continue };
            let first = self.held.iter_mut().filter(|h| h.is_some_and(|h| h.tid == x.tid)).min_by_key(|h| h.map_or(0, |h| ahead(h.sn, x.head)));
            let Some(slot) = first else {
                if x.closing {
                    *w = None;
                    continue;
                }
                if ahead(x.floor, x.head) < 2048 {
                    x.head = x.floor;
                }
                x.hole = None;
                continue;
            };
            let h = slot.unwrap_or_default();
            let below = (1..2048).contains(&ahead(x.floor, h.sn));
            if !below && ahead(x.floor, x.head) < 2048 {
                x.head = x.floor;
            }
            let late = x.hole.is_some_and(|t| now_ms.saturating_sub(t) >= HOLE_MS);
            if h.sn == x.head || below || late || x.closing {
                *slot = None;
                x.head = (h.sn + 1) & 0xfff;
                if ahead(x.head, x.floor) < 2048 {
                    x.floor = x.head;
                }
                // Se dopo ne manca un'altra, la sua attesa comincia adesso.
                x.hole = Some(now_ms);
                return Some(h);
            }
        }
        None
    }

    /// Corpo della risposta a `Ask::Open`: finestra concessa, o rifiuto.
    pub fn answer(token: u8, params: u16, granted: Option<u16>) -> [u8; 9] {
        // Niente più pacchetti in una trama (bit 0), conferma immediata, stessa priorità.
        let p = params & 0x3e | granted.unwrap_or(0) << 6;
        let (p, s) = (p.to_le_bytes(), if granted.is_some() { [0, 0] } else { [37, 0] });
        [3, 1, token, s[0], s[1], p[0], p[1], 0, 0]
    }
}
