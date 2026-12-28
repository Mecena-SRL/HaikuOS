//! Una scheda AMD finta, dalla prima GCN alle RDNA 3, nella parte che riguarda i monitor. Dove sta ogni registro lo dice
//! `amd.tsv`, fatta dai file di Linux e non dal driver: chi scrive altrove, o fuori tempo, trova un errore.
use core::fmt::Arguments;

use haiku_gpudrv::amd::{sound, Regs};

use super::*;

const TABLE: &str = include_str!("amd.tsv");
const CHIPS: [&str; 10] = ["Tahiti", "Hawaii", "Tonga", "Polaris 10", "Vega 10", "Raven", "Navi 14", "Navi 21", "Rembrandt", "Navi 31"];
/// Un registro: nome, e di quale uscita, immagine, presa o canale.
type Reg = (&'static str, u32);

/// Un'uscita accesa: chi la manda fuori, chi fa i pacchetti, l'immagine, il canale di servizio, com'è accesa.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Lit {
    back: u32,
    front: u32,
    head: u32,
    line: u32,
    mode: u32,
}

impl Lit {
    fn plug(&self) -> u32 {
        5 - self.back
    }
}

struct Card {
    clock: Clock,
    chip: usize,
    map: HashMap<u32, Reg>,
    regs: HashMap<Reg, u32>,
    lit: Vec<Lit>,
    monitors: Vec<(u32, Monitor)>,
    /// Punti di un'immagine, coi bordi, e quanti al secondo.
    size: (u64, u64),
    hz: u64,
    /// Le prese della parte audio.
    ends: HashMap<(u32, u32), u32>,
    /// Il canale DisplayPort: i byte da mandare, quelli arrivati, a che punto si è, e chi lo tiene.
    out: Vec<u8>,
    back: Vec<u8>,
    at: usize,
    slow: u32,
    busy: u32,
    /// Richieste a un canale dove non c'è nessuno.
    lost: u32,
    /// L'avviso dell'immagine passato dalla porta sola.
    door: Vec<u32>,
    log: RefCell<Vec<String>>,
}

impl Card {
    fn get(&self, name: &'static str, i: u32) -> u32 {
        *self.regs.get(&(name, i)).unwrap_or(&0)
    }
    fn first(&self) -> bool {
        self.chip == 0
    }
    /// Il canale `i` parla coi due fili, o col DisplayPort.
    fn pad(&self, i: u32, dp: bool) {
        assert_eq!(self.get("DDC_MASK", i) >> 16 & 1 == 1, dp, "presa {i}");
        if self.chip >= 6 {
            assert_eq!(self.get("DC_GPIO_AUX_CTRL_5", 0) >> (12 + i) & 1 == 0, dp, "presa {i}");
            assert!(dp || self.get("PHY_AUX_CNTL", 0) >> (10 + 2 * i) & 3 == 1);
        }
    }

    fn talk(&mut self, i: u32) {
        self.pad(i, true);
        assert_eq!((self.get("AUX_CONTROL", i) & 0x11, self.get("AUX_ARB_CONTROL", i) >> 2 & 3), (1, 1), "canale non preso");
        assert_eq!(self.get("AUX_SW_STATUS", i) & 1, 0, "la risposta di prima non è stata tolta");
        let o = std::mem::take(&mut self.out);
        assert_eq!(self.get("AUX_SW_CONTROL", i) >> 16 & 31, o.len() as u32);
        let (how, to) = (o[0] >> 4, (o[0] as u32 & 15) << 16 | (o[1] as u32) << 8 | o[2] as u32);
        let n = o.get(3).map_or(0, |n| *n as usize + 1);
        let give = o.get(4..).unwrap_or(&[]);
        assert_eq!(give.len(), if how & 1 == 0 { n } else { 0 });
        let plug = self.get("AUX_CONTROL", i) >> 20 & 7;
        let v = match self.monitors.iter_mut().find(|m| m.0 == i) {
            // Non c'è nessuno: se n'accorge dalla presa, o a furia di aspettare.
            _ if !self.lit.iter().any(|o| o.plug() == plug) => 1 << 9,
            None => {
                self.lost += 1;
                1 << 7
            }
            Some(m) => {
                let (r, b) = m.1.aux(how, to, give, n);
                self.back = [vec![r << 4], b].concat();
                (self.back.len() as u32) << 24
            }
        };
        (self.at, self.slow) = (0, 2);
        self.regs.insert(("AUX_SW_STATUS", i), v | 1);
    }

    /// Un'uscita accesa in HDMI o DisplayPort coi pacchetti pronti: si guarda quando partono i campioni.
    fn ready(&self, i: u32) {
        let o = self.lit.iter().find(|o| o.front == i).expect("un'uscita spenta");
        let has = |name, bits: u32, want: u32| assert_eq!(self.get(name, i) & bits, want, "{name}");
        if self.chip >= 3 {
            has("AFMT_CNTL", 1, 1);
        }
        if self.chip >= 7 {
            has("AFMT_MEM_PWR", 0x31, 1);
        }
        assert!(self.ends[&(self.get("AFMT_AUDIO_SRC_CONTROL", i), 0x54)] == 1 << 31, "il monitor non è annunciato");
        has("AFMT_AUDIO_PACKET_CONTROL2", 0x1000_ff01, 0xff00);
        has("AFMT_60958_0", 15 << 20, 1 << 20);
        has("AFMT_60958_1", 15 << 20, 2 << 20);
        has("AFMT_60958_2", 0xff_ffff, 0x87_6543);
        has("AFMT_AUDIO_PACKET_CONTROL", 1 << 26, 1 << 26);
        has("AFMT_INFOFRAME_CONTROL0", 1 << 7, 1 << 7);
        if o.mode == 0 {
            has("DP_SEC_AUD_N", !0, 0x8000);
            has("DP_SEC_TIMESTAMP", !0, 1);
            has("DP_SEC_CNTL", !0, 0x1111);
            return;
        }
        has("HDMI_AUDIO_PACKET_CONTROL", 0x30, 0x10);
        has("HDMI_ACR_PACKET_CONTROL", 1 << 31 | 0x1100, 0x1000);
        has("HDMI_VBI_PACKET_CONTROL", 0x31, 0x31);
        has("HDMI_INFOFRAME_CONTROL0", 0x30, 0x30);
        has("HDMI_INFOFRAME_CONTROL1", 0x3f00, 0x200);
        // La regola dell'HDMI: 128 * campioni al secondo = punti al secondo * N / CTS.
        for (cts, n, hz) in [("HDMI_ACR_32_0", "HDMI_ACR_32_1", 32_000), ("HDMI_ACR_44_0", "HDMI_ACR_44_1", 44_100), ("HDMI_ACR_48_0", "HDMI_ACR_48_1", 48_000)] {
            let got = self.hz * self.get(n, i) as u64 / (self.get(cts, i) >> 12) as u64;
            assert!(got.abs_diff(128 * hz) < hz / 8, "{cts}: {got}");
        }
    }

    /// L'avviso dell'immagine, com'è arrivato: intestazione e contenuto.
    fn picture(&self, i: u32) -> Vec<u8> {
        let w = |names: &[&'static str]| names.iter().flat_map(|n| self.get(n, i).to_le_bytes()).collect::<Vec<u8>>();
        let (head, body) = match self.chip {
            0..=4 => {
                assert_eq!((self.get("HDMI_INFOFRAME_CONTROL0", i) & 3, self.get("HDMI_INFOFRAME_CONTROL1", i) & 0x3f), (3, 2));
                let b = w(&["AFMT_AVI_INFO0", "AFMT_AVI_INFO1", "AFMT_AVI_INFO2", "AFMT_AVI_INFO3"]);
                (vec![0x82, b[15], 13], b[..14].to_vec())
            }
            5 | 6 => {
                assert_eq!((self.get("AFMT_VBI_PACKET_CONTROL", i) >> 28, self.get("AFMT_VBI_PACKET_CONTROL1", i)), (0, 4));
                (w(&["AFMT_GENERIC_HDR"])[..3].to_vec(), w(&["AFMT_GENERIC_0", "AFMT_GENERIC_1", "AFMT_GENERIC_2", "AFMT_GENERIC_3"])[..14].to_vec())
            }
            _ => {
                assert_eq!((self.get("VPG_GSP_IMMEDIATE_UPDATE_CTRL", i), self.get("VPG_MEM_PWR", i) & 0x11, self.door.len()), (1, 1, 9));
                let b: Vec<u8> = self.door.iter().flat_map(|w| w.to_le_bytes()).collect();
                (b[..3].to_vec(), b[4..18].to_vec())
            }
        };
        if self.chip > 4 {
            assert_eq!((self.get("HDMI_GENERIC_PACKET_CONTROL0", i) & 3, self.get("HDMI_GENERIC_PACKET_CONTROL1", i) & 0xffff), (3, 2));
        }
        [head, body].concat()
    }
}

#[derive(Clone)]
struct Io(Rc<RefCell<Card>>);

impl Regs for Io {
    fn r32(&self, at: u32) -> u32 {
        let c = &mut *self.0.borrow_mut();
        let now = c.clock.tick(5);
        // Le uscite e le prese che questa scheda non ha danno zero.
        let Some(&(name, i)) = c.map.get(&at) else { return 0 };
        let v = c.get(name, i);
        match name {
            "STATUS_POSITION" => {
                let (w, h) = c.size;
                let dot = now * (c.hz / 10_000) / 1000 % (w * h);
                ((dot % w) as u32) << 16 | (dot / w) as u32
            }
            "ENDPOINT_DATA" => {
                let reg = c.get("ENDPOINT_INDEX", i);
                assert!(reg < 0x80);
                if reg == 0x56 { [0x185600f0, 0x585600f0][(i == 2) as usize] } else { *c.ends.get(&(i, reg)).unwrap_or(&0) }
            }
            "DDC_Y" => {
                let (clock, data) = c.monitors.iter_mut().find(|m| m.0 == i).map_or((true, true), |m| m.1.look());
                clock as u32 | (data as u32) << 8
            }
            "AUX_ARB_CONTROL" if c.busy > 0 => {
                c.busy -= 1;
                2 << 2
            }
            "AUX_SW_STATUS" if v & 1 == 1 && c.slow > 0 => {
                c.slow -= 1;
                0
            }
            "AUX_SW_DATA" => {
                assert_eq!(v & 1, 1);
                c.at += 1;
                (c.back[c.at - 1] as u32) << 8 | 1
            }
            _ => v,
        }
    }

    fn w32(&mut self, at: u32, v: u32) {
        let c = &mut *self.0.borrow_mut();
        let now = c.clock.tick(5);
        let &(name, i) = c.map.get(&at).unwrap_or_else(|| panic!("scrittura {at:#x} = {v:#x}"));
        let old = c.get(name, i);
        match name {
            "ENDPOINT_DATA" => {
                let (reg, open) = (c.get("ENDPOINT_INDEX", i), if c.first() { 0x100 } else { 0 });
                assert_eq!(reg & 0x100, open, "presa {i} non aperta alle scritture");
                let reg = reg & 0xff;
                assert!(c.first() || reg == 0x54 || c.ends.get(&(i, 0x54)).is_some_and(|v| v & 1 == 1), "la presa {i} dorme");
                c.ends.insert((i, reg), v);
            }
            "ENDPOINT_INDEX" => {}
            "DDC_EN" => {
                assert!(v == 0 || (v & !0x101, c.get("DDC_MASK", i) & 0x101, c.get("DDC_A", i)) == (0, 0x101, 0));
                c.pad(i, false);
                if let Some(m) = c.monitors.iter_mut().find(|m| m.0 == i) {
                    m.1.wires(v & 1 == 0, v & 0x100 == 0, now);
                }
            }
            "DDC_MASK" | "DDC_A" | "DC_GPIO_AUX_CTRL_5" | "PHY_AUX_CNTL" => {}
            // Dopo la ripartenza dice che ha finito, e va lasciato andare.
            "AUX_CONTROL" => {
                assert!(v & 1 == 0 || old & 1 == 1 || c.chip < 3 || v & 0x10 != 0, "canale acceso senza ripartire");
                c.regs.insert((name, i), v & !0x20 | (v & 0x10) << 1);
                return;
            }
            "AUX_ARB_CONTROL" => {
                assert!(v >> 16 & 3 != 3);
                let who = if v >> 16 & 1 == 1 { 1 << 2 } else { 0 };
                c.regs.insert((name, i), v & 0xffff & !(3 << 2) | who);
                return;
            }
            "AUX_INTERRUPT_CONTROL" => {
                if v & 2 != 0 {
                    c.regs.insert(("AUX_SW_STATUS", i), 0);
                }
                return;
            }
            "AUX_SW_CONTROL" if v & 1 == 1 => return c.talk(i),
            "AUX_SW_CONTROL" => {}
            "AUX_SW_DATA" => {
                if v >> 31 == 1 {
                    c.out.clear();
                }
                if v & 1 == 0 {
                    c.out.push((v >> 8) as u8);
                }
            }
            "DIG_BE_CNTL" => {
                let o = c.lit.iter().find(|o| o.back == i).unwrap();
                assert_eq!((o.mode, v), (2, old & !(7 << 16) | 3 << 16));
                // Prima di cambiare lingua, l'uscita sa già che cosa dire.
                let b = c.picture(o.front);
                assert_eq!((&b[..3], b.iter().fold(0u8, |s, v| s.wrapping_add(*v))), (&[0x82, 2, 13][..], 0));
                assert_eq!((c.get("HDMI_CONTROL", o.front), c.get("HDMI_GC", o.front) & 1, c.get("HDMI_VBI_PACKET_CONTROL", o.front)), (0x11, 0, 0x31));
            }
            "AFMT_AUDIO_PACKET_CONTROL" if v & 1 == 1 => {
                c.regs.insert((name, i), v & !1);
                c.ready(i);
            }
            "VPG_GENERIC_PACKET_ACCESS_CTRL" => {
                assert_eq!(c.get("VPG_MEM_PWR", i) & 0x11, 1);
                c.door.clear();
            }
            "VPG_GENERIC_PACKET_DATA" => c.door.push(v),
            _ if name.starts_with("AFMT_") && name != "AFMT_CNTL" && c.chip >= 3 && c.get("AFMT_CNTL", i) & 1 == 0 => panic!("{name}: i pacchetti dormono"),
            _ if name.starts_with("DCCG") || ["SUPPORTED_SIZE_RATES", "POWER_STATES"].contains(&name) => {}
            _ => assert!(c.lit.iter().any(|o| o.front == i) && !["DIG_FE_CNTL", "DIG_BE_EN_CNTL", "H_TOTAL", "V_TOTAL", "CONTROL"].contains(&name), "scrittura {name} {i}"),
        }
        c.regs.insert((name, i), v);
    }

    fn reach(&mut self, _: u64, _: u64) -> bool {
        panic!("la memoria non serve")
    }
    fn r64(&self, _: u64) -> u64 {
        panic!("la memoria non serve")
    }
    fn w64(&mut self, _: u64, _: u64) {
        panic!("la memoria non serve")
    }
    fn ring(&mut self, _: u32, _: u64, _: bool) {
        panic!("la coda non serve")
    }
    fn note(&self, line: Arguments) {
        self.0.borrow().log.borrow_mut().push(line.to_string());
    }
}

/// Dove sta ogni registro di quella scheda.
fn map(chip: usize) -> HashMap<u32, Reg> {
    let rows: Vec<Vec<&str>> = TABLE.lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').collect()).collect();
    assert_eq!(rows[0][2 + chip], CHIPS[chip]);
    let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
    let mut m = HashMap::new();
    for r in rows.iter().filter(|r| !["scheda", "da"].contains(&r[0]) && r[2 + chip] != "-") {
        let far = rows.iter().find(|d| d[0] == "da" && d[1] == r[0]).map_or("0", |d| d[2 + chip]);
        for (i, d) in far.split(' ').enumerate() {
            assert!(m.insert(hex(r[2 + chip]) + hex(d), (r[1], i as u32)).is_none(), "{} due volte", r[1]);
        }
    }
    m
}

/// Accende una scheda coi monitor dati. `gentle` = il firmware ha già acceso i canali DisplayPort.
fn run(chip: usize, lit: &[(Lit, Vec<u8>)], hz: u64, gentle: bool) -> (usize, Rc<RefCell<Card>>, HashMap<Reg, u32>) {
    let size = (2200, 1125);
    let mut regs = HashMap::from([(("DDC_MASK", 0), 1 << 16), (("DDC_MASK", 3), 1 << 16 | 1 << 22), (("PHY_AUX_CNTL", 0), 4), (("DC_GPIO_AUX_CTRL_5", 0), 1 << 13)]);
    regs.extend([(("DCCG_AUDIO_DTO_SOURCE", 0), 0x15), (("SUPPORTED_SIZE_RATES", 0), 0x2_0000)]);
    for (o, _) in lit {
        regs.extend([(("DIG_BE_CNTL", o.back), o.plug() << 28 | o.mode << 16 | 1 << (8 + o.front)), (("DIG_BE_EN_CNTL", o.back), 1), (("DIG_FE_CNTL", o.front), 0x100 | o.head)]);
        regs.extend([(("H_TOTAL", o.head), size.0 - 1), (("V_TOTAL", o.head), size.1 - 1), (("CONTROL", o.head), 0x101)]);
        if o.mode == 0 {
            regs.extend([(("PIXEL_RATE_CNTL", o.head), 0x10), (("DP_DTO_PHASE", o.head), hz as u32), (("DP_DTO_MODULO", o.head), 594_000_000)]);
            if gentle {
                regs.insert(("AUX_CONTROL", o.line), o.plug() << 20 | 1);
            }
        }
    }
    // Un'uscita collegata a niente.
    regs.insert(("DIG_BE_CNTL", 4), 0x2003_0000);
    let clock = Clock::default();
    clock.tick(1000);
    let c = Rc::new(RefCell::new(Card {
        clock: clock.clone(),
        chip,
        map: map(chip),
        regs: regs.clone(),
        lit: lit.iter().map(|l| l.0).collect(),
        monitors: lit.iter().map(|l| (l.0.line, Monitor { lazy: 3, later: 2, ..Monitor::new(l.1.clone()) })).collect(),
        size: (size.0 as u64, size.1 as u64),
        hz,
        ends: HashMap::new(),
        out: vec![],
        back: vec![],
        at: 0,
        slow: 0,
        busy: 3,
        lost: 0,
        door: vec![],
        log: RefCell::default(),
    }));
    let n = sound(clock, Io(c.clone()), CHIPS[chip]);
    (n, c, regs)
}

/// Che cosa dice la parte audio di quell'uscita: casse, formato, marca, nome.
fn heard(c: &Card, o: Lit) -> (u32, u32, u32, String) {
    let end = c.get("AFMT_AUDIO_SRC_CONTROL", o.front);
    let e = |reg| c.ends[&(end, reg)];
    let name: Vec<u8> = (0x3e..0x43).flat_map(|r| e(r).to_le_bytes()).take(e(0x3b) as usize - 1).collect();
    (e(0x25), e(0x28), e(0x3a), String::from_utf8(name).unwrap())
}

/// I 24 MHz della parte audio, entro una parte su mille.
fn beats(c: &Card) {
    let v = c.get("DCCG_AUDIO_DTO_SOURCE", 0);
    let g = |n| c.get(n, 0) as u64;
    let got = if v & 0x70 == 0 {
        assert!(c.lit.iter().any(|o| o.mode > 0 && o.head == v & 7), "l'orologio di un'altra immagine");
        c.hz * g("DCCG_AUDIO_DTO0_PHASE") / g("DCCG_AUDIO_DTO0_MODULE")
    } else {
        assert_eq!((v & 0x70, v >> 20 & 1), (0x10, !c.first() as u32));
        assert!(c.lit.iter().all(|o| o.mode == 0));
        594_000_000 * g("DCCG_AUDIO_DTO1_PHASE") / g("DCCG_AUDIO_DTO1_MODULE")
    };
    assert!(got.abs_diff(24_000_000) < 24_000, "{got}");
    assert_eq!((c.get("SUPPORTED_SIZE_RATES", 0), c.get("POWER_STATES", 0)), (0x2_0070, 3 << 30));
}

/// Un monitor per volta, su ogni generazione, con ogni cavo: la parte audio lo riconosce, e tutto il resto è com'era.
#[test]
fn ogni_scheda_e_ogni_cavo() {
    for chip in 0..CHIPS.len() {
        for (mode, gentle, before) in [(0, true, 0), (0, false, 2), (2, false, 0), (3, false, 2)] {
            let o = Lit { back: 1, front: 3, head: 2, line: if gentle { 4 } else { 1 }, mode };
            let e = edid("LG ULTRAWIDE", &[AUDIO8, SPEAKERS71, HDMI], before, true);
            let (n, c, old) = run(chip, &[(o, e)], 148_500_000, gentle);
            let c = c.borrow();
            assert_eq!(n, 1, "{} {mode} {:?}", CHIPS[chip], c.log);
            // Otto canali fino a 48 kHz; due fino a 192; 16, 20 e 24 bit.
            assert_eq!(heard(&c, o), (0x4f | if mode == 0 { 1 << 17 } else { 1 << 16 }, 0x7f07_7f07, 0x1234_ac10, "LG ULTRAWIDE".into()), "{}", CHIPS[chip]);
            beats(&c);
            assert_eq!(c.lost, 0, "il firmware aveva detto su quale canale sta");
            // La presa col numero di chi fa i pacchetti, e il resto come prima.
            assert_eq!(c.get("AFMT_AUDIO_SRC_CONTROL", 3), 3);
            for (at, v) in old.iter().filter(|(at, _)| !["DCCG_AUDIO_DTO_SOURCE", "SUPPORTED_SIZE_RATES"].contains(&at.0) && (mode != 2 || at.0 != "DIG_BE_CNTL")) {
                assert_eq!(c.regs[at], *v, "{} {at:?}", CHIPS[chip]);
            }
            for i in 0..6 {
                assert_eq!((c.get("DDC_MASK", i) & 0x101, c.get("DDC_EN", i), c.get("AUX_ARB_CONTROL", i) >> 2 & 3), (0, 0, 0));
            }
            assert_eq!(c.get("DIG_BE_CNTL", 1) >> 16 & 7, if mode == 0 { 0 } else { 3 });
        }
    }
}

#[test]
fn piu_monitor_e_chi_non_suona() {
    let (a, b) = (Lit { back: 0, front: 2, head: 1, line: 0, mode: 0 }, Lit { back: 3, front: 0, head: 0, line: 3, mode: 3 });
    for chip in 0..CHIPS.len() {
        let (n, c, _) = run(chip, &[(a, edid("Dell", &[AUDIO2], 0, true)), (b, edid("Sony", &[AUDIO8, HDMI], 0, true))], 297_000_000, true);
        let c = c.borrow();
        assert_eq!((n, heard(&c, a).3, heard(&c, b).3), (2, "Dell".into(), "Sony".into()), "{:?}", c.log);
        // La presa 2 è spenta: il DisplayPort prende la prima libera.
        assert_eq!((c.get("AFMT_AUDIO_SRC_CONTROL", 2), c.get("AFMT_AUDIO_SRC_CONTROL", 0)), (3, 0));
        beats(&c);
    }
    // Un DVI vero, uno senza suono, un DVI troppo veloce, un'immagine ferma, un DisplayPort per più monitor: non si tocca niente.
    let dvi = Lit { mode: 2, ..b };
    let sony = || edid("Sony", &[AUDIO8, HDMI], 0, true);
    for (o, e, hz) in [(dvi, edid("DVI", &[AUDIO2], 0, true), 1), (b, edid("Muto", &[HDMI], 0, false), 1), (dvi, sony(), 4), (b, sony(), 0), (Lit { mode: 5, ..a }, sony(), 1)] {
        let (n, c, _) = run(6, &[(o, e)], hz * 148_500_000, true);
        let c = c.borrow();
        assert_eq!((n, c.ends.len(), c.get("AFMT_AUDIO_PACKET_CONTROL", o.front)), (0, 0, 0), "{:?}", c.log);
        assert_eq!(c.get("DIG_BE_CNTL", o.back) >> 16 & 7, o.mode);
    }
}

/// Le schede senza uscite, o che le contano in un altro modo, non si toccano.
#[test]
fn le_altre_schede() {
    for name in ["Topaz", "Hainan", "Strix", "Navi 48", "Cypress"] {
        let clock = Clock::default();
        let c = run(0, &[], 1, true).1;
        assert_eq!(sound(clock, Io(c.clone()), name), 0);
    }
}
