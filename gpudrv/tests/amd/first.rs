//! Ciò che ha di suo una scheda finta della prima GCN: i comandi li legge il processore della grafica, che ha tre code,
//! e un lancio senza fine si toglie solo facendo ripartire da capo tutto il motore. I valori attesi vengono dai nomi e
//! dai campi di Linux, non dal driver.

use super::*;

/// CP_ME_CNTL, coi tre che leggono i comandi (ME, PFP e CE) fermi. GRBM_SOFT_RESET, SRBM_SOFT_RESET e GMCON_DEBUG.
const ENGINE: u32 = 0x21b6;
const STILL: u32 = 0x1500_0000;
const AGAIN: u32 = 0x2008;
const OUTER: u32 = 0x398;
const STALL: u32 = 0xd5f;
/// Le code: CP_RB.._BASE, _CNTL, _RPTR_ADDR, _WPTR e _RPTR.
const WPTR: u32 = 0x3045;
const RINGS: [[u32; 5]; 3] = [[0x3040, 0x3041, 0x3043, WPTR, 0x21c0], [0x3060, 0x3061, 0x3062, 0x3064, 0x21bf], [0x3065, 0x3066, 0x3067, 0x3069, 0x21be]];
/// Da dove entrano i firmware: RLC_UCODE_ADDR, CP_PFP_UCODE_ADDR, CP_CE_UCODE_ADDR, CP_ME_RAM_WADDR.
pub const PORTS: [(u32, &str); 4] = [(0x30cb, "rlc"), (0x3054, "pfp"), (0x305a, "ce"), (0x3057, "me")];
/// RLC_RL_BASE, _RL_SIZE, _LB_CNTL, _LB_CNTR_INIT, _MC_CNTL, _UCODE_CNTL, _LB_CNTR_MAX, _LB_INIT_CU_MASK e
/// SPI_LB_CU_MASK: chi bada al motore li vuole sapere prima di partire.
pub const TOLD: [u32; 9] = [0x30c1, 0x30c2, 0x30c3, 0x30c6, 0x30d1, 0x30d2, 0x30c5, 0x3107, 0x24d5];
/// Le regolazioni di fabbrica di chi parla con la memoria e col resto del computer.
pub const FAR: [u32; 17] = [0x31e, 0x409, 0x40b, 0x52c, 0x52d, 0x52e, 0x52f, 0x570, 0x583, 0x82a, 0x903, 0x992, 0x993, 0x9df, 0xab9, 0xbd4, 0xc33];

/// Le fette della cache di memoria, e quelle spente in fabbrica: una Tahiti è venduta con 256 bit invece di 384.
fn slices(m: &Model) -> (u32, u32) {
    let all = if m.is(&["tahiti"]) { 12 } else if m.is(&["pitcairn"]) { 8 } else if m.is(&["hainan"]) { 2 } else { 4 };
    (all, if m.device == 0x679e { 0xa05 } else { 0 })
}

/// Quelli di chi traduce gli indirizzi sono come nelle altre vecchie: `early::paging`.
pub fn registers(m: &Model) -> Vec<Reg> {
    let sure = |(r, v, w)| (r, v, Some(w));
    let mut t = early::paging(m);
    // GRBM_CNTL, GRBM_GFX_INDEX; RLC_CNTL.
    t.extend([(0x2000, 0x18, 0xff), (0x200b, EVERYONE, EVERYONE), (AGAIN, 0x2_0000, 0x2_0000), (OUTER, 2, 2), (STALL, 0x40, 0x40), (0x30c0, 3, 3)].map(sure));
    t.extend(TOLD.map(|r| (r, 0x55, Some(if TOLD[6..8].contains(&r) { !0 } else if r == TOLD[8] { 0xff } else { 0 }))));
    // CP_SEM_WAIT_TIMER, CP_SEM_INCOMPLETE_TIMER_CNTL, CP_RB_WPTR_DELAY, CP_DEBUG, SCRATCH_ADDR, SCRATCH_UMSK, CP_COHER_CNTL2.
    t.extend([0x216f, 0x2172, 0x21c1, 0x307f, 0x2151, 0x2150, 0x217a].map(|r| (r, 0x55, Some(0))));
    // Code di 1024 parole; ogni 128 la scheda scrive a che punto è. Nella prima ci sono già i primi comandi.
    for [base, cntl, addr, wptr, rptr] in RINGS {
        t.extend([(cntl, 0x55, 0x609), (wptr, 0x55, if wptr == WPTR { 16 } else { 0 }), (rptr, 0x55, 0)].map(sure));
        t.extend([base, addr, addr + 1].map(|r| (r, 0x55, None)));
    }
    // Stato: GRBM, CP, chi aspetta, chi lavora, l'ultimo comando, l'invio in corso, RLC. RLC_GPU_CLOCK_COUNT_LSB, _MSB e
    // RLC_CAPTURE_GPU_CLOCK_COUNT.
    t.extend([0x2004, 0x21a0, 0x219d, 0x219f, 0x21a1, 0x21cc, 0x21ce, 0x30d3, 0x30ce, 0x30cf, 0x30d0].map(|r| (r, r, None)));
    t.push((ENGINE, 0, None));
    // CGTS_TCC_DISABLE e CGTS_USER_TCC_DISABLE: di quelle che non ci sono dicono a caso.
    let (all, off) = slices(m);
    t.extend([(0x2452, (off & 0x555 | !0 << all) << 16 | 0x55, None), (0x2453, (off & 0xaaa) << 16 | 0xaa, None)]);
    t
}

impl Dev {
    /// Prima che il driver scriva un registro.
    pub fn nudge(&mut self, at: u32, v: u32) {
        if [ENGINE, AGAIN, OUTER, STALL, 0x30c0].contains(&at) {
            self.keeper.diary.push((self.now, at, v));
        }
        if let Some([_, cntl, .., rptr]) = RINGS.iter().find(|r| r[1] == at || r[4] == at) {
            // A che punto si è arrivati a leggere si dice solo col permesso (RB_RPTR_WR_ENA), che dura un millisecondo.
            if at == *rptr {
                assert_eq!((v, self.regs[cntl] >> 31), (0, 1));
            } else if v >> 31 == 1 {
                self.keeper.given.insert(at, self.now as u32);
            } else {
                assert!(self.keeper.given[&at] + 1000 <= self.now as u32);
            }
        }
        match (at, v) {
            (ENGINE, 0) => self.light(),
            (ENGINE, _) => {
                assert_eq!(v, STILL);
                if self.running.iter().any(|l| l.stuck) {
                    self.told(&[("ME", ENGINE), ("RLC", 0x30d3), ("IB_LEFT", 0x21ce), ("FAULT", 0x537), ("MM_FAULT", 0x536), ("MM_FAULT_LO", 0x53e)]);
                }
                self.on = false;
            }
            (WPTR, _) if self.on => self.more(v as u64, false),
            (AGAIN, _) if v & 1 == 1 => self.forgotten(),
            (0x2004 | 0x219d..=0x21a1 | 0x21cc | 0x21ce | 0x30d3 | 0x2452 | 0x2453 | 0x53e, _) => panic!("scritto {at:#x}"),
            _ => {}
        }
    }

    /// Riparte da capo tutto il motore: i lanci in corso sono buttati via, e dimentica ogni cosa, anche i firmware.
    fn forgotten(&mut self) {
        assert!(!self.on);
        self.regs.extend(registers(self.m).into_iter().filter(|r| (0x2000..0x4000).contains(&r.0)).map(|r| (r.0, r.1)));
        self.keeper.code = Default::default();
        self.gold.clear();
        self.running.clear();
        self.l2.clear();
        self.near.clear();
        self.scalar.clear();
        self.code.clear();
        self.cuts += 1;
    }

    /// Cosa è successo al motore prima di partire. Per farlo ripartire da capo lo si isola dalla memoria.
    pub fn story(&self) -> Vec<(u32, u32)> {
        let again = [(ENGINE, STILL), (0x30c0, 2), (STALL, 0x43), (AGAIN, 0x2_ddff), (AGAIN, 0x2_0000), (OUTER, 0x8102), (OUTER, 2), (STALL, 0x40)];
        let start = [(0x30c0, 2), (AGAIN, 0x2_0004), (AGAIN, 0x2_0000), (0x30c0, 3), (ENGINE, STILL), (ENGINE, 0)];
        again.into_iter().filter(|_| self.cuts > 0).chain(start).collect()
    }

    /// Il motore parte: ogni cosa è al suo posto, e nella prima coda ci sono i primi comandi.
    fn light(&mut self) {
        assert!(self.step == RUNS && !self.on);
        self.tuned();
        self.lone();
        self.keeper.diary.clear();
        for [base, _, addr, ..] in RINGS {
            let (ring, read) = ((self.regs[&base] as u64) << 8, pair(self.regs[&addr], self.regs[&(addr + 1)]));
            assert!((0..1024).map(|k| ring + 4 * k).chain([read]).all(|va| matches!(self.place(0, va, false), Out(_))));
        }
        let ring = self.ring().0;
        let w: Vec<u32> = (0..1024).map(|k| self.cp(0, ring + 4 * k)).collect();
        // ME_INITIALIZE, SET_BASE per CE_PARTITION_BASE, CONTEXT_CONTROL, e due comandi vuoti.
        let first = [0xc005_4400, 1, 0, 7, 0x1_0000, 0, 0, 0xc002_1100, 3, 0xc000, 0xe000, 0xc001_2800, 0x8000_0000, 0x8000_0000, 0x8000_0000, 0x8000_0000];
        assert!(w[..16] == first && w[16..].iter().all(|w| *w == 0), "{:x?}", &w[..20]);
        (self.on, self.head, self.tail, self.batch, self.count) = (true, 0, 16, None, 0);
    }

    /// I comandi che hanno solo queste. Falso = non è uno di quelli.
    pub fn dawn(&mut self, w: &[u32], slot: bool) -> bool {
        match w[0] {
            // I primi, che sono già stati guardati.
            0xc005_4400 | 0xc002_1100 | 0xc001_2800 => assert!(!slot && self.head <= 16),
            // SURFACE_SYNC: tutto, i fili, gli argomenti, i programmi.
            0xc003_4300 => {
                assert_eq!((w[1] & !(1 << 23 | 1 << 22 | 1 << 27 | 1 << 29), &w[2..]), (0, &[!0, 0, 10][..]));
                self.wash([false, w[1] >> 23 & 1 == 1, w[1] >> 22 & 1 == 1, w[1] >> 27 & 1 == 1, w[1] >> 29 & 1 == 1]);
            }
            // WRITE_DATA: subito in memoria, senza aspettare i lanci e senza passare dalla cache.
            0xc004_3700 => {
                assert!(slot && w[1] == 5 << 8 | 1 << 20);
                self.jot(pair(w[2], w[3]), pair(w[4], w[5]), true);
            }
            _ => return false,
        }
        true
    }
}
