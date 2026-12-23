//! Frequenza e turbo: chiede alla CPU di scegliersela da sola, tra il minimo e il massimo che dichiara.
//!
//! - Intel da Skylake: HWP (SDM vol. 3, capitolo «Hardware-Controlled Performance States»).
//! - AMD da Zen 3 (e certi Zen 2): CPPC coi registri MSR (PPR, «Collaborative Processor Performance Control»).
//! - Intel da Sandy Bridge a Broadwell: rapporto fisso, il turbo se c'è corrente.
//!
//! Le altre restano come le ha messe il firmware. Fatti confrontati con `intel_pstate.c` e `amd-pstate.c` di Linux
//! (GPL-2.0: codice nostro). Tensioni e limiti termici li tiene la CPU: qui non si toccano.

/// CPUID e registri MSR del core che chiama.
pub trait Msr {
    fn cpuid(&mut self, leaf: u32) -> [u32; 4];
    /// Solo registri che la CPU dichiara di avere.
    fn read(&mut self, n: u32) -> u64;
    /// `false` se la CPU ha rifiutato.
    fn write(&mut self, n: u32, v: u64) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Tocca al firmware (o all'ipervisore).
    Firmware,
    Hwp,
    Cppc,
    /// Rapporto fisso di PERF_CTL.
    Ratio,
}

impl Way {
    pub fn name(self) -> &'static str {
        match self {
            Way::Firmware => "firmware",
            Way::Hwp => "Intel HWP",
            Way::Cppc => "AMD CPPC",
            Way::Ratio => "Intel, rapporto fisso",
        }
    }
}

/// Cosa è stato chiesto. Unità della CPU: su Intel di solito 100 MHz, su AMD una scala propria.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Set {
    pub way: Way,
    pub min: u8,
    /// Frequenza garantita senza turbo.
    pub base: u8,
    pub max: u8,
}

const NONE: Set = Set { way: Way::Firmware, min: 0, base: 0, max: 0 };

/// Preferenza tra prestazioni (0) e consumo (255), come i profili bilanciati di Linux.
const EPP_AC: u64 = 0x80;
const EPP_BATTERY: u64 = 0xC0;

fn byte(v: u64, at: u32) -> u8 {
    (v >> at) as u8
}

/// Regola il core che chiama. Si può ripetere: a ogni cambio di alimentazione e dopo la sospensione.
pub fn apply(m: &mut impl Msr, battery: bool) -> Set {
    let l0 = m.cpuid(0);
    let l1 = m.cpuid(1);
    if l1[2] >> 31 != 0 {
        return NONE;
    }
    let epp = if battery { EPP_BATTERY } else { EPP_AC };
    match [l0[1], l0[3], l0[2]] {
        // GenuineIntel
        [0x756E_6547, 0x4965_6E69, 0x6C65_746E] => intel(m, l0[0], l1, epp, battery),
        // AuthenticAMD
        [0x6874_7541, 0x6974_6E65, 0x444D_4163] => amd(m, epp),
        _ => NONE,
    }
}

fn intel(m: &mut impl Msr, leaves: u32, l1: [u32; 4], epp: u64, battery: bool) -> Set {
    let l6 = if leaves >= 6 { m.cpuid(6) } else { [0; 4] };
    // Turbo spento dal firmware: si rispetta.
    let turbo = m.read(0x1A0) >> 38 & 1 == 0;
    if l6[0] & 1 << 7 != 0 && m.write(0x770, 1) {
        if l6[0] & 1 << 8 != 0 {
            m.write(0x773, 0);
        }
        let caps = m.read(0x771);
        let (top, base, low) = (byte(caps, 0), byte(caps, 8), byte(caps, 24));
        let max = if turbo { top } else { base };
        if low == 0 || max < low {
            return NONE;
        }
        // Obiettivo 0: sceglie la CPU. Finestra 0: anche quella.
        let mut v = low as u64 | (max as u64) << 8;
        if l6[0] & 1 << 10 != 0 {
            v |= epp << 24;
        } else {
            bias(m, l6, battery);
        }
        return if m.write(0x774, v) { Set { way: Way::Hwp, min: low, base, max } } else { NONE };
    }
    let model = (l1[0] >> 4 & 15) | (l1[0] >> 12 & 0xF0);
    let old = matches!(model, 0x2A | 0x2D | 0x3A | 0x3E | 0x3C | 0x3F | 0x45 | 0x46 | 0x3D | 0x47 | 0x4F | 0x56);
    // EIST presente e acceso dal firmware.
    if l1[0] >> 8 & 15 != 6 || !old || l1[2] & 1 << 7 == 0 || m.read(0x1A0) & 1 << 16 == 0 {
        return NONE;
    }
    let info = m.read(0xCE);
    let (base, low) = (byte(info, 8), byte(info, 40));
    let top = byte(m.read(0x1AD), 0);
    // A batteria senza turbo: qui la CPU non sa scendere da sola.
    let max = if turbo && !battery { top.max(base) } else { base };
    if base == 0 || low > base {
        return NONE;
    }
    bias(m, l6, battery);
    if m.write(0x199, (max as u64) << 8) { Set { way: Way::Ratio, min: low, base, max } } else { NONE }
}

/// ENERGY_PERF_BIAS: 0 prestazioni, 15 risparmio.
fn bias(m: &mut impl Msr, l6: [u32; 4], battery: bool) {
    if l6[2] & 1 << 3 != 0 {
        m.write(0x1B0, if battery { 8 } else { 6 });
    }
}

fn amd(m: &mut impl Msr, epp: u64) -> Set {
    if m.cpuid(0x8000_0000)[0] < 0x8000_0008 || m.cpuid(0x8000_0008)[1] & 1 << 27 == 0 || !m.write(0xC001_02B1, 1) {
        return NONE;
    }
    let caps = m.read(0xC001_02B0);
    // Il minimo è l'ultimo punto efficiente: sotto, la CPU va più piano senza consumare meno.
    let (low, base, max) = (byte(caps, 8).max(byte(caps, 0)), byte(caps, 16), byte(caps, 24));
    if low == 0 || max < low {
        return NONE;
    }
    let v = max as u64 | (low as u64) << 8 | epp << 24;
    if m.write(0xC001_02B3, v) { Set { way: Way::Cppc, min: low, base, max } } else { NONE }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Cpu {
        id: HashMap<u32, [u32; 4]>,
        msr: HashMap<u32, u64>,
        wrote: Vec<(u32, u64)>,
        refuse: Option<u32>,
    }

    impl Msr for Cpu {
        fn cpuid(&mut self, l: u32) -> [u32; 4] {
            self.id.get(&l).copied().unwrap_or_default()
        }
        fn read(&mut self, n: u32) -> u64 {
            *self.msr.get(&n).unwrap_or_else(|| panic!("registro {n:#x} non dichiarato"))
        }
        fn write(&mut self, n: u32, v: u64) -> bool {
            if self.refuse == Some(n) {
                return false;
            }
            self.wrote.push((n, v));
            true
        }
    }

    fn intel(model: u32, l6: [u32; 4]) -> Cpu {
        let sig = 6 << 8 | (model & 15) << 4 | (model >> 4) << 16;
        let id = [(0, [0x16, 0x756E_6547, 0x6C65_746E, 0x4965_6E69]), (1, [sig, 0, 1 << 7, 0]), (6, l6)];
        Cpu { id: id.into(), msr: [(0x1A0, 1 << 16)].into(), ..Cpu::default() }
    }

    fn amd() -> Cpu {
        let id = [(0, [0x10, 0x6874_7541, 0x444D_4163, 0x6974_6E65]), (0x8000_0000, [0x8000_0028, 0, 0, 0]), (0x8000_0008, [0, 1 << 27, 0, 0])];
        Cpu { id: id.into(), msr: [(0xC001_02B0, 0xC4_91_3A_0F)].into(), ..Cpu::default() }
    }

    #[test]
    fn hwp() {
        let mut c = intel(0x9A, [1 << 7 | 1 << 8 | 1 << 10, 0, 1 << 3, 0]);
        c.msr.insert(0x771, 0x01_0B_1C_2F);
        assert_eq!(apply(&mut c, false), Set { way: Way::Hwp, min: 1, base: 0x1C, max: 0x2F });
        assert_eq!(c.wrote, [(0x770, 1), (0x773, 0), (0x774, 0x8000_2F01)]);
        c.wrote.clear();
        apply(&mut c, true);
        assert_eq!(c.wrote.last(), Some(&(0x774, 0xC000_2F01)));
        // Turbo spento nel firmware: ci si ferma alla frequenza garantita.
        c.msr.insert(0x1A0, 1 << 38);
        assert_eq!(apply(&mut c, false).max, 0x1C);
        // Una CPU che rifiuta resta com'era.
        c.refuse = Some(0x774);
        assert_eq!(apply(&mut c, false), NONE);
    }

    #[test]
    fn cppc() {
        let mut c = amd();
        assert_eq!(apply(&mut c, false), Set { way: Way::Cppc, min: 0x3A, base: 0x91, max: 0xC4 });
        assert_eq!(c.wrote, [(0xC001_02B1, 1), (0xC001_02B3, 0x8000_3AC4)]);
        // Zen 2 senza i registri: niente letture né scritture.
        let mut c = amd();
        c.id.insert(0x8000_0008, [0; 4]);
        c.msr.clear();
        assert_eq!((apply(&mut c, false), c.wrote.len()), (NONE, 0));
    }

    #[test]
    fn rapporto_fisso() {
        let mut c = intel(0x3A, [0, 0, 1 << 3, 0]);
        c.msr.extend([(0xCE, 0x08 << 40 | 0x22 << 8), (0x1AD, 0x2325_2627)]);
        assert_eq!(apply(&mut c, false), Set { way: Way::Ratio, min: 8, base: 0x22, max: 0x27 });
        assert_eq!(c.wrote, [(0x1B0, 6), (0x199, 0x2700)]);
        assert_eq!(apply(&mut c, true).max, 0x22);
        // Modello sconosciuto: non si tocca.
        assert_eq!(apply(&mut intel(0x1A, [0; 4]), false), NONE);
    }

    #[test]
    fn macchina_virtuale() {
        let mut c = intel(0x9A, [1 << 7, 0, 0, 0]);
        c.id.get_mut(&1).unwrap()[2] |= 1 << 31;
        c.msr.clear();
        assert_eq!((apply(&mut c, false), c.wrote.len()), (NONE, 0));
    }
}
