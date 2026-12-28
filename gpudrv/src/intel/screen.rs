//! Lo schermo interno dopo la sospensione (S3), da Ivy Bridge a Broadwell. Nel sonno la scheda dimentica
//! tutto tranne la RAM, e il firmware, che lo schermo l'aveva acceso, non torna.
//!
//! Nessun modo video scelto da noi: prima di dormire si leggono i registri dello schermo acceso, al
//! risveglio si riscrivono nell'ordine che vuole la scheda. Da capo si rifà ciò che non si può copiare: la
//! corrente del pannello e l'addestramento del collegamento, in cui il pannello dice che cosa sente e
//! quanto forte vuole il segnale.
//!
//! Registri, tempi e ordine da i915 (Linux, `drivers/gpu/drm/i915/display`, Copyright © Intel Corporation,
//! licenza MIT). Mai provato su un pannello vero: `tests/intel/screen.rs` ne imita uno.

use alloc::collections::BTreeMap;

use haiku_gpu::host::Host;

use super::chip::{Hw, Model, BDW, HSW, IVB};
use super::{Card, Regs};
use crate::board::PAGE;

const DDI: u16 = HSW | BDW;
const ALL: u16 = IVB | DDI;
const ON: u32 = 1 << 31;

/// L'uscita verso il pannello: forza del segnale (27:22), corsie; su Ivy Bridge anche il disegno che manda
/// e il suo orologio (bit 14).
const PORT: u32 = 0x6_4000;
/// Il disegno che manda, da Haswell in poi.
const DRAW: u32 = 0x6_4040;
/// Il canale di servizio col pannello: comando, poi cinque parole di dati.
const AUX: u32 = 0x6_4010;
/// La corrente del pannello: stato, comando, pause di accensione, di spegnimento e fra i due.
const POWER: u32 = 0xc_7200;
/// Da quale pipe prende il pannello, da Haswell in poi.
const SOURCE: u32 = 0x6_f400;
/// L'orologio dello schermo, da Haswell in poi.
const CLOCK: u32 = 0x13_0040;
/// L'immagine: come è fatta, e dove sta (scriverlo la fa partire).
const PLANE: u32 = 0x7_0180;
const IMAGE: u32 = 0x7_019c;
/// La luce: comando e quanta, dalla scheda e dal chip accanto (il PCH); e il suo bit nella corrente.
const LAMPS: [u32; 2] = [0x4_8250, 0xc_8250];
const LIGHT: u32 = 1 << 2;

/// Che cosa manda l'uscita, oltre ai disegni dell'addestramento: niente, o l'immagine.
const IDLE: u32 = 2;
const PICTURE: u32 = 3;

/// Registri in fila: di quali famiglie, il primo, quanti.
type Run = (u16, u32, u32);

/// I primi da rimettere: correzioni della scheda e del PCH, niente testo VGA, zone a piastrelle, pause
/// della corrente, che cosa vuol dire ogni forza del segnale.
const BASE: &[Run] = &[
    (DDI, 0x4_6408, 1),
    (IVB, 0x4_5010, 1),
    (ALL, 0x4_1000, 1),
    (IVB, 0x4_2000, 2),
    (IVB, 0x4_200c, 1),
    (IVB, 0x4_2020, 1),
    (DDI, 0x4_2080, 1),
    (DDI, 0x4_20b0, 1),
    (DDI, 0x4_20cc, 1),
    (ALL, 0x10_0000, 64),
    (ALL, 0x10_1000, 1),
    (ALL, 0xc_2000, 2),
    (ALL, 0xc_2020, 1),
    (ALL, 0xc_6204, 1),
    (DDI, 0xf_0060, 1),
    (ALL, 0xc_7208, 3),
    (DDI, 0x6_4e00, 20),
];

/// Quelli della pipe, da ferma: rapporti fra gli orologi, tempi, misure, ingrandimento, colori, scorte.
const PIPE: &[Run] = &[
    (IVB, 0x6_0030, 8),
    (DDI, 0x6_f030, 8),
    (IVB, 0x6_0028, 1),
    (DDI, 0x6_f028, 1),
    (IVB, 0x6_0000, 6),
    (DDI, 0x6_f000, 6),
    (ALL, 0x6_001c, 1),
    (DDI, 0x6_f410, 1),
    (BDW, 0x7_0030, 1),
    (ALL, 0x6_8080, 1),
    (ALL, 0x6_8070, 2),
    (ALL, 0x4_9010, 7),
    (ALL, 0x4_9030, 3),
    (ALL, 0x4_9040, 3),
    (ALL, 0x4_a480, 1),
    (ALL, 0x4_a000, 256),
    (DDI, 0x4_5270, 1),
    (ALL, 0x4_5100, 1),
    (ALL, 0x4_5108, 3),
    (ALL, 0x4_5120, 3),
    (ALL, 0x4_5000, 1),
    (IVB, 0x4_5004, 1),
    (DDI, 0x4_5260, 1),
];

/// L'immagine: passo, da dove comincia, come è fatta, dove sta.
const SHOW: &[Run] = &[(ALL, 0x7_0188, 1), (IVB, 0x7_0184, 1), (ALL, 0x7_01a4, 1), (ALL, PLANE, 1), (ALL, IMAGE, 1)];

/// Quelli che si riscrivono uno per uno.
const EACH: &[Run] = &[
    (ALL, PORT, 1),
    (DDI, DRAW, 1),
    (DDI, SOURCE, 1),
    (IVB, 0x7_0008, 1),
    (DDI, 0x7_f008, 1),
    (IVB, 0xc_6200, 1),
    (ALL, LAMPS[0], 2),
    (ALL, LAMPS[1], 2),
];

/// Lo schermo interno acceso dal firmware, che si sa spegnere e riaccendere.
pub struct Panel<H, R> {
    hw: Hw<H, R>,
    /// Haswell a basso consumo: il suo orologio è un altro.
    low: bool,
    /// Le voci della tabella globale che mostrano l'immagine.
    frame: Run,
    /// I registri com'erano prima di dormire.
    kept: BTreeMap<u32, u32>,
    /// Ciò che il pannello dice di sé, e del collegamento: velocità (in 0,27 Gbit/s) e corsie.
    caps: [u8; 15],
    link: [u8; 2],
}

/// I registri di `list` che questa scheda ha.
fn each(model: Model, list: &[Run]) -> impl Iterator<Item = u32> + '_ {
    list.iter().filter(move |r| model.is(r.0)).flat_map(|&(_, at, n)| (at..at + 4 * n).step_by(4))
}

impl<H: Host, R: Regs> Panel<H, R> {
    /// Guarda com'è acceso lo schermo e prova il canale di servizio, senza cambiare niente. Se è fatto in un
    /// modo che qui non si sa rifare, meglio saperlo prima di dormire.
    pub fn find(host: H, io: R, card: Card) -> Option<Self> {
        let model = Model::find(card.name).filter(|m| m.is(ALL))?;
        let (f, table, words) = (card.screen?, card.bar / 2, if model.ver == 7 { 1 } else { 2 });
        let (from, to) = ((f.at / PAGE) as u32, (f.at + f.pitch as u64 * f.h as u64).div_ceil(PAGE) as u32);
        let mut p = Panel {
            hw: Hw { host, io, model, table },
            low: card.device >> 8 == 0x0a,
            frame: (ALL, table + 4 * words * from, words * (to - from)),
            kept: BTreeMap::new(),
            caps: [0; 15],
            link: [0; 2],
        };
        // Accesa, dalla prima pipe, e con l'immagine su cui si disegna.
        let [port, source, plane, image] = [PORT, if model.ivy() { PORT } else { SOURCE }, PLANE, IMAGE].map(|at| p.r(at));
        let (first, lanes) = if model.ivy() {
            (port >> 29 & 3 == 0, (port >> 19 & 7) + 1)
        } else {
            (source & (ON | 7 << 24 | 3 << 12) == ON | 2 << 24, (port >> 1 & 7) + 1)
        };
        let (mut caps, mut link) = (p.caps, p.link);
        let on = first && port & plane & ON != 0 && image / PAGE as u32 == from;
        let talks = on && p.talk(0, &[], &mut caps) && p.talk(0x100, &[], &mut link);
        (p.caps, p.link) = (caps, link);
        let ok = talks && [6, 10, 20].contains(&link[0]) && link[1] as u32 & 0x1f == lanes;
        if ok {
            p.hw.io.note(format_args!("pannello: {lanes} corsie a {} Mbit/s, dopo il sonno si riaccende", link[0] as u32 * 270));
        } else {
            p.hw.io.note(format_args!("pannello: dopo il sonno non si riaccende ({port:#x} {source:#x} {plane:#x} {image:#x} {link:x?})"));
        }
        ok.then_some(p)
    }

    /// Prima di dormire: ricorda tutto, anche la luce che c'è adesso, e spegne.
    pub fn sleep(&mut self) {
        self.well();
        for list in [BASE, PIPE, SHOW, EACH, &[self.frame]] {
            for at in each(self.hw.model, list) {
                self.kept.insert(at, self.r(at));
            }
        }
        self.dark();
    }

    /// Dopo il sonno: rimette tutto e riaccende. Falso = il pannello non sente bene; si va avanti lo stesso,
    /// che peggio di nero non può andare.
    pub fn wake(&mut self) -> bool {
        let (ivy, from) = (self.hw.model.ivy(), self.hw.host.now_us());
        self.well();
        // La chiave di Ivy Bridge, che vale anche per le pause.
        self.feed(0, 0);
        // Il firmware può averlo già acceso a modo suo: si riparte da spento.
        if [POWER, PORT, self.pipe()].iter().any(|&at| self.r(at) & ON != 0) {
            self.dark();
        }
        self.back(BASE);
        self.back(&[self.frame]);
        self.hw.flush();
        if ivy {
            // L'orologio che il PCH manda alla scheda: prima la sorgente, poi l'uscita.
            let v = self.was(0xc_6200);
            for v in [v & !(3 << 13), v] {
                self.w(0xc_6200, v);
                self.pause(200);
            }
            // Senza, la corrente del pannello non parte finché non c'è un'uscita accesa.
            self.set(0xc_2020, 0, 1 << 30 | 1 << 29 | 1 << 14);
            self.set(0xc_2004, 0, 1);
        } else if self.r(CLOCK) & (3 << 30 | 3 << 21) != 1 << 30 {
            // Spento, o al suo posto ne gira un altro.
            self.set(CLOCK, 1 << 22, 0);
            self.set(CLOCK, 1 << 31, 0);
            self.hw.until(5_000, |r| r.r32(CLOCK) & 1 << 30 != 0);
            self.set(CLOCK, 1 << 21, 0);
            self.hw.until(1_000, |r| r.r32(CLOCK) & 1 << 19 == 0);
        }
        let ok = self.light();
        let (ms, clock) = ((self.hw.host.now_us() - from) / 1000, self.r(if ivy { PORT } else { CLOCK }));
        self.hw.io.note(format_args!("pannello riacceso in {ms} ms, collegamento {} ({clock:#x})", if ok { "buono" } else { "CATTIVO" }));
        ok
    }

    /// Riaccende, nell'ordine di ogni famiglia: Ivy Bridge vuole la pipe prima dell'uscita, le altre dopo.
    fn light(&mut self) -> bool {
        let ivy = self.hw.model.ivy();
        if ivy {
            self.run();
            self.port(true);
        }
        self.power(true);
        if !ivy {
            // La PLL dello schermo sa già fare le tre velocità, qualunque usasse il firmware.
            self.w(0x4_6100, match self.link[0] { 20 => 0, 10 => 1, _ => 2 } << 29);
        }
        // Si sveglia anche il pannello, che può metterci un po'.
        let _ = (0..3).any(|_| self.talk(0x600, &[1], &mut []) || { self.pause(1_000); false });
        let ok = (0..3).any(|n| {
            // Chi riprova riparte dall'uscita spenta; Ivy Bridge, che ha già la pipe accesa, no.
            if n > 0 && !ivy {
                self.port(false);
            }
            self.port(true);
            self.train()
        });
        if !ivy {
            self.run();
        }
        self.draw(PICTURE);
        self.back(SHOW);
        // La luce per ultima, a immagine ferma. Quanta, vale solo da accesa.
        self.pause(100 * (self.r(POWER + 8) & 0x1fff) as u64);
        for at in LAMPS {
            let (how, much) = (self.was(at), self.was(at + 4));
            for (at, v) in [(at + 4, much), (at, how & !ON), (at, how), (at + 4, much)] {
                self.w(at, v);
            }
        }
        self.feed(0, LIGHT);
        ok
    }

    /// Spegne: luce, immagine, pipe, uscita, corrente. Ivy Bridge toglie la corrente al pannello prima.
    fn dark(&mut self) {
        let (ivy, pipe) = (self.hw.model.ivy(), self.pipe());
        self.feed(LIGHT, 0);
        self.pause(100 * (self.r(POWER + 12) & 0x1fff) as u64);
        LAMPS.iter().for_each(|&at| self.set(at, ON, 0));
        if self.hw.model.is(HSW) {
            // Lo schermo che si nutre della copia nella pipe: senza immagine non può stare.
            self.w(0x4_3408, 0);
        }
        // Anche il testo VGA, se il firmware era tornato a quello.
        self.set(0x4_1000, 0, ON);
        self.set(PLANE, ON, 0);
        self.w(IMAGE, 0);
        // Vale dal prossimo fotogramma.
        self.pause(50_000);
        if ivy {
            self.talk(0x600, &[2], &mut []);
            self.power(false);
        }
        self.set(pipe, ON, 0);
        self.hw.until(100_000, |r| r.r32(pipe) & 1 << 30 == 0);
        if !ivy {
            self.set(SOURCE, ON | 7 << 28 | 7 << 24, 0);
        }
        [0x6_8080, 0x6_8070, 0x6_8074].iter().for_each(|&at| self.w(at, 0));
        if !ivy {
            self.talk(0x600, &[2], &mut []);
        }
        self.port(false);
        if ivy {
            self.set(PORT, 1 << 14, 0);
            self.pause(200);
        } else {
            self.power(false);
            self.w(0x4_6100, 7 << 29);
        }
    }

    /// Fa partire la pipe com'era; poi le righe devono cominciare a scorrere.
    fn run(&mut self) {
        let (ivy, pipe) = (self.hw.model.ivy(), self.pipe());
        if ivy {
            // L'orologio dell'uscita: prima quanto va veloce, poi acceso.
            for (v, us) in [(0, 500), (1 << 14, 200)] {
                self.w(PORT, self.wires() | v);
                self.pause(us);
            }
        }
        self.back(PIPE);
        let how = self.was(pipe) & !(ON | 1 << 30);
        self.w(pipe, how);
        self.back(&[(DDI, SOURCE, 1)]);
        self.w(pipe, how | ON);
        let line = self.r(0x7_0000);
        self.hw.until(100_000, |r| r.r32(0x7_0000) != line);
    }

    /// L'uscita da spenta, col segnale più debole: restano corsie, verso, cornici, velocità.
    fn wires(&self) -> u32 {
        self.was(PORT) & if self.hw.model.ivy() { 3 << 29 | 7 << 19 | 1 << 18 | 3 << 16 | 1 << 15 | 3 << 3 } else { 1 << 16 | 1 << 4 | 7 << 1 }
    }

    /// Accende l'uscita, che manda il primo disegno, o la spegne.
    fn port(&mut self, on: bool) {
        let (ivy, v) = (self.hw.model.ivy(), self.wires());
        match on {
            true if ivy => self.w(PORT, v | 1 << 14 | ON),
            true => {
                self.w(DRAW, ON | self.was(DRAW) & 1 << 18);
                self.w(PORT, v);
                self.w(PORT, v | ON);
                self.pause(600);
            }
            false => {
                self.draw(IDLE);
                self.set(PORT, ON, 0);
                if !ivy {
                    self.set(DRAW, ON, 0);
                    self.hw.until(10_000, |r| r.r32(PORT) & 1 << 7 != 0);
                }
            }
        }
    }

    /// Dà o toglie corrente al pannello, e aspetta che la scheda abbia finito tutti i passi.
    fn power(&mut self, on: bool) {
        const MOVING: u32 = ON | 3 << 28;
        if on {
            // Fra uno spegnimento e un'accensione il pannello vuole una pausa: la conta la scheda.
            self.hw.until(5_000_000, |r| r.r32(POWER) & (MOVING | 1 << 27 | 0xf) == 0);
            self.feed(0, 3);
            self.hw.until(5_000_000, |r| r.r32(POWER) & (MOVING | 0xf) == ON | 8);
        } else {
            self.feed(0xf, 0);
            self.hw.until(5_000_000, |r| r.r32(POWER) & MOVING == 0);
        }
    }

    /// Il comando della corrente; Ivy Bridge lo ascolta solo con la sua chiave.
    fn feed(&mut self, clear: u32, set: u32) {
        let key = if self.hw.model.ivy() { 0xabcd << 16 } else { 0 };
        let v = self.r(POWER + 4) & 0xffff & !clear | set | key;
        self.w(POWER + 4, v);
    }

    /// La parte di scheda dove sta l'ingrandimento, che di solito dorme.
    fn well(&mut self) {
        if !self.hw.model.ivy() {
            self.w(0x4_5404, ON);
            self.hw.until(20_000, |r| r.r32(0x4_5404) & 1 << 30 != 0);
        }
    }

    /// Addestra il collegamento, prima a ritrovare l'orologio, poi a distinguere i simboli.
    fn train(&mut self) -> bool {
        let (link, mut set) = (self.link, 0);
        let second = if !self.hw.model.ivy() && self.caps[0] >= 0x12 && self.caps[2] & 0x40 != 0 { 3 } else { 2 };
        let ok = self.talk(0x107, &[0, 1], &mut [])
            && self.talk(0x100, &link, &mut [])
            && self.round(1, 80, 100, &mut set)
            && self.round(second, 5, 400, &mut set);
        self.talk(0x102, &[0], &mut []);
        self.draw(IDLE);
        ok
    }

    /// Manda il disegno `n` finché il pannello lo riconosce, con la forza `set` che chiede lui: tensione nei
    /// bit 1:0, spinta sui fronti in 4:3, e i bit che dicono «di più non si può».
    fn round(&mut self, n: u8, tries: u32, us: u64, set: &mut u8) -> bool {
        let (lanes, high) = ((self.link[1] & 0x1f) as usize, if self.hw.model.ivy() { 2 } else { 3 });
        let us = match self.caps[14] & 0x7f {
            0 => us,
            n => n.min(4) as u64 * 4_000,
        };
        self.level(*set);
        self.draw([0, 0, 1, 4][n as usize]);
        let mut told = [*set; 5];
        told[0] = n | 0x20;
        let mut heard = self.talk(0x102, &told[..1 + lanes], &mut []);
        let (mut asked, mut same, mut top) = ([0; 2], 1, false);
        for _ in 0..tries {
            self.pause(us);
            let mut s = [0; 6];
            if !heard || !self.talk(0x202, &[], &mut s) {
                return false;
            }
            // Quattro bit per corsia: ha l'orologio, è pareggiata, distingue i simboli; dal quinto byte, che
            // cosa chiede.
            let lane = |at: usize, i: usize| s[at + i / 2] >> (4 * (i % 2)) & 0xf;
            let all = |bits: u8| (0..lanes).all(|i| lane(0, i) & bits == bits);
            if all(1) && (n == 1 || all(7) && s[2] & 1 != 0) {
                return true;
            }
            let stuck = if n == 1 { same == 5 || top } else { !all(1) };
            if stuck {
                return false;
            }
            let most = |shift: u8| (0..lanes).map(|i| lane(4, i) >> shift & 3).max().unwrap_or(0);
            let p = most(2).min(high);
            let v = most(0).min(3 - p).min(2);
            top = v == 2 && p == 1;
            *set = v | ((v == 2) as u8) << 2 | p << 3 | ((p == high) as u8) << 5;
            self.level(*set);
            heard = self.talk(0x103, &[*set; 4][..lanes], &mut []);
            same = if s[4..] == asked { same + 1 } else { 1 };
            asked.copy_from_slice(&s[4..]);
        }
        false
    }

    fn draw(&mut self, what: u32) {
        self.set(if self.hw.model.ivy() { PORT } else { DRAW }, 7 << 8, what << 8);
    }

    fn level(&mut self, set: u8) {
        let (v, p) = (set as usize & 3, set as usize >> 3 & 3);
        let code = if self.hw.model.ivy() {
            [[0x24, 0x2a, 0x2f], [0x30, 0x36, 0x2f], [0x38, 0x3e, 0]][v][p]
        } else {
            // La riga della tabella che il firmware ha riempito.
            ([0, 4, 7][v] + p as u32) << 2
        };
        self.set(PORT, 0x3f << 22, code << 22);
    }

    /// Un messaggio sul canale di servizio, al registro `at` del pannello: gli dà `give`, o legge `take`. Può
    /// rispondere «non adesso», o non sentire: si riprova, tante volte quante ne vuole lo standard.
    fn talk(&mut self, at: u32, give: &[u8], take: &mut [u8]) -> bool {
        let (read, n) = (give.is_empty(), give.len().max(take.len()));
        let mut m = [0; 20];
        m[..4].copy_from_slice(&[if read { 0x90 } else { 0x80 }, (at >> 8) as u8, at as u8, n as u8 - 1]);
        m[4..][..give.len()].copy_from_slice(give);
        // Finito, nessuno ha risposto, risposta rovinata: si cancellano riscrivendoli.
        const DONE: u32 = 1 << 30;
        const BAD: u32 = 1 << 28 | 1 << 25;
        let wait = (self.hw.model.is(BDW) as u32) << 26;
        let go = ON | DONE | BAD | wait | (4 + give.len() as u32) << 20 | 3 << 16 | self.beat();
        (0..32).any(|_| {
            for (i, w) in (1..).zip(m.chunks_exact(4)) {
                self.w(AUX + 4 * i, u32::from_be_bytes([w[0], w[1], w[2], w[3]]));
            }
            self.w(AUX, go);
            self.hw.until(10_000, |r| r.r32(AUX) & ON == 0);
            let end = self.r(AUX);
            self.w(AUX, end & !ON | DONE | BAD);
            let byte = |i: usize| (self.r(AUX + 4 + (i as u32 & !3)) >> (24 - 8 * (i % 4))) as u8;
            // Il primo byte dice com'è andata: zero è «fatto».
            let ok = end & (ON | DONE | BAD) == DONE && (end >> 20 & 0x1f) as usize == 1 + take.len() && byte(0) >> 4 & 3 == 0;
            if ok {
                take.iter_mut().enumerate().for_each(|(i, b)| *b = byte(1 + i));
            } else {
                self.pause(500);
            }
            ok
        })
    }

    /// Quanto va diviso l'orologio dello schermo perché il canale di servizio vada a 2 MHz.
    fn beat(&self) -> u32 {
        let v = if self.hw.model.ivy() { 0 } else { self.r(CLOCK) };
        match v >> 26 & 3 {
            _ if self.hw.model.ivy() => 200,
            0 => 225,
            _ if self.r(0x4_2014) & 1 << 24 != 0 => 225,
            _ if self.hw.model.is(HSW) => if self.low { 169 } else { 270 },
            1 => 270,
            2 => 169,
            _ => 338,
        }
    }

    /// Il comando della pipe del pannello.
    fn pipe(&self) -> u32 {
        if self.hw.model.ivy() { 0x7_0008 } else { 0x7_f008 }
    }

    fn back(&mut self, list: &[Run]) {
        for at in each(self.hw.model, list) {
            self.w(at, self.was(at));
        }
    }

    fn was(&self, at: u32) -> u32 {
        self.kept.get(&at).copied().unwrap_or(0)
    }

    fn r(&self, at: u32) -> u32 {
        self.hw.io.r32(at)
    }

    fn w(&mut self, at: u32, v: u32) {
        self.hw.io.w32(at, v)
    }

    fn set(&mut self, at: u32, clear: u32, set: u32) {
        self.w(at, self.r(at) & !clear | set);
    }

    fn pause(&self, us: u64) {
        self.hw.until(us, |_| false);
    }
}
