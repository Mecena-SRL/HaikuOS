//! Un pannello finto, severo, e la parte di scheda che lo accende: Ivy Bridge, Haswell e Broadwell. Nel sonno
//! perde tutto; al risveglio chi sbaglia ordine, pause o valori si ferma subito, o resta al buio. Le regole
//! sono quelle di i915 e dello standard DisplayPort.

use haiku_gpudrv::intel::Panel;

use super::*;

const ON: u32 = 1 << 31;
const PORT: u32 = 0x6_4000;
const DRAW: u32 = 0x6_4040;
const AUX: u32 = 0x6_4010;
const FEED: u32 = 0xc_7204;
const SOURCE: u32 = 0x6_f400;
const CLOCK: u32 = 0x13_0040;
const REF: u32 = 0xc_6200;
const PLANE: u32 = 0x7_0180;
const IMAGE: u32 = 0x7_019c;
const LAMPS: [u32; 2] = [0x4_8250, 0xc_8250];

/// Un computer: famiglia (1 = Ivy Bridge, 2 = Haswell, 4 = Broadwell), nome nel catalogo, numero, fusibili, e
/// per ogni velocità dell'orologio dello schermo quanto lo divide il canale di servizio.
struct Pc {
    who: u32,
    name: &'static str,
    device: u16,
    fuse: u32,
    beats: &'static [(u32, u32)],
}

const PCS: [Pc; 6] = [
    Pc { who: 1, name: "Ivy Bridge GT2", device: 0x166, fuse: 0, beats: &[(0, 200)] },
    Pc { who: 2, name: "Haswell GT3", device: 0xa2e, fuse: 0, beats: &[(0, 225), (1 << 26, 169)] },
    Pc { who: 2, name: "Haswell GT2", device: 0x416, fuse: 0, beats: &[(0, 225), (1 << 26, 270)] },
    Pc { who: 2, name: "Haswell GT2", device: 0xa16, fuse: 1 << 24, beats: &[(1 << 26, 225)] },
    Pc { who: 4, name: "Broadwell GT3", device: 0x1626, fuse: 0, beats: &[(0, 225), (1 << 26, 270), (2 << 26, 169), (3 << 26, 338)] },
    Pc { who: 4, name: "Broadwell GT2", device: 0x1616, fuse: 1 << 24, beats: &[(2 << 26, 225)] },
];

/// I registri da ritrovare com'erano: di chi sono, il primo, quanti, e se si toccano solo a pipe ferma.
const SAME: &[(u32, u32, u32, bool)] = &[
    (1, 0x4_2000, 2, false),
    (1, 0x4_200c, 1, false),
    (1, 0x4_2020, 1, false),
    (6, 0x4_2080, 1, false),
    (6, 0x4_20b0, 1, false),
    (6, 0x4_20cc, 1, false),
    (1, 0x4_5010, 1, false),
    (6, 0x4_6408, 1, false),
    (7, 0x10_0000, 64, false),
    (7, 0x10_1000, 1, false),
    (7, 0xc_2000, 2, false),
    (7, 0xc_2020, 1, false),
    (7, 0xc_6204, 1, false),
    (6, 0xf_0060, 1, false),
    (6, 0x6_4e00, 20, false),
    (1, 0x6_0000, 6, true),
    (1, 0x6_0028, 1, true),
    (1, 0x6_0030, 8, true),
    (6, 0x6_f000, 6, true),
    (6, 0x6_f028, 1, true),
    (6, 0x6_f030, 8, true),
    (6, 0x6_f410, 1, true),
    (7, 0x6_001c, 1, true),
    (4, 0x7_0030, 1, true),
    (7, 0x6_8070, 2, true),
    (7, 0x6_8080, 1, true),
    (7, 0x4_9010, 7, true),
    (7, 0x4_9030, 3, true),
    (7, 0x4_9040, 3, true),
    (7, 0x4_a000, 256, true),
    (7, 0x4_a480, 1, true),
    (7, 0x4_5000, 1, true),
    (1, 0x4_5004, 1, true),
    (7, 0x4_5100, 1, true),
    (7, 0x4_5108, 3, true),
    (7, 0x4_5120, 3, true),
    (6, 0x4_5260, 1, true),
    (6, 0x4_5270, 1, true),
    (1, 0x7_0184, 1, false),
    (7, 0x7_0188, 1, false),
    (7, 0x7_01a4, 1, false),
];

fn same(who: u32) -> impl Iterator<Item = (u32, bool)> {
    SAME.iter().filter(move |s| s.0 & who != 0).flat_map(|s| (0..s.2).map(|i| (s.1 + 4 * i, s.3)))
}

/// Tensione e spinta che il pannello chiede, e per quante letture vuole restarci prima di essere contento.
type Ask = (u8, u8, u32);

struct Desk {
    pc: &'static Pc,
    rng: Rng,
    now: u64,
    /// Registri toccati: otto fanno un microsecondo.
    touched: u32,
    regs: BTreeMap<u32, u32>,
    /// Com'erano prima di dormire.
    first: BTreeMap<u32, u32>,
    /// Le voci della tabella globale che mostrano l'immagine, e se la scheda sa che sono cambiate.
    table: std::ops::Range<u32>,
    fresh: bool,
    /// La corrente del pannello: se deve esserci, quando finisce di cambiare, da quando si può ridare.
    fed: bool,
    turn: u64,
    rest: u64,
    /// Da quando la luce è spenta.
    dim: u64,
    /// Quando finisce il messaggio sul canale di servizio, e da quando se ne può mandare un altro.
    busy: u64,
    hush: u64,
    /// Il pannello: ciò che dice di sé, i suoi registri, da quando risponde, se è sveglio, se non sente più.
    caps: [u8; 15],
    dpcd: BTreeMap<u32, u8>,
    up: u64,
    awake: bool,
    deaf: bool,
    /// L'addestramento: che cosa chiede nelle due parti, a che punto è, quante parti ha passato, da quando
    /// non cambia niente, quante volte ha guardato, quanti tentativi gli andranno storti.
    asks: [Vec<Ask>; 2],
    at: usize,
    times: u32,
    lock: usize,
    since: u64,
    looks: u32,
    looked: u64,
    sulk: u32,
    began: u64,
    /// Quando sono partiti (o si sono fermati) uscita, orologi e parte di scheda dell'ingrandimento; la pipe,
    /// quando si è fermata; se a uscita spenta si è fermato anche il disegno.
    lit: u64,
    still: bool,
    tuned: u64,
    source: u64,
    locked: u64,
    well: u64,
    run: Option<u64>,
    stop: u64,
    /// L'immagine si vede, o da quando non più.
    shown: bool,
    hidden: u64,
    lines: Vec<String>,
}

const NEVER: u64 = u64::MAX;

impl Desk {
    fn get(&self, at: u32) -> u32 {
        *self.regs.get(&at).unwrap_or_else(|| panic!("registro {at:#x}"))
    }

    fn was(&self, at: u32) -> u32 {
        self.first[&at]
    }

    fn ivy(&self) -> bool {
        self.pc.who == 1
    }

    fn conf(&self) -> u32 {
        if self.ivy() { 0x7_0008 } else { 0x7_f008 }
    }

    /// Un caso fra 0 e `n`, in microsecondi.
    fn some(&mut self, n: usize) -> u64 {
        self.rng.below(n) as u64
    }

    /// La pipe gira, o non si è ancora fermata.
    fn moves(&self) -> bool {
        self.run.is_some() || self.now < self.stop
    }

    fn feeds(&self) -> u32 {
        match (self.fed, self.now < self.turn) {
            (true, true) => ON | 1 << 28 | 0xa,
            (true, false) => ON | 8,
            (false, true) => ON | 2 << 28 | 3,
            (false, false) => ((self.now < self.rest) as u32) << 27,
        }
    }

    /// L'orologio dello schermo, da Haswell in poi: gira il suo, e non quello preso in prestito.
    fn ticks(&self) -> bool {
        self.ivy() || self.get(CLOCK) & (ON | 1 << 22 | 1 << 21) == 0 && self.now >= self.locked
    }

    /// Che cosa manda davvero la scheda: velocità, corsie (con le cornici migliori nel bit 7), disegno, forza.
    fn sent(&self) -> Option<(u8, u8, u32, u32)> {
        let p = self.get(PORT);
        let (rate, lanes, d) = if self.ivy() {
            (*[10, 6].get(p as usize >> 16 & 3)?, p >> 19 & 7, (p & 1 << 14 != 0 && self.now >= self.tuned + 200).then_some(p)?)
        } else {
            let d = self.get(DRAW);
            (*[20, 10, 6].get(self.get(0x4_6100) as usize >> 29)?, p >> 1 & 7, (d & ON != 0 && self.ticks()).then_some(d)?)
        };
        (p & ON != 0).then_some((rate, (lanes + 1 | (d >> 18 & 1) << 7) as u8, d >> 8 & 7, p >> 22 & 0x3f))
    }

    /// Come si scrive nella scheda la forza detta al pannello.
    fn code(&self, told: u8) -> u32 {
        let (v, p) = (told as usize & 3, told as usize >> 3 & 3);
        if self.ivy() {
            [[0x24, 0x2a, 0x2f, 0], [0x30, 0x36, 0x2f, 0], [0x38, 0x3e, 0, 0], [0; 4]][v][p]
        } else {
            [[0, 4, 8, 12], [16, 20, 24, 99], [28, 32, 99, 99], [99; 4]][v][p]
        }
    }

    /// Quanto la scheda può dare a chi chiede `v` e `p`, con i bit che dicono «di più non si può».
    fn gives(&self, (v, p, _): Ask) -> u8 {
        let rows = if self.ivy() {
            [[0x00, 0x01, 0x06, 0x06], [0x08, 0x09, 0x0e, 0x0e], [0x30, 0x31, 0x31, 0x31], [0x30, 0x31, 0x31, 0x31]]
        } else {
            [[0x00, 0x01, 0x06, 0x06], [0x08, 0x09, 0x0e, 0x0e], [0x10, 0x11, 0x11, 0x11], [0x38, 0x38, 0x38, 0x38]]
        };
        rows[p as usize][v as usize]
    }

    fn card(&self) -> Card {
        let words = if self.pc.who == 4 { 2 } else { 1 };
        let (bar, page) = (words * (4 << 20), words * 4);
        let pages = (self.table.end - self.table.start) / page;
        let at = ((self.table.start - bar / 2) / page) as u64 * PAGE + 0x100;
        Card { name: self.pc.name, device: self.pc.device, gmch: 0, bar, screen: Some(Frame { at, pitch: 4096, w: 1000, h: pages as u16 - 1 }) }
    }

    /// Lo schermo come l'ha acceso il firmware. `mine` = quello dell'avvio; se no quello, diverso, che un
    /// firmware può riaccendere al risveglio.
    fn power(&mut self, mine: bool) {
        let (ivy, conf) = (self.ivy(), self.conf());
        for (at, _) in same(self.pc.who) {
            let v = self.rng.next() | 2;
            self.regs.insert(at, v);
        }
        for i in self.table.clone().step_by(4) {
            let v = self.rng.next() | 1;
            self.regs.insert(i, v);
        }
        let (lanes, rate, enh) = (self.dpcd[&0x101] as u32 & 0x1f, self.dpcd[&0x100], self.dpcd[&0x101] as u32 >> 7);
        // Pause: 60 ms per accendere, 20 prima della luce, 10 dopo, 30 per spegnere, 400 di riposo.
        for (at, v) in [(0xc_7208, 600 << 16 | 200), (0xc_720c, 300 << 16 | 100), (0xc_7210, 0x1b_5004)] {
            self.regs.insert(at, v);
        }
        self.regs.insert(FEED, if ivy { 0xabcd << 16 } else { 0 } | 7);
        self.regs.insert(0x4_1000, if mine { ON } else { 0 });
        let force = self.code(0) << 22 | if ivy { 0 } else { 1 << 16 | 1 << 4 };
        if ivy {
            let rate = if rate == 6 { 1 } else { 0 };
            self.regs.insert(PORT, ON | force | (lanes - 1) << 19 | enh << 18 | rate << 16 | 1 << 14 | 3 << 8 | 3 << 3 | 1 << 2);
            self.regs.insert(REF, 0x1402 | 2 << 13);
        } else {
            self.regs.insert(PORT, ON | force | (lanes - 1) << 1);
            // Il bit 6 dice al pannello di cominciare in un altro modo: lui se lo scorda, non va copiato.
            self.regs.insert(DRAW, ON | enh << 18 | 3 << 8 | 1 << 6);
            self.regs.insert(SOURCE, ON | 2 << 24 | 1 << 16 | (lanes - 1) << 1);
            self.regs.insert(0x4_6100, [20, 10, 6].iter().position(|r| *r == rate).unwrap() as u32 * (1 << 29));
            self.regs.insert(0x4_5404, 0);
            self.regs.insert(0x4_3408, if self.pc.who == 2 { ON } else { 0 });
            let beat = self.some(self.pc.beats.len()) as usize;
            self.regs.insert(CLOCK, self.pc.beats[beat].0);
        }
        self.regs.insert(conf, ON | 0x40);
        self.regs.insert(PLANE, ON | 6 << 26);
        self.regs.insert(IMAGE, (self.card().screen.unwrap().at & !0xfff) as u32);
        for at in LAMPS {
            self.regs.insert(at, ON | 0x4000_0000);
            self.regs.insert(at + 4, 0x0a00_0500);
        }
        (self.fed, self.turn, self.rest, self.run, self.shown, self.fresh) = (true, self.now, 0, Some(self.now), mine, true);
        (self.awake, self.up, self.lock, self.well, self.locked) = (true, 0, 2, NEVER, 0);
        self.dpcd.insert(0x102, 0);
    }

    /// La scheda perde la corrente: tutto deve essere già spento, e niente resta com'era. `how`: 0 = al
    /// risveglio tutto fermo, 1 = anche l'orologio, 2 = il firmware lo schermo l'ha riacceso a modo suo, 3 = il
    /// computer non si è addormentato.
    fn s3(&mut self, how: u32) {
        assert!(!self.fed && self.now >= self.turn, "si dorme col pannello acceso");
        assert!(!self.moves() && !self.shown && self.get(PORT) & (ON | 1 << 14) == 0, "si dorme con la scheda accesa");
        assert!(LAMPS.iter().all(|&at| self.get(at) & ON == 0) && self.get(FEED) & 0xf == 0, "si dorme con la luce accesa");
        assert!(self.ivy() || self.get(DRAW) & ON == 0, "si dorme mentre si disegna");
        if how < 3 {
            self.regs.values_mut().for_each(|v| *v = 0);
            (self.well, self.fresh, self.awake, self.lock, self.locked, self.source, self.tuned) = (NEVER, false, false, 0, 0, 0, 0);
            (self.still, self.now) = (true, self.now + 1_000_000);
        }
        if how == 2 {
            self.dpcd = [(0x100, 6), (0x101, 1)].into();
            self.power(false);
        } else if how < 2 && !self.ivy() {
            let beat = self.some(self.pc.beats.len()) as usize;
            self.regs.insert(CLOCK, self.pc.beats[beat].0 | if how == 1 { ON | 1 << 22 | 1 << 21 } else { 0 });
            self.locked = if how == 1 { NEVER } else { 0 };
        }
        if !self.ivy() {
            self.regs.insert(0x4_2014, self.pc.fuse);
        }
        self.sulk = 1 + self.some(3) as u32;
        // Cinque volte la stessa richiesta, o la prima parte ferma al massimo, e la scheda smette; la seconda
        // parte ha cinque letture in tutto.
        self.asks = [vec![], vec![]];
        for (part, most) in [(0, 3), (1, 2)] {
            for _ in 0..1 + self.some(most) {
                let ask = (self.some(4) as u8, self.some(4) as u8, 1 + self.some(most) as u32);
                let top = part == 0 && self.gives(ask) == 0x0e;
                if self.asks[part].last().is_none_or(|a| (a.0, a.1) != (ask.0, ask.1)) {
                    self.asks[part].push((ask.0, ask.1, if top { 1 } else { ask.2 }));
                }
                if top {
                    break;
                }
            }
        }
        self.lines.clear();
    }

    /// Un messaggio arrivato al pannello: come finisce per la scheda, e che cosa risponde lui.
    fn hear(&mut self, m: &[u8], beat: u32) -> (u32, Vec<u8>) {
        let (at, n) = ((m[0] as u32 & 15) << 16 | (m[1] as u32) << 8 | m[2] as u32, m[3] as usize + 1);
        let read = m[0] >> 4 == 9;
        assert!(n <= 16 && if read { m.len() == 4 } else { m[0] >> 4 == 8 && m.len() == 4 + n }, "messaggio malfatto: {m:x?}");
        let clock = if self.ivy() { 0 } else { self.get(CLOCK) & 3 << 26 };
        assert!(self.deaf || !self.fed || self.now >= self.turn, "parla a un pannello che si sta accendendo");
        if self.deaf || !self.fed || self.now < self.turn.max(self.up) {
            return (1 << 28, vec![]);
        }
        if !self.ticks() || !self.pc.beats.contains(&(clock, beat)) {
            return (1 << 25, vec![0; n + 1]);
        }
        if !self.awake {
            // Dorme: sente solo «svegliati», e ci mette fino a un millesimo di secondo.
            if !read && (at, m[4]) == (0x600, 1) {
                (self.awake, self.up) = (true, self.now + self.some(1000));
            }
            return (1 << 28, vec![]);
        }
        if at == 0x202 && self.looked < self.since {
            self.looked = self.now;
            assert!(self.now < self.since + self.pause() + 1000, "aspetta più di quanto il pannello chiede");
        }
        let most = self.dpcd.get(&0x103) == Some(&0x0e) && self.dpcd.get(&0x102) == Some(&0x21);
        assert!(!most || at != 0x103 || m[4] != 0x0e, "insiste col massimo");
        match self.rng.below(8) {
            0 => return (1 << 28, vec![]),
            1 => return (1 << 25, vec![0; n + 1]),
            2 => return (0, vec![0x20]),
            3 if read => return (0, vec![0; n]),
            _ => {}
        }
        if read {
            let bytes = match at {
                0 => self.caps[..n].to_vec(),
                0x100 => (0..n as u32).map(|i| self.dpcd[&(at + i)]).collect(),
                0x202 => self.status()[..n].to_vec(),
                _ => panic!("il pannello non ha {at:#x}"),
            };
            return (0, [vec![0], bytes].concat());
        }
        for (at, &v) in (at..).zip(&m[4..]) {
            match at {
                0x100..=0x108 => (),
                0x600 => (self.awake, self.lock) = (v == 1, 0),
                _ => panic!("il pannello non ha {at:#x}"),
            }
            if (at, v) == (0x102, 0x21) {
                let again = self.began > self.lit;
                assert!(self.ivy() || !again && self.now >= self.lit + 518, "addestramento prima che l'uscita sia pronta");
                self.began = self.now;
                (self.at, self.times, self.lock, self.looks, self.sulk) = (0, 0, 0, 0, self.sulk.saturating_sub(1));
            }
            self.dpcd.insert(at, v);
            self.since = self.now;
        }
        (0, vec![0])
    }

    /// Quale parte dell'addestramento è: zero l'orologio, uno i simboli.
    fn part(&self) -> usize {
        self.dpcd.get(&0x102).is_none_or(|n| n & 3 != 1) as usize
    }

    /// Quanto gli serve prima di dire com'è andata.
    fn pause(&self) -> u64 {
        match self.caps[14] & 0x7f {
            0 => [100, 400][self.part()],
            n => n as u64 * 4000,
        }
    }

    /// Che cosa sente il pannello, e che cosa chiede: i sei byte da 0x202.
    fn status(&mut self) -> [u8; 6] {
        let d = |at: u32| self.dpcd.get(&at).copied().unwrap_or(0);
        let (n, lanes, told) = (d(0x102), (d(0x101) & 0x1f) as usize, d(0x103));
        let (part, pause) = (self.part(), self.pause());
        let force = (0..lanes as u32).all(|i| d(0x103 + i) == told);
        let line = (d(0x100), d(0x101), [2, 0, 1, 4][n as usize & 3], self.code(told));
        // Il terzo disegno serve al doppio della velocità; chi lo sa fare vuole quello.
        let third = !self.ivy() && self.caps[0] == 0x12 && self.caps[2] & 0x40 != 0;
        let clean = n >> 2 == 8 && (part == 0 || (n & 3 == 3) == third) && (d(0x107), d(0x108)) == (0, 1);
        let fine = clean && force && self.sent() == Some(line) && self.now >= self.since + pause && self.lock >= part;
        assert!(self.sent().is_none_or(|s| force && s.3 == line.3), "al pannello dice una forza e ne manda un'altra");
        self.looks += 1;
        assert!(self.looks < 20, "il pannello non cambia idea, la scheda insiste");
        let ask = self.asks[part][self.at.min(self.asks[part].len() - 1)];
        // Quando va storto, una parte a caso non finisce mai.
        if self.lock == part && fine && told == self.gives(ask) && (self.sulk == 0 || part as u32 != self.sulk % 2) {
            self.times += 1;
            if self.times >= ask.2 {
                (self.at, self.times) = (self.at + 1, 0);
            }
            if self.at == self.asks[part].len() {
                (self.lock, self.at, self.looks) = (part + 1, 0, 0);
            }
        }
        let ask = self.asks[part][self.at.min(self.asks[part].len() - 1)];
        let (done, luck) = (self.lock > part, self.at % lanes);
        let mut s = [0; 6];
        for i in 0..4 {
            // Una corsia sola non ci riesce, o tutte sì ma non insieme. Ciò che non si usa dice sciocchezze.
            let bits = match (i < lanes, part, done) {
                (false, ..) => self.rng.next() as u8 & 0xf,
                (_, 0, false) => (i != luck) as u8,
                (_, 0, true) => 1,
                (_, _, false) => if i == luck && self.at % 2 == 0 { [1, 3, 5][self.rng.below(3)] } else { 7 },
                (_, _, true) => 7,
            };
            // Tensione e spinta le vuole chi ne ha più bisogno, che possono essere due corsie diverse.
            let wish = match i < lanes {
                false => 0xf,
                true => ask.0.saturating_sub((i != luck) as u8) | ask.1.saturating_sub((i != (luck + 1) % lanes) as u8) << 2,
            };
            s[i / 2] |= bits << (4 * (i % 2));
            s[4 + i / 2] |= wish << (4 * (i % 2));
        }
        s[2] = 0x80 | (part == 1 && (done || self.at % 2 == 0)) as u8;
        s
    }

    fn touch(&mut self) {
        self.touched += 1;
        self.now += (self.touched % 8 == 0) as u64;
    }

    fn read(&mut self, at: u32) -> u32 {
        self.touch();
        match at {
            0xc_7200 => self.feeds(),
            AUX if self.now < self.busy => ON | self.get(at),
            CLOCK if !self.ivy() => self.get(at) | (self.now >= self.locked) as u32 * (1 << 30) | (self.get(at) & 1 << 21) >> 2,
            PORT if !self.ivy() => self.get(at) | (self.get(at) & ON == 0 && self.now >= self.lit + 8) as u32 * (1 << 7),
            0x7_0000 => self.run.map_or(0, |t| ((self.now - t) / 10) as u32 % 1600),
            0x4_5404 if !self.ivy() => self.get(at) | (self.now >= self.well) as u32 * (1 << 30),
            _ if at == self.conf() => self.get(at) | (self.moves() as u32) << 30,
            _ => {
                assert!(!(AUX..AUX + 24).contains(&at) || self.now >= self.busy, "messaggio letto a metà");
                assert!(self.asleep(at), "{at:#x} letto con la sua parte di scheda spenta");
                self.get(at)
            }
        }
    }

    /// L'ingrandimento, da Haswell in poi, sta in una parte che va svegliata.
    fn asleep(&self, at: u32) -> bool {
        self.ivy() || !(0x6_8000..0x6_9000).contains(&at) || self.now >= self.well
    }

    fn write(&mut self, at: u32, v: u32) {
        self.touch();
        // Questi bit li scrive la scheda.
        let v = match at {
            CLOCK if !self.ivy() => v & !(1 << 30 | 1 << 19),
            0x4_5404 => v & !(1 << 30),
            PORT => v & !if self.ivy() { 1 << 2 } else { 1 << 7 },
            _ if at == self.conf() => v & !(1 << 30),
            _ => v,
        };
        let (now, old, ivy, strict) = (self.now, self.get(at), self.ivy(), !self.deaf);
        let rises = |bit: u32| v & bit != 0 && old & bit == 0;
        let falls = |bit: u32| v & bit == 0 && old & bit != 0;
        assert!(self.asleep(at), "{at:#x} scritto con la sua parte di scheda spenta");
        if self.table.contains(&at) {
            self.fresh = false;
        }
        match at {
            0x10_1008 => self.fresh = true,
            0x4_5404 => self.well = if v & ON != 0 { self.well.min(now + 15 + self.some(200)) } else { NEVER },
            CLOCK => {
                assert!(old & 1 << 22 == 0 || v ^ old == 1 << 22, "l'orologio può ancora spegnersi da solo");
                if falls(ON) {
                    self.locked = now + self.some(4000);
                }
                assert!(!falls(1 << 21) || now >= self.locked, "si lascia l'orologio preso in prestito prima del proprio");
            }
            REF => {
                let apart = 3 << 13;
                assert!(v & apart == 0 || (v ^ old) & !apart == 0 && now >= self.source + 200, "l'uscita dell'orologio prima della sorgente");
                assert!(!self.moves() && self.get(PORT) & 1 << 14 == 0 && now >= self.tuned + 200, "cambia l'orologio a chi lo usa");
                self.source = now;
            }
            0x4_6100 => assert!(self.get(PORT) & ON == 0, "cambia l'orologio a un'uscita accesa"),
            FEED => self.feed(old, v),
            AUX if v & ON == 0 => {
                assert!(now >= self.busy, "canale di servizio interrotto");
                self.regs.insert(at, v & !(1 << 30 | 1 << 28 | 1 << 25));
                return;
            }
            AUX => {
                let state = 1 << 30 | 1 << 28 | 1 << 25;
                assert!(now >= self.busy && old & state == 0, "canale di servizio occupato");
                assert!(now >= self.hush, "riprova troppo presto");
                assert_eq!((v & state, v >> 26 & 3, v >> 16 & 15), (state, (self.pc.who == 4) as u32, 3), "canale di servizio");
                let m: Vec<u8> = (1..6).flat_map(|i| self.get(AUX + 4 * i).to_be_bytes()).take(v as usize >> 20 & 0x1f).collect();
                let (how, answer) = self.hear(&m, v & 0x7ff);
                self.busy = now + 60 + self.some(300);
                for i in 0..5 {
                    let mut w = self.rng.next().to_be_bytes();
                    (0..4).for_each(|j| w[j] = answer.get(4 * i + j).copied().unwrap_or(w[j]));
                    self.regs.insert(AUX + 4 + 4 * i as u32, u32::from_be_bytes(w));
                }
                if how == 1 << 25 || answer == [0x20] {
                    self.hush = self.busy + 400;
                }
                let done = if how == 1 << 28 { (self.some(2) as u32) << 30 } else { 1 << 30 };
                self.regs.insert(at, done | how | (answer.len() as u32) << 20 | v & 0xf_ffff);
                return;
            }
            DRAW => {
                assert!(!falls(ON) || self.get(PORT) & ON == 0, "toglie il disegno a un'uscita accesa");
                assert!(!rises(ON) || now >= self.lit + 8, "disegno nuovo prima che l'uscita si fermi");
                self.still |= falls(ON);
                self.draws(old, v);
            }
            PORT => {
                if rises(ON) {
                    let wires = if ivy { 3 << 29 | 7 << 19 | 1 << 18 | 3 << 16 | 1 << 15 | 3 << 3 } else { 1 << 16 | 1 << 4 | 7 << 1 };
                    assert_eq!(v & wires, self.was(at) & wires, "corsie");
                    assert!(self.moves() == ivy && (ivy || self.get(DRAW) & (ON | 7 << 8) == ON && old & !ON == v & !ON), "uscita fuori ordine");
                    assert!(ivy || self.still, "uscita riaccesa col disegno di prima");
                    self.lit = now;
                }
                if falls(ON) {
                    assert!(!self.moves() && (ivy || self.get(SOURCE) & ON == 0), "spegne l'uscita con la pipe accesa");
                    assert!(old >> 8 & 7 == 2 || !ivy, "spegne l'uscita a metà di un disegno");
                    (self.lit, self.lock, self.still) = (now, 0, false);
                }
                if ivy {
                    if rises(1 << 14) {
                        assert!(self.get(REF) == self.was(REF) && now >= self.source + 200, "orologio dell'uscita senza sorgente");
                        assert!((v ^ old) & 3 << 16 == 0 && now >= self.since + 500, "velocità decisa troppo tardi");
                        self.tuned = now;
                    }
                    if falls(1 << 14) {
                        assert!(!self.moves() && old & ON == 0, "spegne l'orologio a chi lo usa");
                        self.tuned = now;
                    }
                    self.draws(old, v);
                }
                if old >> 22 & 0x3f != v >> 22 & 0x3f && self.lock == 2 && v & ON != 0 {
                    self.lock = 0;
                }
                self.since = now;
            }
            SOURCE => assert!(!self.moves(), "cambia la sorgente a pipe accesa"),
            0x4_1000 => (),
            IMAGE => {
                let on = self.get(PLANE) & ON != 0;
                if on {
                    let right = |at: u32| self.get(at) == self.was(at);
                    assert!(self.run.is_some(), "immagine senza pipe");
                    assert!(self.fresh && self.table.clone().step_by(4).all(right), "immagine senza la sua memoria");
                    assert!([PLANE, 0x7_0188, 0x7_01a4].into_iter().all(right) && v == self.was(at) && (!ivy || right(0x7_0184)), "immagine sbagliata");
                } else if self.shown {
                    assert!(self.get(FEED) & 4 == 0 && now >= self.dim + 10_000, "toglie l'immagine a luce accesa");
                    assert_eq!(self.regs.get(&0x4_3408).unwrap_or(&0) & ON, 0, "la pipe si nutriva della sua copia");
                    self.hidden = now;
                }
                self.shown = on;
            }
            _ if at == self.conf() => {
                if v & ON != 0 {
                    for (at, _) in same(self.pc.who).filter(|s| s.1) {
                        assert!(self.get(at) == self.was(at), "la pipe parte con {at:#x} sbagliato");
                    }
                    let ready = if ivy { self.get(PORT) & 1 << 14 != 0 && now >= self.tuned + 200 } else { self.get(SOURCE) == self.was(SOURCE) && self.lock == 2 && self.get(DRAW) >> 8 & 7 == 2 };
                    assert!(old & ON == 0 && (ready || !strict) && v & 0x40 != 0, "la pipe parte fuori ordine");
                    self.run = Some(now);
                } else if self.run.is_some() {
                    assert!(!self.shown && now >= self.hidden + 17_000 && self.get(0x4_1000) & ON != 0, "ferma la pipe con l'immagine");
                    (self.run, self.stop) = (None, now + self.some(17_000));
                }
            }
            0x4_8250 | 0xc_8250 => assert!(!rises(ON) || self.shown && self.get(0xc_2004) | 1 == self.was(0xc_2004) | 1, "lampada fuori ordine"),
            // Quanta luce, a lampada spenta, non resta scritto.
            0x4_8254 | 0xc_8254 if self.get(at - 4) & ON == 0 => {
                self.regs.insert(at, v & 0xffff_0000);
                return;
            }
            _ if ivy && (0xc_7208..=0xc_7210).contains(&at) => assert_eq!(self.get(FEED) >> 16, 0xabcd, "pause senza chiave"),
            _ => assert!(!self.moves() || !same(self.pc.who).any(|s| s == (at, true)), "{at:#x} scritto a pipe accesa"),
        }
        self.regs.insert(at, v);
    }

    /// Cambia il disegno che esce.
    fn draws(&mut self, old: u32, v: u32) {
        if (old ^ v) >> 8 & 7 != 0 {
            assert!(v >> 8 & 7 != 3 || self.run.is_some() && self.dpcd.get(&0x102).unwrap_or(&0) == &0, "immagine a un pannello che si addestra");
            self.since = self.now;
        }
    }

    /// Il comando della corrente.
    fn feed(&mut self, old: u32, v: u32) {
        let (now, ivy) = (self.now, self.ivy());
        let [rise, fall, cycle] = [0xc_7208, 0xc_720c, 0xc_7210].map(|at| self.get(at));
        assert!(!ivy || v >> 16 == 0xabcd, "corrente senza chiave");
        if v & 4 != old & 4 {
            self.dim = now;
            let lamps = LAMPS.iter().all(|&at| self.get(at) == self.was(at) && self.get(at + 4) == self.was(at + 4));
            let ready = self.shown && self.sees() && lamps && now >= self.turn + 100 * (rise as u64 & 0x1fff);
            assert!(v & 4 == 0 || ready || self.deaf, "luce fuori ordine: {:x?} {:?}", self.sent(), self.asks);
        }
        if v & 1 == self.fed as u32 {
            return;
        }
        assert!(now >= self.turn && [rise, fall, cycle].iter().all(|d| *d != 0), "corrente senza pause");
        if self.fed {
            let port = self.get(PORT) & ON != 0;
            assert!(v & 0xf == 0 && !self.shown && port == ivy && (ivy || !self.moves()), "toglie corrente fuori ordine");
            assert!(!self.awake || self.deaf, "toglie corrente a un pannello sveglio");
            self.turn = now + 100 * (fall as u64 >> 16);
            self.rest = self.turn + 100_000 * (cycle as u64 & 0x1f);
        } else {
            // Su Ivy Bridge non parte senza un'uscita accesa, e col PCH che non la vede.
            if ivy && (self.get(PORT) & ON == 0 || !self.get(0xc_2020) & (1 << 30 | 1 << 29 | 1 << 14) != 0 || self.get(0xc_2004) & 1 == 0) {
                return;
            }
            assert!(v & 3 == 3 && now >= self.rest, "dà corrente troppo presto");
            self.turn = now + 100 * (rise as u64 >> 16);
            (self.dpcd, self.awake, self.up, self.lock) = (BTreeMap::new(), self.some(2) == 0, self.turn + self.some(1500), 0);
        }
        self.fed = v & 1 != 0;
    }

    /// Il pannello riceve l'immagine.
    fn sees(&self) -> bool {
        let sent = self.sent().is_some_and(|s| s.2 == 3);
        self.feeds() == ON | 8 && self.awake && self.lock == 2 && self.dpcd[&0x102] == 0 && sent && self.run.is_some()
    }
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Desk>>);

impl Regs for Fake {
    fn r32(&self, at: u32) -> u32 {
        self.0.borrow_mut().read(at)
    }
    fn w32(&mut self, at: u32, v: u32) {
        self.0.borrow_mut().write(at, v)
    }
    fn note(&self, line: std::fmt::Arguments) {
        self.0.borrow_mut().lines.push(line.to_string());
    }
}

impl Host for Fake {
    fn dma(&mut self, _: usize) -> Option<Dma> {
        None
    }
    fn free(&mut self, _: Dma) {}
    fn bus(&self, _: usize, _: usize) -> Option<u64> {
        None
    }
    fn now_us(&self) -> u64 {
        let mut d = self.0.borrow_mut();
        d.now += 20;
        d.now
    }
}

impl Fake {
    fn new(pc: &'static Pc, seed: u64) -> Fake {
        let mut rng = Rng(seed);
        let rates: &[u8] = if pc.who == 1 { &[6, 10] } else { &[6, 10, 20] };
        let (rate, lanes) = (rates[rng.below(rates.len())], [1, 2, 4][rng.below(3)]);
        let mut caps = [0; 15];
        // Versione, velocità e corsie massime, terzo disegno, quanto aspettare fra una lettura e l'altra.
        caps[..3].copy_from_slice(&[[0x11, 0x12][rng.below(2)], 20, 4 | 0x80]);
        caps[14] = [0, 0x80, 1, 2, 0x81][rng.below(5)];
        // Nella prima versione questo bit non vuol dire niente.
        if rng.below(2) == 0 {
            caps[2] |= 0x40;
        }
        let wide = pc.who == 4;
        let base = if wide { 4 << 20 } else { 2 << 20 } + rng.below(2000) as u32 * if wide { 8 } else { 4 };
        let mut d = Desk {
            pc,
            now: 5_000_000,
            touched: 0,
            regs: (0..6).map(|i| (AUX + 4 * i, 0)).chain([(0x10_1008, 0)]).collect(),
            first: BTreeMap::new(),
            table: base..base + 300 * if wide { 8 } else { 4 },
            fresh: true,
            fed: true,
            turn: 0,
            rest: 0,
            dim: 0,
            busy: 0,
            hush: 0,
            caps,
            dpcd: [(0x100, rate), (0x101, lanes | (rng.below(2) as u8) << 7)].into(),
            up: 0,
            awake: true,
            deaf: false,
            asks: [vec![], vec![]],
            at: 0,
            times: 0,
            lock: 2,
            since: 0,
            looks: 0,
            looked: 0,
            sulk: 0,
            began: 0,
            lit: 0,
            still: true,
            tuned: 0,
            source: 0,
            locked: 0,
            well: NEVER,
            run: None,
            stop: 0,
            shown: true,
            hidden: 0,
            lines: vec![],
            rng,
        };
        d.power(true);
        if pc.who > 1 {
            d.regs.insert(0x4_2014, pc.fuse);
        }
        d.first = d.regs.clone();
        Fake(Rc::new(RefCell::new(d)))
    }

    fn find(&self) -> Option<Panel<Fake, Fake>> {
        let card = self.0.borrow().card();
        Panel::find(self.clone(), self.clone(), card)
    }

    /// Qualcuno ha cambiato la luce.
    fn dim(&self) {
        let mut d = self.0.borrow_mut();
        for at in LAMPS {
            let v = 0x0a00_0000 | 1 + d.rng.below(0xa00) as u32;
            d.regs.insert(at + 4, v);
            d.first.insert(at + 4, v);
        }
    }

    /// L'immagine è quella di prima, e ogni registro è com'era.
    fn check(&self) {
        let d = self.0.borrow();
        assert!(d.shown && d.sees() && d.get(FEED) & 0xf == 7, "schermo nero: {:?}", d.lines);
        for (&at, &v) in &d.first {
            let free = match at {
                _ if (AUX..AUX + 24).contains(&at) => !0,
                // La forza la decide il pannello; il bit 2 dice solo che c'è.
                PORT => 0x3f << 22 | 1 << 2,
                DRAW => 1 << 6,
                CLOCK | 0x4_5404 | 0x4_3408 | 0x10_1008 => !0,
                0xc_2020 if d.ivy() => 1 << 30 | 1 << 29 | 1 << 14,
                0xc_2004 if d.ivy() => 1,
                _ => 0,
            };
            assert_eq!(d.get(at) & !free, v & !free, "{at:#x} non è tornato com'era");
        }
    }
}

#[test]
fn schermo_dopo_il_sonno() {
    for (pc, seed) in PCS.iter().flat_map(|pc| (0..60).map(move |s| (pc, s))) {
        let f = Fake::new(pc, seed);
        let mut p = f.find().unwrap_or_else(|| panic!("{} {seed}: {:?}", pc.name, f.0.borrow().lines));
        f.check();
        for how in 0..4 {
            f.dim();
            p.sleep();
            f.0.borrow_mut().s3(how);
            let from = f.0.borrow().now;
            assert!(p.wake(), "{} {seed}: {:?}", pc.name, f.0.borrow().lines);
            f.check();
            assert!(f.0.borrow().now - from < 2_000_000);
        }
    }
}

/// Un pannello che non risponde più: si va avanti, in pochi secondi. Uno fatto in un altro modo: non si tocca.
#[test]
fn schermo_che_non_torna() {
    for pc in &PCS {
        let f = Fake::new(pc, 1);
        let mut p = f.find().unwrap();
        p.sleep();
        f.0.borrow_mut().s3(0);
        f.0.borrow_mut().deaf = true;
        let from = f.0.borrow().now;
        assert!(!p.wake());
        let d = f.0.borrow();
        assert!(d.now - from < 4_000_000 && d.run.is_some() && d.shown && d.get(FEED) & 0xf == 7);
        assert!(d.lines[0].contains("CATTIVO"), "{:?}", d.lines);
        drop(d);
        for (at, bit) in [(PORT, ON), (PLANE, ON), (IMAGE, 1 << 12), (if pc.who == 1 { PORT } else { SOURCE }, if pc.who == 1 { 1 << 29 } else { 1 << 13 })] {
            let f = Fake::new(pc, 2);
            *f.0.borrow_mut().regs.get_mut(&at).unwrap() ^= bit;
            assert!(f.find().is_none(), "{at:#x} {bit:#x}");
            assert!(f.0.borrow().lines[0].contains("non si riaccende"));
        }
        // Non risponde, o dice di avere altre corsie.
        let f = Fake::new(pc, 3);
        f.0.borrow_mut().deaf = true;
        assert!(f.find().is_none());
        let f = Fake::new(pc, 3);
        *f.0.borrow_mut().dpcd.get_mut(&0x101).unwrap() ^= 1;
        assert!(f.find().is_none());
    }
}
