//! Ciò che ha di suo una scheda finta di prima delle Vega: chi governa la corrente (SMU), che si vede da una
//! finestra, vuole il suo programma nel modo giusto e carica lui gli altri firmware; un blocco solo che traduce gli
//! indirizzi, con due livelli di tabelle. I valori attesi vengono dai nomi e dai campi di Linux, non dal driver.

use super::*;

/// Come si trova chi governa la corrente: non fa niente per il driver, è pronto a far partire qualunque programma, ha la
/// guardia che ne controlla la firma, o l'ha già acceso il firmware del computer.
#[derive(Clone, Copy, PartialEq)]
pub enum Power {
    Nobody,
    Free,
    Guarded,
    Awake,
}

/// Ciò che si vede dalla finestra: SMC_SYSCON_RESET_CNTL, _CLOCK_CNTL_0 e _MISC_CNTL, il contatore del programma,
/// SMU_STATUS, SMU_FIRMWARE, SMU_INPUT_DATA e RCU_UC_EVENTS.
const RESET: u32 = 0x8000_0000;
const CLOCK: u32 = 0x8000_0004;
const MISC: u32 = 0x8000_0010;
const PC: u32 = 0x8000_0370;
const STATUS: u32 = 0xe000_3088;
const GUARD: u32 = 0xe000_30a4;
const INPUT: u32 = 0xe000_30b8;
const EVENTS: u32 = 0xc000_0004;
/// La sua memoria.
const RAM: std::ops::Range<u32> = 0x2_0000..0x4_0000;
/// Le finestre, ognuna col registro dopo per ciò che si vede: SMC_IND_INDEX_11, PCIE_INDEX, SMC_IND_INDEX_4, e quella
/// della prima GCN sul resto del computer.
const WINDOWS: [u32; 4] = [0x1ac, 0xe, 0x88, 0xc];

/// L'elenco dei firmware (UCODE_ID_..), in ordine: il numero, il file, il pezzo, se poi va fatto partire.
const LIST: [(u32, &str, usize, u32); 9] =
    [(10, "rlc", 0, 1), (3, "ce", 0, 0), (4, "pfp", 0, 0), (5, "me", 0, 0), (6, "mec", 0, 1), (7, "mec", 1, 0), (8, "mec", 1, 0), (1, "sdma", 0, 0), (2, "sdma1", 0, 0)];
/// Byte di memoria della scheda che chi governa la corrente vuole per sé.
const ROOM: u64 = 200 * PAGE;

/// Nella seconda GCN i firmware entrano da qui (RLC_GPM_UCODE_ADDR, CP_MEC_ME1 e ME2_UCODE_ADDR), e una parola alla
/// volta dal registro accanto.
const PORTS: [(u32, &str); 3] = [(0x30e2, "rlc"), (0x305c, "mec"), (0x305e, "mec2")];
/// RLC_MC_CNTL, RLC_UCODE_CNTL, RLC_DRIVER_CPDMA_STATUS, RLC_SPM_VMID: chi bada al motore li dimentica quando riparte.
const TOLD: [u32; 4] = [0x30c3, 0x30e7, 0x30de, 0x3131];
/// Le sue regolazioni di fabbrica di chi parla con la memoria e col resto del computer.
pub const FAR: [u32; 27] = [
    0x136, 0x31e, 0x390, 0x3e4, 0x3e6, 0x570, 0x82a, 0x848, 0x860, 0x877, 0x878, 0x883, 0x884, 0x886, 0x887, 0x902, 0x903, 0xab9, 0xbd2, 0xbd4, 0xc33, 0xcd4, 0xcd5, 0xd43, 0xd8a,
    0xd8b, 0xf9e,
];

pub struct Keeper {
    at: [u32; 4],
    regs: HashMap<u32, u32>,
    ram: Vec<u32>,
    /// Sta rispondendo; la firma è giusta; il suo programma gira.
    busy: bool,
    known: bool,
    runs: bool,
    /// Gli indirizzi che gli ha dato il driver, e le pagine della scheda che ha letto o che usa.
    pub given: HashMap<u32, u32>,
    used: BTreeSet<u64>,
    /// Quando il motore si è fermato, è ripartito da capo, e così via: registro e valore.
    pub diary: Vec<(u64, u32, u32)>,
    /// Ciò che è entrato da ogni porta, e a che punto è; il primo battito dell'orologio.
    pub code: [(usize, Vec<u32>); 4],
    first: Option<u64>,
    /// Le tabelle di prima non valgono più, dalla prossima lettura; e da quando il driver ha detto dove sono, qualcuno
    /// l'ha fatto.
    pub sweep: bool,
    fresh: bool,
}

impl Model {
    pub fn early(&self) -> bool {
        self.gen <= Gen::Early
    }

    /// Il driver fa tutto da sé.
    pub fn bare(&self) -> bool {
        self.gen <= Gen::Bare
    }

    /// La prima GCN: vedi `first.rs`.
    pub fn first(&self) -> bool {
        self.gen == Gen::Dawn
    }

    /// Da dove entrano i firmware, e ciò che chi bada al motore dimentica.
    fn doors(&self) -> (&'static [(u32, &'static str)], &'static [u32]) {
        if self.first() { (&first::PORTS, &first::TOLD) } else if self.bare() { (&PORTS, &TOLD) } else { (&[], &[]) }
    }

    /// RLC_CAPTURE_GPU_CLOCK_COUNT, dopo le due parole che ferma.
    fn beat(&self) -> u32 {
        self.rlc() + if self.first() { 0x10 } else { 0x26 }
    }

    /// RLC_CNTL.
    fn rlc(&self) -> u32 {
        if self.bare() { 0x30c0 } else { 0xec00 }
    }

    /// Dove comincia, nella descrizione della coda, la copia dei registri, e quanti sono.
    pub fn copied(&self) -> (usize, usize) {
        if self.bare() { (0x33, 0x23) } else { (0x80, 0x38) }
    }

    pub fn topaz(&self) -> bool {
        self.is(&["topaz"])
    }

    /// Parte da sé appena la firma è giusta.
    fn alone(&self) -> bool {
        self.is(&["tonga", "fiji"])
    }

    /// FIRMWARE_FLAGS, contato a parole nella sua memoria: il programma è partito.
    pub fn flag(&self) -> usize {
        (if self.topaz() { 0x1_3000 } else if self.is(&["tonga"]) { 0x1_f800 } else { 0x1_f000 }) / 4
    }
}

/// CONFIG_MEMSIZE: certe schede hanno numeri a caso nella metà alta.
pub fn megabytes(m: &Model) -> u32 {
    (SIZE / MB) as u32 | if m.topaz() { 0xdead_0000 } else { 0 }
}

/// Chi porta alla memoria della scheda, e chi traduce gli indirizzi.
pub fn paging(m: &Model) -> Vec<Reg> {
    let (sure, bare, first) = (|(r, v, w)| (r, v, Some(w)), m.bare(), m.first());
    // Le piastrelle di HDP.
    let mut t: Vec<Reg> = (0..32 * 6).filter(|k| k % 6 < 5).map(|k| (0xb05 + k, 0x77, Some(0))).collect();
    // HDP_REG_COHERENCY_FLUSH_CNTL, BIF_FB_EN, HDP_MISC_CNTL, HDP_HOST_PATH_CNTL.
    t.extend([(0x1528, 1, 0), (0x1524, 0, 3), (0xbd3, 0x8000_0101, 0x8000_0100 | first as u32), (0xb00, 0x123, 0x123)].map(sure));
    // MC_VM_AGP_BASE, _TOP e _BOT, MC_VM_SYSTEM_APERTURE_LOW, MC_VM_MX_L1_TLB_CNTL, VM_L2_CNTL..3.
    t.extend([(0x80c, 0x55, 0), (0x80a, 0x55, 0), (0x80b, 0x55, 0x3ff_ffff), (0x80d, 0x55, (m.base >> 12) as u32), (0x819, 0x5a0, if first { 0x55b } else { 0x5db })].map(sure));
    t.extend((if first { [(0x500, 0xc17_0000, 0xb_8603), (0x502, 0x802a_8055, 0x14_8009)] } else { [(0x500, 0xc17_0000, 0xc0f_8e03), (0x502, 0x802a_8055, 0x8034_8049)] }).map(sure));
    // VM_CONTEXT0 e 1_CNTL, _CNTL2, VM_L2_CONTEXT1_IDENTITY_.. e _PHYSICAL_OFFSET.
    t.extend([(0x501, 0x40_0000, if bare { 3 } else { 0x40_0003 }), (0x504, 0xff_fe06, if first { 0x11 } else { 0xff_fe11 }), (0x505, if first { 0x370_0004 } else { 0x300_0004 }, if bare { 0x9_2493 } else { 0x49_2493 }), (0x50c, 1, 0), (0x50d, 1, 4), (0x575, 1, 0), (0x576, 1, 0), (0x577, 1, 0)].map(sure));
    // Ciò che dipende da dove stanno le cose: la fine della memoria, la pagina a perdere, inizio e fine dei due spazi,
    // chi sbaglia; le tabelle di tutti gli spazi; la risposta di chi dimentica; chi svuota HDP.
    t.extend([0x80e, 0x80f, 0x557, 0x55f, 0x558, 0x560, 0x546, 0x547, 0x51f, 0x1520].into_iter().chain((0..16).map(top)).map(|r| (r, 0x55, None)));
    // VM_CONTEXT0 e 1_PROTECTION_FAULT_STATUS, _ADDR, _MCCLIENT: ognuno il suo, che il driver deve saper dire.
    t.extend([0x536, 0x537, 0x53e, 0x53f, 0x539].map(|r| (r, r, None)));
    // MC_VM_FB_LOCATION: dove comincia, e dove finisce.
    let end = (m.base + SIZE - 1) >> 24;
    t.push((0x809, (m.base >> 24) as u32 & 0xffff | (end as u32) << 16, None));
    t
}

/// I registri che cambiano rispetto a quelle dopo.
pub fn registers(m: &Model) -> Vec<Reg> {
    let (sure, bare, mut t) = (|(r, v, w)| (r, v, Some(w)), m.bare(), paging(m));
    // SRBM_GFX_CNTL, GRBM_SOFT_RESET, RLC_CNTL, RLC_SPM_VMID; RLC_GPU_CLOCK_COUNT_LSB, _MSB e RLC_CAPTURE_GPU_CLOCK_COUNT.
    t.extend([(0x391, 0, 4), (0x2008, 0x100, 0x100), (m.rlc(), 3, 3), (m.rlc() + 0x71, 0x30, 0x3f)].map(sure));
    t.extend([0x24, 0x25, 0x26].map(|k| (m.rlc() + k, 0x55, None)));
    if bare {
        t.extend(lone(m));
    } else {
        // BIF_DOORBELL_APER_EN, SMC_IND_ACCESS_CNTL, VM_L2_CNTL4; SMC_MESSAGE_0, SMC_RESP_0, SMC_MSG_ARG_0.
        t.extend([(0x1501, 0x10, 0x11), (0x92, 0x5000_0020, 0x5000_0020), (0x578, 0x6_aac1, 0x4_0001)].map(sure));
        t.extend([(0x94, 0), (0x95, (m.power == Power::Awake) as u32), (0xa4, 0)].map(|(r, v)| (r, v, None)));
        // CP_MEC_DOORBELL_RANGE, che i primi due non hanno.
        t.extend((if m.is(&["topaz", "tonga"]) { [(0x305c, 0x48, 0x48), (0x305d, 0x7f_fffc, 0x7f_fffc)] } else { [(0x305c, 0x48, 0), (0x305d, 0x7f_fffc, 0x5c)] }).map(sure));
    }
    // La coda, tutta: ciò che Linux non cambia resta com'è. VMID, PERSISTENT_STATE, QUANTUM, PQ_RPTR, DOORBELL, PQ_WPTR,
    // PQ_CONTROL, IB_CONTROL, IQ_TIMER, DEQUEUE_REQUEST, MQD_CONTROL, EOP_CONTROL, CTX_SAVE_CONTROL.
    let mut q: BTreeMap<u32, (u32, Option<u32>)> = (0..if bare { 0x23 } else { 0x36 }).map(|k| (k, (k * 0x1111 | 1, Some(k * 0x1111 | 1)))).collect();
    q.extend([(3, 7, 0), (7, 0x77, 0x111), (0xa, 0x55, 0), (0xf, 0, 0x4000_0018), (0x10, 0x55, 0), (0x18, 0, 0), (0x22, 0x100_3005, 0x100_3100)].map(|(r, v, w)| (r, (v, Some(w)))));
    let own: &[_] = if bare {
        &[(0x11, 0x3700_0509, 0xc300_0909), (0x15, 0x123, 0x30_0123)]
    } else {
        &[(4, 0xa120_5500, 0xa120_5300), (0x11, 0x3700_0509, 0xc700_0909), (0x15, 0x123, 0x1830_0123), (0x16, 0x456, 0x1800_0456), (0x27, 0x2_0106, 0x2_0108), (0x2d, 0x1000, 0x1006)]
    };
    q.extend(own.iter().map(|&(r, v, w)| (r, (v, Some(w)))));
    q.extend([0, 1, 2, 8, 9, 0xb, 0xc, 0xd, 0xe, 0x25, 0x26].into_iter().filter(|r| q.len() > *r as usize).map(|r| (r, (0, None))).collect::<Vec<_>>());
    t.extend(q.into_iter().map(|(r, (v, w))| (0x3245 + r, v, w)));
    t
}

/// Quelli che ha solo la seconda GCN.
fn lone(m: &Model) -> Vec<Reg> {
    let sure = |(r, v, w)| (r, v, Some(w));
    // CP_HPD_EOP_BASE_ADDR e _HI, _VMID, _CONTROL: gli eventi di tutto un gruppo di code. RLC_MC_CNTL, RLC_UCODE_CNTL.
    let mut t: Vec<Reg> = vec![(0x3241, 0x55, None), (0x3242, 0x55, None)];
    t.extend([(0x3243, 5, 0), (0x3244, 0x2_0106, 0x2_0108), (0x30c3, 0x55, 0), (0x30e7, 0x55, 0)].map(sure));
    // RLC_DRIVER_CPDMA_STATUS: una richiesta rimasta a metà, che si toglie solo su Bonaire.
    t.push((0x30de, 1, Some(!m.is(&["bonaire"]) as u32)));
    if m.is(&["kaveri"]) {
        // CHUB_CONTROL: chi sta accanto alla memoria non passava dalle tabelle.
        t.push((0x619, 0x103, Some(0x102)));
    }
    if !m.card() {
        // MC_VM_FB_OFFSET: dove comincia la sua memoria in quella del computer.
        t.push((0x81a, (m.real >> 22) as u32 | 0x5554_0000, None));
    }
    t
}

/// VM_CONTEXT.._PAGE_TABLE_BASE_ADDR.
fn top(id: u32) -> u32 {
    if id < 8 { 0x54f + id } else { 0x50e + id - 8 }
}

impl Keeper {
    pub fn new(m: &Model) -> Keeper {
        let awake = m.power == Power::Awake;
        // Se l'ha acceso un altro, il programma è il suo: conta solo dove dice di avere le sue cose.
        let mut ram: Vec<u32> = (0..0x8000u32).map(|i| i.wrapping_mul(0x9e37_79b1) | 1).collect();
        ram[12] = 0x3_4560;
        // Fermo perché senza orologio, o perché non è ancora arrivato al programma.
        let still = m.power == Power::Free && !m.topaz();
        let guard = (m.power == Power::Guarded || m.topaz()) as u32 | (m.is(&["polaris10", "polaris11"]) && m.tail != "_sk") as u32 * 2;
        let regs = [
            (0, 0x1234), (RESET, 0x10), (CLOCK, 0x20 | still as u32), (MISC, 0x40), (PC, if awake || still { 0x2_0100 } else { 0x2_00fc }),
            (STATUS, 3), (GUARD, 0x8 | guard << 16), (INPUT, 5), (EVENTS, 2),
        ];
        let code = [(); 4].map(|_| (7, vec![]));
        Keeper { at: [0; 4], regs: regs.into(), ram, busy: false, known: false, runs: awake, given: HashMap::new(), used: BTreeSet::new(), diary: vec![], code, first: None, sweep: false, fresh: false }
    }

    fn on(&self, at: u32, bit: u32) -> bool {
        self.regs[&at] >> bit & 1 == 1
    }

    /// C'è dentro il programma di questa scheda. Quella più vecchia lo vuole al contrario, parola per parola.
    fn mine(&self, m: &Model) -> bool {
        let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
        piece(m, "smc", 0).chunks_exact(4).zip(&self.ram).all(|(b, w)| *w == if m.topaz() { word(b).swap_bytes() } else { word(b) })
    }

    /// SMU_SoftRegisters.UcodeLoadStatus, dove dice il programma.
    fn loaded(&self, m: &Model) -> usize {
        (self.ram[12] - RAM.start + if m.topaz() { 0x68 } else { 0x6c }) as usize / 4
    }
}

impl Dev {
    /// Ha finito di accendersi.
    pub fn yawn(&mut self) {
        if self.m.power == Power::Free {
            self.after(300, |d| *d.keeper.regs.get_mut(&EVENTS).unwrap() |= 1 << 7);
        }
    }

    // I registri.

    pub fn peek(&mut self, at: u32) -> Option<u32> {
        if std::mem::take(&mut self.keeper.sweep) {
            self.keeper.fresh = true;
            self.tlb.clear();
            self.lists.clear();
        }
        let w = WINDOWS.iter().position(|r| r + 1 == at)?;
        Some(*self.view(w).1)
    }

    /// Vero = era un registro solo di queste.
    pub fn poke(&mut self, at: u32, v: u32) -> bool {
        let (rlc, beat, first, bare, (ports, told)) = (self.m.rlc(), self.m.beat(), self.m.first(), self.m.bare(), self.m.doors());
        if let Some(p) = ports.iter().position(|p| at == p.0 || at == p.0 + 1) {
            // Chi lo leggerà è fermo da un po': appena ripartito da capo l'uno, spento apposta gli altri.
            let last = self.keeper.diary.last().unwrap();
            let still = if first { (0x21b6, 0x1500_0000) } else { (0x208d, 0x5000_0000) };
            assert_eq!((last.1, last.2), if p == 0 { (0x2008, self.regs[&0x2008] & !4) } else { still }, "firmware scritto a chi lo sta leggendo");
            assert!(self.now >= last.0 + 50);
            let code = &mut self.keeper.code[p];
            if at == ports[p].0 {
                code.0 = v as usize;
            } else {
                code.1.resize(code.1.len().max(code.0 + 1), 0);
                code.1[code.0] = v;
                // Il più vecchio non va avanti da sé.
                code.0 += !(first && p == 0) as usize;
            }
            return true;
        }
        if told.contains(&at) {
            assert_eq!(self.keeper.diary.last().map(|d| (d.1, d.2)), Some((0x2008, self.regs[&0x2008] & !4)));
            return false;
        }
        if first {
            self.nudge(at, v);
        }
        match at {
            _ if at == beat => {
                // Il conto sta per ricominciare da zero; la richiesta ci mette un po' ad arrivare.
                assert_eq!((v, self.regs[&rlc] & 1), (1, 1));
                let n = (self.now + self.dice.next() as u64 % 3) * 1_000_000 / self.m.tick as u64;
                let n = n - *self.keeper.first.get_or_insert(n) + 0x1_ffff_f000;
                self.regs.extend([(beat - 2, n as u32), (beat - 1, (n >> 32) as u32)]);
            }
            _ if at + 2 == beat || at + 1 == beat => panic!("scritto {at:#x}"),
            0x1520 => {
                assert_eq!(v, 1);
                self.posted[0] = true;
            }
            0x51e => {
                assert_eq!(v, 3, "svuotamento");
                self.keeper.sweep = true;
            }
            0x94 => self.order(v),
            0x95 => {
                assert!(v == 0 && !self.keeper.busy);
                return false;
            }
            _ if at == rlc || at == 0x2008 || bare && at == 0x208d => {
                if !first {
                    self.keeper.diary.push((self.now, at, v));
                }
                if at == 0x2008 && v & 4 != 0 {
                    // Ripartendo da capo dimentica ciò che gli si era detto.
                    self.regs.extend(super::registers(self.m).into_iter().filter(|r| told.contains(&r.0)).map(|r| (r.0, r.1)));
                }
                return false;
            }
            0x500..=0x505 | 0x50e..=0x515 | 0x54f..=0x560 | 0x578 | 0x80a..=0x80f | 0x819 => {
                self.keeper.fresh = false;
                return false;
            }
            0x809 | 0x81a | 0x150a | 0x536 | 0x537 | 0x539 | 0x53f | 0x51f => panic!("scritto {at:#x}"),
            _ => match (WINDOWS.iter().position(|r| *r == at), WINDOWS.iter().position(|r| r + 1 == at)) {
                (Some(w), _) => self.keeper.at[w] = v,
                (_, Some(w)) => self.change(w, v),
                _ => return false,
            },
        }
        true
    }

    /// Ciò che si vede da una finestra, e a che indirizzo; può andare avanti da sé (AUTO_INCREMENT_IND_11).
    fn view(&mut self, w: usize) -> (u32, &mut u32) {
        let at = self.keeper.at[w];
        if w == 0 && self.regs[&0x92] >> 11 & 1 == 1 {
            self.keeper.at[0] += 4;
        }
        // Cinque regolazioni di fabbrica stanno qui dietro.
        if w == 3 && self.m.first() && [0x1c, 0x40].contains(&at) || [0xc050_00dc, 0x140_001c, 0xc060_000c].get(w) == Some(&at) {
            assert!(self.step == RUNS && !self.on);
            let key = if w == 3 { 0xc00_0000 | at } else { at };
            return (at, self.gold.entry(key).or_insert(key.wrapping_mul(0x9e37_79b1)));
        }
        assert!(w == 0 && at % 4 == 0 && !self.m.bare(), "finestra {w} su {at:#x}");
        if RAM.contains(&at) {
            return (at, &mut self.keeper.ram[(at - RAM.start) as usize / 4]);
        }
        (at, self.keeper.regs.get_mut(&at).unwrap_or_else(|| panic!("chi governa la corrente non ha {at:#x}")))
    }

    fn change(&mut self, w: usize, v: u32) {
        let (m, (at, cell)) = (self.m, self.view(w));
        let old = std::mem::replace(cell, v);
        let (k, guarded) = (&self.keeper, m.power == Power::Guarded);
        let held = k.on(RESET, 0);
        match at {
            _ if w == 3 => {}
            0xc050_00dc | 0x140_001c | 0xc060_000c => {}
            // Il programma si scrive quando è fermo; poi il driver azzera solo le due parole che guarda.
            _ if RAM.contains(&at) => {
                let i = (at - RAM.start) as usize / 4;
                assert!(held || v == 0 && (i == m.flag() || k.runs && i == k.loaded(m)), "scritto {v:#x} a {at:#x} di chi governa la corrente");
            }
            0 => assert!(held && v == 0xe000_8040),
            CLOCK => assert!(old ^ v < 2 && m.power != Power::Awake),
            MISC => assert!(m.topaz() && v == old | 1),
            STATUS => assert!(guarded && held && v == 0),
            INPUT => assert!(guarded && m.alone() && v == old | 1 << 31),
            RESET if old ^ v == 1 && held => {
                assert!(m.power != Power::Awake && (guarded || k.on(EVENTS, 7)), "fermato mentre si accende");
                assert!(!m.topaz() || k.on(CLOCK, 0) && k.on(MISC, 0));
                self.keeper.runs = false;
            }
            RESET if old ^ v == 1 => {
                assert!(!k.on(CLOCK, 0) && k.mine(m), "riparte senza orologio o col programma sbagliato");
                let clear = k.ram[m.flag()] == 0;
                if guarded && !k.known {
                    // Prima parte solo chi controlla la firma.
                    assert_eq!(k.regs[&STATUS], 0);
                    return self.after(200, |d| *d.keeper.regs.get_mut(&EVENTS).unwrap() |= 1 << 16);
                }
                assert!(if guarded { !m.alone() && clear } else { k.regs[&0] == 0xe000_8040 && (m.topaz() || clear) });
                self.go();
            }
            _ => panic!("scritto {v:#x} a {at:#x} di chi governa la corrente"),
        }
    }

    /// Il suo programma parte, e dopo un po' lo dice.
    fn go(&mut self) {
        if self.deaf != Some(1) {
            self.after(400, |d| {
                d.keeper.runs = true;
                d.keeper.ram[d.m.flag()] |= 1;
            });
        }
    }

    /// Una richiesta a chi governa la corrente (PPSMC_MSG_..).
    fn order(&mut self, what: u32) {
        let (m, arg, k) = (self.m, self.regs[&0xa4], &mut self.keeper);
        assert!(self.regs[&0x95] == 0 && !k.busy, "la risposta di prima è ancora lì");
        k.busy = true;
        match what {
            // Test, per fargli controllare la firma.
            0x100 => {
                assert!(m.power == Power::Guarded && !k.known && k.on(EVENTS, 16) && !k.on(RESET, 0) && arg == RAM.start);
                if self.deaf != Some(0) {
                    self.after(500, |d| {
                        d.keeper.known = d.deaf != Some(3);
                        d.keeper.regs.insert(STATUS, 1 | (d.keeper.known as u32) << 1);
                        if d.keeper.known && d.m.alone() && d.keeper.on(INPUT, 31) && d.keeper.ram[d.m.flag()] == 0 {
                            d.go();
                        }
                    });
                }
            }
            // DRV_DRAM_ADDR_HI e _LO, SMU_DRAM_ADDR_HI e _LO.
            0x250..=0x253 => {
                assert!(k.runs && !(m.topaz() && what > 0x251));
                k.given.insert(what, arg);
            }
            0x254 => self.bring(arg),
            _ => panic!("richiesta {what:#x}"),
        }
        self.after(20, |d| {
            d.keeper.busy = false;
            d.regs.insert(0x95, 1);
        });
    }

    /// LoadUcodes: legge l'elenco (SMU_DRAMData_TOC) e porta ogni firmware al suo posto, uno alla volta.
    fn bring(&mut self, mask: u32) {
        let m = self.m;
        let given = |d: &Dev, k: u32| pair(d.keeper.given[&(k + 1)], d.keeper.given[&k]);
        // Solo la più vecchia dice anche delle tabelle dei salti.
        assert_eq!((self.keeper.runs, mask), (true, if m.topaz() { 0x5fe } else { 0x47e }));
        let list = self.mine(given(self, 0x250), PAGE);
        let w = self.vram[list..][..2 + 7 * LIST.len()].to_vec();
        assert_eq!(w[..2], [1, LIST.len() as u32]);
        let mut used = BTreeSet::from([4 * list as u64]);
        for (e, (n, name, part, run)) in w[2..].chunks(7).zip(LIST) {
            let (want, at) = (piece(m, name, part), pair(e[2], e[1]));
            let version = u16::from_le_bytes((m.files)(&format!("{}_{name}.bin", m.stem)).unwrap()[16..18].try_into().unwrap());
            assert_eq!(e, [n | (version as u32) << 16, e[1], e[2], 0, 0, want.len() as u32, run], "{name}");
            assert!(at % PAGE == 0 && self.bytes(at, want.len()) == want, "firmware {name}");
            let (from, len) = (at - m.base, (want.len() as u64).next_multiple_of(PAGE));
            used.extend((from..from + len).step_by(PAGE as usize));
            // Il processore dei comandi continua a leggere il suo da lì.
            if n == 6 {
                self.keep = (from, from + len);
            }
        }
        if !m.topaz() {
            let room = self.mine(given(self, 0x252), ROOM);
            assert!((4 * room as u64..).step_by(PAGE as usize).take(200).all(|p| used.insert(p)), "la sua memoria serve anche ad altro");
            // Ci scrive quando vuole.
            self.after(1000, move |d| (0..ROOM as usize / 4).for_each(|i| d.vram[room + i] = d.dice.next() as u32));
        }
        self.keeper.used = used;
        let loaded = self.keeper.loaded(m);
        assert_eq!(self.keeper.ram[loaded], 0);
        let mute = self.deaf == Some(2);
        for (i, (n, ..)) in LIST.into_iter().enumerate().filter(|(i, l)| mask >> l.0 & 1 == 1 && !(mute && *i == 0)) {
            self.after(200 * i as u64, move |d| {
                d.keeper.ram[loaded] |= 1 << n;
                if d.keeper.ram[loaded] == mask {
                    d.step = RUNS;
                }
            });
        }
    }

    // Le tabelle delle pagine.

    fn shift(&self, r: u32) -> u64 {
        (self.regs[&r] as u64) << 12
    }

    /// Ciò che i registri della traduzione dicono di dove stanno le cose; e il motore è ripartito da capo, coi tempi
    /// giusti: fermo, da capo, basta, via.
    pub fn lone(&self) {
        let (when, what): (Vec<u64>, Vec<_>) = self.keeper.diary.iter().map(|d| (d.0, (d.1, d.2))).unzip();
        let (rlc, bare, first) = (self.m.rlc(), self.m.bare(), self.m.first());
        let all = [(rlc, 2), (0x2008, 0x104), (0x2008, 0x100), (rlc, 3), (0x208d, 0x5000_0000), (0x208d, 0)];
        assert_eq!(what, if first { self.story() } else { all[..if bare { 6 } else { 4 }].to_vec() });
        // Ogni firmware al suo posto, e chi lo legge pronto a partire: uno vuol sapere la versione, gli altri da dove.
        for ((_, name), (at, code)) in self.m.doors().0.iter().zip(&self.keeper.code) {
            if *name == "mec2" && !self.m.is(&["kaveri"]) {
                assert!(code.is_empty());
                continue;
            }
            let want: Vec<u32> = piece(self.m, name, 2 * (*name == "mec") as usize).chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
            let version = u16::from_le_bytes((self.m.files)(&format!("{}_rlc.bin", self.m.stem)).unwrap()[16..18].try_into().unwrap());
            assert!(*code == want && *at == if *name == "rlc" && !first { version as usize } else { 0 }, "firmware {name}");
        }
        // Prima di farlo ripartire da capo lo si ferma tutto insieme.
        assert!(when[if when.len() > 6 { 2 } else { 0 }..].is_sorted_by(|a, b| a + 50 <= *b) && self.now >= when[3] + 50);
        assert!(self.cuts > 0 || self.now < 600_000, "ha aspettato chi non doveva rispondere: {} µs", self.now);
        assert!(self.keeper.fresh, "nessuno ha dimenticato le tabelle di prima");
        assert_eq!(self.shift(0x80e) + PAGE, self.m.base + self.size);
        // Lo spazio 0 sta tutto nella sua tabella; quella lunga degli altri è fatta di pagine intere.
        assert_eq!((self.shift(0x55f) + PAGE - self.shift(0x557), (self.shift(0x560) + PAGE) % (1 << 30)), (2 * MB, 0));
        self.mine(self.shift(0x80f), PAGE);
        for r in [0x546, 0x547] {
            let at = self.shift(r);
            // Nella prima GCN non può stare in RAM.
            assert!(if first { at == self.shift(0x80f) } else { self.blocks.iter().any(|(bus, b)| at >= *bus && at + PAGE <= bus + b.len as u64) }, "pagina a perdere");
        }
        assert!((2..16).all(|id| self.regs[&top(id)] == self.regs[&top(1)]));
    }

    /// La descrizione della coda dice dove c'è una parola con tutte le unità accese.
    pub fn whole(&mut self) -> bool {
        let at = self.queue(0) + 4 * 126;
        let at = pair(self.cp(0, at), self.cp(0, at + 4));
        self.cp(0, at) == !0
    }

    /// Dalle tabelle alla pagina: lo spazio 0 ne ha una sola in fila, gli altri due livelli.
    pub fn climb(&mut self, vm: u32, va: u64) -> u64 {
        let other = (vm > 0) as u32;
        let (from, to, mut table) = (self.shift(0x557 + other), self.shift(0x55f + other), self.shift(top(vm)));
        assert!((from..to + PAGE).contains(&va), "{va:#x} è fuori dallo spazio {vm}");
        let mut k = (va - from) / PAGE;
        if vm > 0 {
            let e = self.voice(table + k / 512 * 8);
            if e & 1 == 0 {
                return e;
            }
            assert_eq!(e & !WHERE, 1, "voce {e:#x} al livello 1");
            (table, k) = (e & WHERE, k % 512);
        }
        let e = self.voice(table + k * 8);
        if e & 1 == 1 {
            self.leaf(e, 0);
            // Una pagina della scheda dice di stare in fila con le altre 511.
            assert!(e & 2 != 0 || (e & WHERE) / PAGE % 512 == k % 512, "voce {e:#x} fuori posto");
        }
        e
    }

    /// Tutto ciò che i programmi vedono: come `seen`, con due livelli.
    pub fn glance(&mut self) -> usize {
        let (base, long) = (self.m.base, self.shift(top(1)) - self.m.base);
        let len = (self.shift(0x560) + PAGE - self.shift(0x558)) / (2 * MB) * 8;
        let entry = |d: &Dev, at: u64| pair(d.vram[at as usize / 4], d.vram[at as usize / 4 + 1]);
        let mut hidden = self.keeper.used.clone();
        hidden.insert(self.shift(0x80f) - base);
        assert!((long..long + len).step_by(PAGE as usize).all(|p| hidden.insert(p)), "tabella due volte");
        let (mut own, mut n) = (vec![], 0);
        for e in (0..len / 8).map(|i| entry(self, long + 8 * i)).filter(|e| *e != 0).collect::<Vec<_>>() {
            assert_eq!(e & !WHERE, 1, "voce {e:#x} al livello 1");
            let t = (e & WHERE) - base;
            assert!(hidden.insert(t), "tabella {t:#x} due volte");
            for e in (0..512).map(|k| entry(self, t + 8 * k)).filter(|e| *e != 0) {
                self.leaf(e, 0);
                let to = e & WHERE;
                match e & 2 {
                    0 => own.push(to - self.m.real),
                    _ => assert!(self.blocks.range(..=to).next_back().is_some_and(|(bus, b)| to - bus < b.len as u64), "vede {to:#x}, che non è più del driver"),
                }
                n += (e & 2 != 0) as usize;
            }
        }
        hidden.insert(self.shift(top(0)) - base);
        assert!(own.iter().all(|p| !hidden.contains(p)), "i programmi vedono ciò che è del driver");
        n
    }

    /// Nessuno dei due spazi porta più da nessuna parte.
    pub fn blind(&self) -> bool {
        let at = |r: u32| (self.shift(r) - self.m.base) as usize / 4;
        let len = ((self.shift(0x560) + PAGE) / (2 * MB) * 2) as usize;
        self.vram[at(top(1))..][..len].iter().chain(&self.vram[at(top(0))..][..1024]).all(|w| *w == 0)
    }
}
