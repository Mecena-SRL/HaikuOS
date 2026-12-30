//! I chip Realtek che stanno sul bus SoundWire dei portatili Intel: la presa delle cuffie, i microfoni, gli altoparlanti. Quasi
//! tutti fanno più cose insieme, e ognuna ha una porta sua sul bus.
//!
//! I comandi per suonare sono quelli di una norma comune (SDCA): frequenza, energia, volume e muto di ogni funzione. L'avvio no: ogni
//! chip vuole i suoi registri, in ordine, e qualche attesa mentre si tara. Qui ogni modello è una tabella di passi e una di porte.
//! Registri, valori e ordine sono fatti ricavati dal comportamento di Linux (`sound/soc/codecs/rt*`, GPL: studiati); il codice è nostro.

use alloc::{format, string::String, vec, vec::Vec};

use crate::hal::Kind;
use crate::sdw::{Io, Lane, Line, Links, Miss};
use crate::sof::Gen;

/// Un passo dell'avvio. `W…` lavora su un registro da 16 bit del produttore, `B…` su uno da un byte.
#[derive(Clone, Copy)]
enum Do {
    Word(u32, u16),
    Edit(u32, u16, u16),
    Byte(u32, u8),
    Bits(u32, u8, u8),
    /// Aspetta che questi bit valgano così, al massimo un secondo: poi si va avanti comunque.
    Till(u32, u16, u16),
    See(u32, u8, u8),
    /// Aspetta che due registri vicini smettano di muoversi.
    Calm(u32),
    Rest(u16),
    /// Solo se la versione del chip è questa: quanti passi riguarda.
    Only(u32, u32, u8),
    /// Solo se questi bit valgono così.
    When(u32, u8, u8, u8),
}

use Do::*;

/// Registro `reg` del blocco `nid`.
const fn r(nid: u32, reg: u32) -> u32 {
    nid << 20 | reg
}

const fn w(nid: u32, reg: u32, v: u16) -> Do {
    Word(r(nid, reg), v)
}

/// Cambia i bit `mask`.
const fn e(nid: u32, reg: u32, mask: u16, v: u16) -> Do {
    Edit(r(nid, reg), mask, v)
}

const fn bytes<const N: usize>(p: [(u32, u8); N]) -> [Do; N] {
    let (mut v, mut i) = ([Rest(0); N], 0);
    while i < N {
        v[i] = Byte(p[i].0, p[i].1);
        i += 1;
    }
    v
}

/// Indirizzo SDCA: funzione (1 presa, 2 microfoni, 4 altoparlanti), elemento, comando, canale.
const fn ctl(func: u32, ent: u32, c: u32, ch: u32) -> u32 {
    1 << 30 | func << 22 | (ent & 0x40) << 15 | (ent & 0x3F) << 7 | (c & 0x30) << 15 | (c & 0xF) << 3 | (ch & 0x38) << 12 | ch & 7
}

/// Una cosa che il chip sa fare, e i suoi elementi: orologi, alimentazioni, volume e muto, preamplificatore.
struct Way {
    kind: Kind,
    input: bool,
    dp: u8,
    func: u32,
    clocks: &'static [u32],
    power: &'static [u32],
    volume: u32,
    boost: Option<u32>,
    /// Quali versioni ce l'hanno: bit, valore.
    only: (u32, u32),
}

struct Model {
    parts: &'static [u16],
    init: &'static [Do],
    ways: &'static [Way],
    /// Un amplificatore: niente volume suo, e va detto quali canali suona.
    amp: bool,
    /// Dice quando un'alimentazione è salita davvero.
    tells: bool,
}

const fn phones(dp: u8, power: &'static [u32]) -> Way {
    Way { kind: Kind::Headphones, input: false, dp, func: 1, clocks: &[1, 0x11], power, volume: 5, boost: None, only: (0, 0) }
}

/// Il microfono delle cuffie, coi 20 dB che gli servono.
const fn headset(dp: u8, power: &'static [u32]) -> Way {
    Way { kind: Kind::Mic, input: true, volume: 0xF, boost: Some(0x44), ..phones(dp, power) }
}

const fn speakers(dp: u8, power: &'static [u32]) -> Way {
    Way { kind: Kind::Speaker, func: 4, clocks: &[0x31], volume: 6, ..phones(dp, power) }
}

/// I microfoni nel coperchio, se passano dal chip.
const fn lid(dp: u8, power: &'static [u32], clocks: &'static [u32]) -> Way {
    Way { kind: Kind::Mic, input: true, func: 2, clocks, volume: 0x1E, ..phones(dp, power) }
}

/// Nella versione, il computer è un Dell: la presa delle cuffie dell'ALC711 è sul secondo filo.
const DELL: u32 = 1 << 16;

const MODELS: [Model; 6] = [
    Model { parts: &[0x722], init: RT722, amp: false, tells: true, ways: &[speakers(3, &[0x23]), phones(1, &[0x40]), headset(2, &[0x12]), lid(6, &[0x2A], &[0x1F])] },
    Model { parts: &[0x721, 0x718], init: RT721, amp: false, tells: false, ways: &[speakers(3, &[0x41]), phones(1, &[0x40]), headset(2, &[0x12]), lid(6, &[0x2A], &[0x1F])] },
    Model {
        parts: &[0x712, 0x713, 0x716, 0x717],
        init: RT712,
        amp: false,
        tells: false,
        ways: &[Way { only: (NO_AMP, 0), ..speakers(3, &[0x23]) }, phones(1, &[0x40]), headset(4, &[0x12]), Way { only: (0xF00, 0x100), ..lid(8, &[0x11], &[0x1F, 0x1C]) }],
    },
    Model { parts: &[0x711], init: RT711, amp: false, tells: false, ways: &[phones(3, &[0x28]), headset(2, &[0x29])] },
    Model { parts: &[0x1316], init: RT1316, amp: true, tells: false, ways: &[Way { clocks: &[], volume: 3, ..speakers(1, &[0x31, 0x32, 0x33]) }] },
    Model { parts: &[0x1318], init: RT1318, amp: true, tells: false, ways: &[Way { clocks: &[0x21], volume: 3, ..speakers(1, &[0x31]) }] },
];

/// Nella versione: è un ALC713, senza altoparlanti.
const NO_AMP: u32 = 1 << 17;

const RT722: &[Do] = &[
    e(0x20, 0x1A, 0x4000, 0x4000), e(0x61, 0x08, 1, 1),
    Only(0xF00, 0, 1), w(0x20, 0x1A, 0xB091),
    // Microfoni.
    w(0x61, 0x25, 0x2A29), w(0x61, 0x26, 0x2A00), w(0x61, 0x28, 0x2A2A), w(0x61, 0x10, 0x2626), w(0x61, 0x15, 0x1E00), w(0x61, 0x11, 0x1515),
    w(0x61, 0x17, 0x0304), w(0x61, 0x13, 0x0304), w(0x61, 0x06, 0), Byte(0x4098_1300, 1), Byte(0x2F5C, 0x25), Byte(0x2F03, 6),
    Only(0xF00, 0x100, 1), Byte(0x2F52, 0),
    Byte(0x4088_0000, 0x20), e(0x61, 0, 0x7011, 0),
    // Altoparlanti.
    w(0x20, 0x3C, 0xC215), w(0x58, 0x1_0000, 0x702C), w(0x58, 0x1_0000, 0xF02D), w(0x61, 0x29, 0x2323), w(0x61, 0x55, 2), Byte(0x4138_8100, 4),
    Only(0xF00, 0x100, 1), Byte(0x2F54, 0),
    Byte(0x4108_0000, 0x20),
    // Cuffie, con la taratura.
    w(0x20, 0x04, 0xA081), w(0x61, 0x46, 0xA009), w(0x61, 0x64, 0xCF00), w(0x61, 0x65, 0x000F), w(0x61, 0x60, 0x1100), w(0x61, 0x67, 0x0C12),
    w(0x20, 0x09, 0x7002), w(0x20, 0x3C, 0xC215), w(0x20, 0x67, 0x4100), w(0x58, 0x03, 0x008D), Rest(10), Till(r(0x58, 3), 0x40, 0),
    w(0x61, 0x25, 0x2A12), w(0x61, 0x23, 0x3429), w(0x61, 0x24, 0x4112), w(0x61, 0x22, 0x4040), w(0x61, 0x76, 0x4141), w(0x61, 0x70, 0x0101),
    Byte(0x2F58, 7), Byte(0x2F03, 6), e(0x20, 0x45, 0x200, 0x200), e(0x20, 0x63, 0x4000, 0x4000), w(0x20, 0x4A, 0x0010),
    Only(0xF00, 0x100, 1), Byte(0x2F51, 0),
    Byte(0x4048_0000, 0x20),
    // La presa.
    w(0x61, 0x03, 0x016E), Byte(0x4040_0188, 0), Byte(0x4040_0688, 0), w(0x61, 0x45, 0), e(0x61, 0x46, 0x4000, 0x4000),
];

/// Due famiglie sotto lo stesso nome: S (bit 4 della versione a zero) e U.
const RT721: &[Do] = &[
    e(0x20, 0x26, 0x4000, 0x4000), e(0x61, 0x06, 1, 1),
    // Microfoni.
    w(0x5F, 0x31, 0x8000), w(0x01, 0x0A, 0xE000), w(0x5F, 0x31, 0x8007), w(0x61, 0x5A, 0x2A2A), w(0x61, 0x5B, 0x2A00), w(0x61, 0x54, 0x2A2A),
    w(0x61, 0x53, 0x2626), w(0x61, 0x57, 0x1E00), w(0x61, 0x55, 0x1515),
    Only(0xF0, 0, 1), w(0x61, 0x6A, 0x0304),
    Only(0xF0, 0x10, 1), w(0x61, 0x70, 0x0304),
    w(0x61, 0x6D, 0x0304), w(0x61, 0x05, 0), Byte(0x4098_1300, 1), w(0x59, 0x1_0009, 0x2E01), w(0x40, 0, 0x0B00), w(0x40, 0, 0x0B40),
    Only(0xF0, 0, 1), Byte(0x2F5C, 0x25),
    Only(0xF0, 0x10, 2), Byte(0x2F5C, 1), Byte(0x2F52, 0),
    // Un fronte dell'orologio porta il microfono sinistro, l'altro il destro.
    Byte(0x4088_0000, 0x20), e(0x61, 0, 0x7FFF, 0x0444),
    // Altoparlanti.
    w(0x61, 0x92, 0x5561), w(0x20, 0x13, 0x8003), Byte(0x4138_0100, 4), Byte(0x4100_1189, 0), Byte(0x4100_118A, 0), Byte(0x4120_0A89, 0),
    Byte(0x4120_0A8A, 0), Byte(0x2F5D, 1),
    Only(0xF0, 0x10, 1), Byte(0x2F54, 0),
    Byte(0x4108_0000, 0x20),
    // Cuffie, famiglia S.
    Only(0xF0, 0, 68),
    w(0x0A, 0x04, 0xAE05), w(0x5F, 0x44, 0x6048), w(0x61, 0x0D, 0x8011), w(0x61, 0x1A, 0xCF00), w(0x61, 0x1B, 0x000F), w(0x61, 0x18, 0x1100),
    w(0x61, 0x1C, 0x0C12), w(0x09, 0x07, 0xC004), w(0x40, 0, 0x0B00), w(0x40, 0, 0x0B40), w(0x5F, 0x45, 0x333B), w(0x0C, 0x1B, 0x5522),
    w(0x0C, 0x05, 0x4540), w(0x0C, 0x08, 0xA107), w(0x5B, 0x1_0017, 0x180F), w(0x0C, 0x24, 0x4400), w(0x5F, 0x45, 0x3B3B), w(0x03, 0x1_0400, 0x3043),
    w(0x5F, 0x45, 0x3F3B), w(0x03, 0x1_0401, 0x3000), w(0x03, 0x1_0402, 0x1B00), w(0x03, 0x1_0300, 0x000C), w(0x03, 0x1_0301, 0x3000), w(0x03, 0x1_0302, 0x1B00),
    w(0x5F, 0x48, 0x0008), w(0x04, 0x02, 0x55FF), w(0x04, 0x03, 0xCC00), w(0x01, 0x07, 0x6677), w(0x01, 0x0B, 0x7600), w(0x09, 0x1_0000, 0x00A1),
    w(0x5F, 0x44, 0x6048), w(0x0F, 0x05, 0x002A), w(0x61, 0x2D, 0x1234), w(0x61, 0x2E, 0x3512), w(0x61, 0x2C, 0x4040), w(0x61, 0x2F, 0x1201),
    Byte(0x2F58, 1), Byte(0x2F59, 1), w(0x5F, 0x44, 0x6040), w(0x09, 0x1_0001, 0x1256), w(0x09, 0x1_0002, 0), w(0x09, 0x1_0003, 0),
    w(0x09, 0x04, 0x7788), e(0x09, 0x1_0202, 4, 4), w(0x08, 0x02, 0xCC04), w(0x0B, 0x01, 0), Calm(r(0x58, 0x1_003A)), w(0x0C, 0x06, 0xD000),
    w(0x5F, 0x70, 0xC820), w(0x0C, 0x05, 0x0540), w(0x58, 0x1_0030, 0xEE00), w(0x58, 0x1_0033, 0x6000), w(0x58, 0x1_0035, 0x0036), w(0x58, 0x1_0000, 0x0020),
    w(0x58, 0x1_0000, 0x0021), w(0x58, 0x1_0000, 0x8021), Calm(r(0x58, 0x1_003A)), w(0x0C, 0x05, 0x4540), w(0x0A, 0x04, 0x2E05), Bits(0x2F51, 0x7F, 0),
    e(0x61, 0x07, 3, 0), e(0x61, 0x02, 0x1C00, 0), e(0x09, 0x06, 0xC000, 0xC000), e(0x5B, 0x1_0017, 0x1C, 4), e(0x09, 0x07, 7, 4), e(0x0A, 0x04, 0xF, 3),
    Byte(0x4048_0000, 0x20), Rest(500),
    // Cuffie, famiglia U.
    Only(0xF0, 0x10, 49),
    w(0x5F, 0x10, 0xFFB7), w(0x5F, 0x20, 0xFFB7), w(0x5F, 0x30, 0xFFB7), w(0x5F, 0x44, 0x6048), w(0x61, 0x0D, 0x8011), w(0x61, 0x1A, 0xCF00),
    w(0x61, 0x1B, 0x000F), w(0x61, 0x18, 0x1100), w(0x61, 0x1C, 0x0C12), w(0x09, 0x07, 0xC004), w(0x40, 0, 0x0B00), w(0x40, 0, 0x0B40),
    w(0x5F, 0x45, 0x333B), w(0x58, 0x1_0135, 0x8036), w(0x58, 0x1_0130, 0xEE03), w(0x58, 0x1_0133, 0x6000), w(0x0C, 0x05, 0x4140), w(0x58, 0x1_0100, 0x0006),
    w(0x58, 0x1_0100, 0x8006), Till(r(0x58, 0x1_0100), 0x8000, 0), w(0x0A, 0x04, 0x2E05), Only(0xF, 1, 1), w(0x0A, 0x04, 0x2205), w(0x5F, 0x45, 0x3B3B),
    w(0x03, 0x1_0400, 0x3043), w(0x5F, 0x45, 0x3F33), w(0x03, 0x1_0401, 0x3000), w(0x03, 0x1_0402, 0x1B00), w(0x03, 0x1_0300, 0x000F), w(0x03, 0x1_0301, 0x3000),
    w(0x03, 0x1_0302, 0x1B00), w(0x5F, 0x48, 0x0008), w(0x61, 0x2D, 0x1234), w(0x61, 0x2E, 0x3512), w(0x61, 0x2C, 0x4040), w(0x61, 0x2F, 0x1201),
    Byte(0x2F58, 1), Byte(0x2F59, 1), Byte(0x2F51, 0), w(0x5F, 0x44, 0x6040), w(0x09, 0x1_0001, 0x3256), w(0x09, 0x1_0002, 0),
    w(0x09, 0x1_0003, 0), w(0x09, 0x04, 0x7778), w(0x09, 0x1_0202, 0x02E4), w(0x08, 0x02, 0xCC04), w(0x0C, 0x08, 0xA105),
    w(0x0B, 0x01, 0), Byte(0x4048_0000, 0x20),
    // La presa.
    w(0x61, 0x02, 0x036E), Byte(0x4040_0188, 0), Byte(0x4040_0688, 0), w(0x61, 0x0C, 0), e(0x61, 0x0D, 0x4000, 0x4000),
];

/// La versione A (bit 8-11 a zero) e la B, che ha anche i microfoni.
const RT712: &[Do] = &[
    Only(0xF00, 0, 7),
    w(0x20, 0x04, 0xAA81), w(0x20, 0x0E, 0xA1E0), w(0x5B, 0x29, 0), w(0x5B, 0x2A, 0), w(0x5F, 0x08, 0), Byte(0x3201, 0x23), w(0x20, 0x24, 0x043A),
    Only(0xF00, 0x100, 21),
    w(0x20, 0x0B, 0x7778), w(0x61, 0xA6, 0x1526), w(0x61, 0xB1, 0x0304), w(0x61, 0xA2, 0x1F1E), w(0x61, 0xB0, 0x0304), w(0x61, 0x06, 0x8010),
    Byte(0x4098_1300, 1), w(0x59, 0x1E, 0x3200), Byte(0x3201, 0x23), Byte(0x4088_0000, 0x20), e(0x61, 0, 0xFF, 0x44), w(0x5B, 0x23, 0x042A),
    w(0x57, 0x0C, 0x1FFF), w(0x20, 0x0C, 0xEC67), w(0x20, 0x04, 0xAA81), w(0x20, 0x0E, 0xA1E0), w(0x5B, 0x29, 0), w(0x5B, 0x2A, 0),
    Byte(0x3201, 0x23), w(0x20, 0x09, 0x2802), w(0x20, 0x3C, 0xF215),
    // Taratura.
    w(0x20, 0x67, 0x4100), w(0x58, 0, 0x7883), w(0x58, 0, 0xF893), Till(r(0x58, 0), 0x8000, 0), w(0x20, 0x67, 0x4500), w(0x5B, 0, 0x040F),
    w(0x5B, 0x05, 0), w(0x20, 0x4A, 0x0010), e(0x61, 0x53, 0x3000, 0), Byte(0x4058_0480, 1),
    Only(0xF00, 0, 6), w(0x61, 0x26, 0x1112), w(0x61, 0x23, 0x3412), w(0x61, 0x22, 0x4040), e(0x61, 0x0E, 1, 0), Byte(0x2F50, 0), Byte(0x2F54, 0),
    Only(0xF00, 0x100, 2), w(0x61, 0x72, 3), Byte(0x4048_0000, 0x20),
    // Altoparlanti.
    Only(0xF00 | NO_AMP, 0, 1), w(0x61, 0x2C, 0x2323),
    Only(0xF00 | NO_AMP, 0x100, 2), w(0x20, 0x0C, 0xEC63), w(0x20, 0x37, 0xFFF5),
    Only(NO_AMP, 0, 2), w(0x61, 0x55, 2), Byte(0x4138_0100, 4),
    Only(0xF00, 0x100, 1), Byte(0x4108_0000, 0x20),
    // La presa.
    w(0x61, 0x65, 0xFFF0), e(0x61, 0x60, 0x1100, 0x1100), e(0x61, 0x67, 0xF000, 0), e(0x61, 0x45, 0x0C00, 0x0C00), e(0x61, 0x46, 0x20, 0),
    Only(0xF00, 0, 1), w(0x20, 0x24, 0x043A),
    e(0x61, 0x45, 0x80, 0x80), e(0x61, 0x45, 0x80, 0),
];

/// Due versioni: D0 (0) e D1 (1).
const RT711: &[Do] = &[
    e(0x20, 0x1A, 0x4000, 0x4000), e(0x61, 0x08, 1, 1),
    Only(0xF, 0, 10),
    w(0x20, 0x6D, 0x0E00), w(0x61, 0x0A, 0x0008), Byte(0x2F5A, 1), w(0x20, 0xB7, 0x8728), w(0x20, 0x47, 0xA472), Byte(0x2F50, 2),
    e(0x5F, 0x05, 0x6000, 0x6000), e(0x20, 0x47, 0x0C, 0x0C), w(0x61, 0x06, 0), w(0x5E, 0x10, 0x0050),
    Only(0xF, 1, 7),
    e(0x61, 0x03, 0x0300, 0), w(0x20, 0x47, 0xA43E), Byte(0x2F5A, 5), w(0x20, 0x6A, 0x0500), w(0x20, 0x06, 0x6173), w(0x61, 0x06, 0),
    w(0x5E, 0x10, 0x0050),
    e(0x20, 0xB0, 0x1800, 0x0800), e(0x61, 0x36, 0x20, 0),
    // Taratura.
    When(0x320C, 0x40, 0, 1), e(0x5F, 0x01, 0x10, 0x10), See(0x320C, 0x40, 0x40), e(0x20, 0x6F, 0x2000, 0x2000), e(0x20, 0x6F, 0xF, 0),
    e(0x58, 0, 8, 0), e(0x58, 0, 8, 8),
    Only(0xF, 0, 1), e(0x58, 0, 0x4000, 0x4000),
    e(0x58, 0, 0x8000, 0x8000), Till(r(0x58, 0), 0x8000, 0), e(0x20, 0x6F, 0x40, 0x40), w(0x20, 0x4A, 0x201B),
    Byte(0x4058_0300, 4),
    // La presa.
    e(0x61, 0x3C, 0x80F0, 0x8000), e(0x61, 0x38, 0x11DD, 0x11DD), w(0x61, 0x3D, 0xFFFF), e(0x61, 0x3F, 0xF000, 0), e(0x61, 0x35, 0x0C00, 0x0C00),
    Only(DELL, DELL, 3), e(0x20, 0x08, 2, 2), e(0x20, 0x09, 0x2002, 0x2002), e(0x20, 0x11, 0x0400, 0x0400),
];

const RT1316: &[Do] = &bytes([
    (0xC000, 0x02), (0xC710, 0x17), (0xC711, 0x80), (0xC712, 0x26), (0xC713, 0x06), (0xC714, 0x80), (0xC715, 0x06), (0xC702, 0x0A),
    (0xC703, 0x0A), (0xC001, 0x45), (0xC003, 0x00), (0xC004, 0x11), (0xC005, 0x00), (0xC006, 0x00), (0xC106, 0x00), (0xC007, 0x11),
    (0xC008, 0x11), (0xC009, 0x00), (0x2F0A, 0x00), (0xD101, 0xF0), (0xD103, 0x9B), (0x2F36, 0x8E), (0x3206, 0x80), (0x3211, 0x0B),
    (0x3216, 0x06), (0xC614, 0x20), (0xC615, 0x0A), (0xC616, 0x02), (0xC617, 0x00), (0xC60B, 0x10), (0xC60E, 0x05), (0xC102, 0x00),
    (0xC090, 0xB0), (0xC00F, 0x01), (0xC09C, 0x7B), (0xC602, 0x07), (0xC603, 0x07), (0xC0A3, 0x71), (0xC00B, 0x30), (0xC093, 0x80),
    (0xC09D, 0x80), (0xC0B0, 0x77), (0xC010, 0xA5), (0xC050, 0x83), (0x2F55, 0x03), (0x3217, 0xB5), (0x3202, 0x02), (0x4100_1208, 0x00),
    (0x2232, 0x80), (0xC0B0, 0x77), (0xC011, 0x00), (0xC020, 0x00), (0xC023, 0x00), (0x3101, 0x00), (0x3004, 0xA0), (0x3005, 0xB1),
    (0xC007, 0x11), (0xC008, 0x11), (0xC009, 0x00), (0xC022, 0xD6), (0xC025, 0xD6), (0xD001, 0x03), (0xD002, 0xBF), (0xD003, 0x03),
    (0xD004, 0xBF),
]);

const RT1318: &[Do] = &bytes([
    (0xC001, 0x43), (0xC003, 0xA2), (0xC004, 0x44), (0xC005, 0x44), (0xC006, 0x33), (0xC007, 0x64), (0xC320, 0x20), (0xF203, 0x18),
    (0xF211, 0x00), (0xF212, 0x26), (0xF20D, 0x17), (0xF214, 0x06), (0xF20E, 0x00), (0xF223, 0x7F), (0xF224, 0xDB), (0xF225, 0xEE),
    (0xF226, 0x3F), (0xF227, 0x0F), (0xF21A, 0x78), (0xF242, 0x3C), (0xC321, 0x0B), (0xC200, 0xD8), (0xC201, 0x27), (0xC202, 0x0F),
    (0xF800, 0x20), (0xDF00, 0x10), (0xDF5F, 0x01), (0xDF60, 0xA7), (0xC400, 0x0E), (0xC401, 0x43), (0xC402, 0xE0), (0xC403, 0x00),
    (0xC404, 0x4C), (0xC407, 0x02), (0xC408, 0x3F), (0xC300, 0x01), (0xC206, 0x78), (0xC203, 0x84), (0xC120, 0xC0), (0xC121, 0x03),
    (0xE000, 0x88), (0xC321, 0x09), (0xC322, 0x01), (0xE706, 0x0F), (0xE707, 0x30), (0xE806, 0x0F), (0xE807, 0x30), (0xED00, 0xB0),
    (0xCE04, 0x02), (0xCE05, 0x63), (0xCE06, 0x68), (0xCE07, 0x07), (0xCF04, 0x02), (0xCF05, 0x63), (0xCF06, 0x68), (0xCF07, 0x07),
    (0xCE60, 0xE3), (0xC130, 0x51), (0xF102, 0x00), (0xF103, 0x00), (0xF104, 0xF5), (0xF105, 0x06), (0xF109, 0x9B), (0xF10A, 0x0B),
    (0xF10B, 0x4C), (0xF10B, 0x5C), (0xF102, 0x00), (0xF103, 0x00), (0xF104, 0xF5), (0xF105, 0x0B), (0xF109, 0x03), (0xF10A, 0x0B),
    (0xF10B, 0x4C), (0xF10B, 0x5C), (0xF102, 0x00), (0xF103, 0x00), (0xF104, 0xF5), (0xF105, 0x0C), (0xF109, 0x7F), (0xF10A, 0x0B),
    (0xF10B, 0x4C), (0xF10B, 0x5C), (0xE604, 0x00), (0xDB00, 0x0C), (0xDD00, 0x0C), (0xDC19, 0x00), (0xDC1A, 0xFF), (0xDC1B, 0xFF),
    (0xDC1C, 0xFF), (0xDC1D, 0x00), (0xDC1E, 0x00), (0xDC1F, 0x00), (0xDC20, 0xFF), (0xDE19, 0x00), (0xDE1A, 0xFF), (0xDE1B, 0xFF),
    (0xDE1C, 0xFF), (0xDE1D, 0x00), (0xDE1E, 0x00), (0xDE1F, 0x00), (0xDE20, 0xFF), (0xDB32, 0x00), (0xDD32, 0x00), (0xDB33, 0x0A),
    (0xDD33, 0x0A), (0xDB34, 0x1A), (0xDD34, 0x1A), (0xDB17, 0xEF), (0xDD17, 0xEF), (0xDBA7, 0x00), (0xDBA8, 0x64), (0xDDA7, 0x00),
    (0xDDA8, 0x64), (0xDB19, 0x40), (0xDD19, 0x40), (0xDB00, 0x4C), (0xDB01, 0x79), (0xDD01, 0x79), (0xDB04, 0x05), (0xDB05, 0x03),
    (0xDD04, 0x05), (0xDD05, 0x03), (0xDBBB, 0x09), (0xDBBC, 0x30), (0xDBBD, 0xF0), (0xDBBE, 0xF1), (0xDDBB, 0x09), (0xDDBC, 0x30),
    (0xDDBD, 0xF0), (0xDDBE, 0xF1), (0xDB01, 0x79), (0xDD01, 0x79), (0xDC52, 0xEF), (0xDE52, 0xEF), (0x2F55, 0x22),
]);

const HZ_48000: u8 = 9;
/// Presa: che cosa ha sentito il chip (0 niente, 3 cuffie, 5 cuffie col microfono), e che cosa si è deciso che è.
const FELT: u32 = ctl(1, 0x49, 2, 0);
const TAKEN: u32 = ctl(1, 0x49, 1, 0);
const REALTEK: u16 = 0x025D;

struct Chip {
    link: usize,
    /// Il suo numero sul bus: zero, non c'è.
    n: u8,
    id: [u8; 6],
    model: Option<&'static Model>,
    version: u32,
    /// L'avvio: a che passo è, quando è cominciato, prima di quando non si fa niente, e per `Calm` l'ultima lettura.
    at: usize,
    since: u64,
    due: u64,
    last: (u16, u16),
}

impl Chip {
    fn new(link: usize, id: [u8; 6], dell: bool) -> Chip {
        let [maker, part] = [1, 3].map(|i| u16::from_be_bytes([id[i], id[i + 1]]));
        // Dalla terza versione del bus questi chip parlano SDCA; prima, con lo stesso nome, un'altra lingua.
        let model = MODELS.iter().find(|m| maker == REALTEK && id[0] >> 4 == 3 && m.parts.contains(&part));
        let version = if dell { DELL } else { 0 } | if part == 0x713 { NO_AMP } else { 0 };
        Chip { link, n: 0, id, model, version, at: 0, since: 0, due: 0, last: (0, 0) }
    }

    fn at(&self) -> (usize, u8) {
        (self.link, self.n)
    }

    fn ready(&self) -> bool {
        self.model.is_none_or(|m| self.n == 0 || self.at == m.init.len())
    }

    /// Un passo dell'avvio.
    fn step(&mut self, bus: &Links, io: &Io) -> Result<(), Miss> {
        let (Some(m), now, at) = (self.model, io.dsp.now_us().max(1), self.at()) else { return Ok(()) };
        if now < self.due {
            return Ok(());
        }
        if self.at == 0 {
            self.version = self.version & (DELL | NO_AMP) | bus.get16(io, at, r(0x20, 0)).or_else(calm)? as u32;
        }
        // Falso: non ancora.
        let done = match m.init[self.at] {
            Word(r, v) => bus.put16(io, at, r, v).map(|_| true),
            Edit(r, mask, v) => bus.get16(io, at, r).and_then(|x| bus.put16(io, at, r, x & !mask | v)).map(|_| true),
            Byte(r, v) => bus.put(io, at, r, v).map(|_| true),
            Bits(r, mask, v) => bus.get(io, at, r).and_then(|x| bus.put(io, at, r, x & !mask | v)).map(|_| true),
            Till(r, mask, v) => bus.get16(io, at, r).map(|x| x & mask == v),
            See(r, mask, v) => bus.get(io, at, r).map(|x| x & mask == v),
            Calm(r) => bus.get16(io, at, r).and_then(|a| Ok((a, bus.get16(io, at, r + 1)?))).map(|x| core::mem::replace(&mut self.last, x) == x && x.0 != 0 && x.1 != 0),
            Rest(_) => Ok(self.since != 0),
            Only(mask, v, n) => {
                self.at += if self.version & mask == v { 0 } else { n as usize };
                Ok(true)
            }
            When(r, mask, v, n) => bus.get(io, at, r).map(|x| {
                self.at += if x & mask == v { 0 } else { n as usize };
                true
            }),
        };
        // Un registro che non c'è in quella versione non ferma il resto.
        if done.or_else(|e| calm(e).map(|_: u8| true))? || self.since != 0 && now > self.since + 1_000_000 {
            (self.at, self.since) = (self.at + 1, 0);
        } else {
            self.since = if self.since == 0 { now } else { self.since };
            self.due = now + if let Rest(ms) = m.init[self.at] { ms as u64 * 1000 } else { 10_000 };
        }
        Ok(())
    }

    /// Dà o toglie corrente a ciò che serve a `w`; per ultimo il suono.
    fn light(&self, bus: &Links, io: &Io, w: &Way, on: bool) -> Result<(), Miss> {
        let put = |r, v| bus.put(io, self.at(), r, v);
        let hush = |v| (1..3).try_for_each(|ch| put(ctl(w.func, w.volume, 1, ch), v));
        if !on {
            hush(1)?;
            return w.power.iter().try_for_each(|p| put(ctl(w.func, *p, 1, 0), 3));
        }
        w.clocks.iter().try_for_each(|c| put(ctl(w.func, *c, 0x10, 0), HZ_48000))?;
        for p in w.power {
            put(ctl(w.func, *p, 1, 0), 0)?;
            let end = io.dsp.now_us() + 50_000;
            while self.model.is_some_and(|m| m.tells) && bus.get(io, self.at(), ctl(w.func, *p, 0x10, 0)).or_else(calm)? != 0 && io.dsp.now_us() < end {
                crate::sof::rest(io.dsp, 500);
            }
        }
        for ch in 1..3 {
            if let Some(b) = w.boost {
                bus.put16(io, self.at(), ctl(w.func, b, 0xB, ch), 20 << 8)?;
            }
            if self.model.is_some_and(|m| !m.amp) {
                bus.put16(io, self.at(), ctl(w.func, w.volume, 2, ch), 0)?; // 0 dB
            }
        }
        hush(0)
    }
}

/// Un chip che non risponde si salta; un controller fermo no.
fn calm<T: Default>(e: Miss) -> Result<T, Miss> {
    if e == Miss::No { Ok(T::default()) } else { Err(e) }
}

/// Una porta per il motore: un verso di un chip, o tutti gli amplificatori insieme.
pub struct Out {
    pub kind: Kind,
    pub input: bool,
    pub plugged: bool,
    /// Il microfono nel coperchio: niente lo pulisce.
    pub raw: bool,
    pub open: bool,
    way: &'static Way,
    /// Il flusso del controller HDA che la serve.
    tag: u32,
    /// I collegamenti da cui passa, e la porta del controller su ognuno.
    pub parts: Vec<(usize, u8)>,
    chips: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Off,
    /// Bus da accendere; poi si aspettano i chip, da quando e fino a quando; poi l'avvio di ognuno.
    Cold,
    Calling(u64, u64),
    Tuning,
    Ready,
}

/// I chip sul bus.
pub struct Codecs {
    bus: Links,
    chips: Vec<Chip>,
    pub outs: Vec<Out>,
    stage: Stage,
    dell: bool,
    /// I microfoni del coperchio li ha il DSP.
    mics: bool,
    /// Prossimo sguardo alla presa, e che cosa ha detto l'ultimo.
    look: u64,
    felt: u8,
    /// Quante volte si è ricominciato perché un chip si era perso.
    again: u8,
}

impl Codecs {
    pub fn new(gen: Gen, list: Option<usize>, lines: &[Line], dell: bool, mics: bool) -> Codecs {
        Codecs { bus: Links::new(gen, list, lines), chips: vec![], outs: vec![], stage: Stage::Off, dell, mics, look: 0, felt: 0, again: 0 }
    }

    /// Il DSP è pronto: si può accendere il bus, se ci sono collegamenti.
    pub fn start(&mut self) {
        (self.bus.lit, self.again) = (false, 0);
        self.restart();
    }

    fn restart(&mut self) {
        self.stage = if self.bus.len() == 0 { Stage::Off } else { Stage::Cold };
        self.unplug();
    }

    pub fn stop(&mut self) {
        self.stage = Stage::Off;
        self.unplug();
    }

    pub fn ready(&self) -> bool {
        self.stage == Stage::Ready
    }

    fn unplug(&mut self) {
        self.outs.iter_mut().for_each(|o| o.plugged = false);
    }

    /// I chip trovati, per il registro del sistema: collegamento, produttore, modello, versione, e se si sa farli suonare.
    pub fn found(&self) -> impl Iterator<Item = String> + '_ {
        self.chips.iter().map(|c| {
            let [_, a, b, p, q, _] = c.id;
            let (tag, what) = if c.model.is_some() { ("audio", "") } else { ("avviso", ": manca il driver") };
            format!("[{tag}] SoundWire {}: chip {a:02x}{b:02x}:{p:02x}{q:02x}, versione {:x}{what}", self.bus.number(c.link), c.version & 0xFFFF)
        })
    }

    /// Il numero di una parte di un'uscita per il DSP, e il collegamento.
    pub fn gate(&self, (k, pdi): (usize, u8)) -> (u32, u8) {
        (self.bus.gate(k, pdi), self.bus.number(k))
    }

    /// Un pezzo di lavoro, mezzo millesimo di secondo al più. Vero: le porte sono cambiate.
    pub fn poll(&mut self, io: &Io) -> bool {
        match self.work(io) {
            Ok(news) => news,
            // Il controller tace: senza bus non c'è niente.
            Err(_) => {
                self.stop();
                true
            }
        }
    }

    fn work(&mut self, io: &Io) -> Result<bool, Miss> {
        let now = io.dsp.now_us();
        match self.stage {
            Stage::Off => {}
            Stage::Cold => {
                self.chips.iter_mut().for_each(|c| (c.n, c.at, c.since, c.due) = (0, 0, 0, 0));
                if !self.bus.start(io) {
                    return Err(Miss::Dead);
                }
                let now = io.dsp.now_us();
                self.stage = Stage::Calling(now + 100_000, now + 600_000);
            }
            Stage::Calling(from, _) if now < from => {}
            Stage::Calling(from, to) => {
                let mut late = false;
                for k in 0..self.bus.len() {
                    late |= self.bus.knock(io, k) && self.call(io, k)?;
                }
                if late {
                    self.stage = Stage::Calling(from, to.max(now + 200_000));
                } else if now > to {
                    self.stage = Stage::Tuning;
                }
            }
            Stage::Tuning => {
                for _ in 0..2 {
                    match self.chips.iter_mut().find(|c| !c.ready()) {
                        Some(c) => c.step(&self.bus, io)?,
                        None => return self.settle(io).map(|_| true),
                    }
                }
            }
            Stage::Ready if now > self.look => {
                self.look = now + 250_000;
                // Un chip che ha perso il passo si ripresenta senza numero: si ricomincia, e chi suonava riprende.
                if self.again < 3 && (0..self.bus.len()).any(|k| self.bus.knock(io, k)) {
                    self.again += 1;
                    self.restart();
                    return Ok(true);
                }
                return self.jack(io);
            }
            Stage::Ready => {}
        }
        Ok(false)
    }

    /// Dà un numero a uno dei chip che aspettano. Falso: non c'era nessuno.
    fn call(&mut self, io: &Io, k: usize) -> Result<bool, Miss> {
        let id = match self.bus.who(io, k) {
            Ok(id) => id,
            Err(e) => return calm(e),
        };
        let same = |c: &Chip| c.link == k;
        let i = self.chips.iter().position(|c| same(c) && c.id == id).unwrap_or_else(|| {
            self.chips.push(Chip::new(k, id, self.dell));
            self.chips.len() - 1
        });
        // Sul bus ci stanno undici chip.
        let n = self.chips[..=i].iter().filter(|c| same(c)).count() as u8;
        if n > 11 {
            return Ok(false);
        }
        self.bus.name(io, k, n, id[5]).or_else(calm)?;
        self.chips[i].n = n;
        Ok(true)
    }

    /// Tutti avviati: le porte (la prima volta), e ciò che era aperto riprende.
    fn settle(&mut self, io: &Io) -> Result<(), Miss> {
        self.stage = Stage::Ready;
        self.look = 0;
        if self.outs.is_empty() {
            self.lay(io);
        }
        for k in 0..self.outs.len() {
            let o = &self.outs[k];
            self.outs[k].plugged = o.kind == Kind::Speaker || o.raw;
            self.outs[k].plugged &= self.outs[k].chips.iter().all(|c| self.chips[*c].n != 0);
            if self.outs[k].open {
                self.bind(io, k, self.outs[k].tag);
                self.light(io, k, true).and_then(|_| self.turn(io, k, true)).or_else(calm)?;
            }
        }
        Ok(())
    }

    /// Le porte, dai chip che ci sono.
    fn lay(&mut self, io: &Io) {
        let mut used: Vec<Vec<u8>> = vec![vec![]; self.bus.len()];
        let mut port = |k: usize, input: bool| {
            let p = self.bus.port(io, k, input, &used[k])?;
            used[k].push(p);
            Some((k, p))
        };
        // Gli amplificatori in ordine: il primo è quello di sinistra. Se ci sono suonano loro, non il chip delle cuffie.
        let mut amps: Vec<usize> = (0..self.chips.len()).filter(|c| self.chips[*c].model.is_some_and(|m| m.amp)).collect();
        amps.sort_by_key(|c| (self.chips[*c].link, self.chips[*c].id[0] & 0xF));
        if let Some(m) = amps.first().and_then(|c| self.chips[*c].model) {
            amps.retain(|c| self.chips[*c].model.is_some_and(|x| core::ptr::eq(x, m)));
            let mut links: Vec<usize> = amps.iter().map(|c| self.chips[*c].link).collect();
            links.dedup();
            if let Some(parts) = links.into_iter().map(|k| port(k, false)).collect() {
                self.outs.push(Out { kind: Kind::Speaker, input: false, plugged: false, raw: false, open: false, tag: 0, way: &m.ways[0], parts, chips: amps.clone() });
            }
        }
        for (i, c) in self.chips.iter().enumerate().filter(|c| !amps.contains(&c.0)) {
            for w in c.model.iter().filter(|m| !m.amp).flat_map(|m| m.ways) {
                let raw = w.kind == Kind::Mic && w.func == 2;
                if c.version & w.only.0 != w.only.1 || w.kind == Kind::Speaker && !amps.is_empty() || raw && self.mics {
                    continue;
                }
                if let Some(p) = port(c.link, w.input) {
                    self.outs.push(Out { kind: w.kind, input: w.input, plugged: false, raw, open: false, tag: 0, way: w, parts: vec![p], chips: vec![i] });
                }
            }
        }
    }

    /// Che cosa c'è nella presa: vale quando due letture di fila dicono lo stesso.
    fn jack(&mut self, io: &Io) -> Result<bool, Miss> {
        let of = |o: &&Out| o.way.func == 1;
        let Some(c) = self.outs.iter().find(of).map(|o| &self.chips[o.chips[0]]).filter(|c| c.n != 0) else { return Ok(false) };
        let felt = self.bus.get(io, c.at(), FELT).or_else(calm)?;
        if core::mem::replace(&mut self.felt, felt) != felt {
            return Ok(false);
        }
        let (at, mut news) = (c.at(), false);
        for o in self.outs.iter_mut().filter(|o| o.way.func == 1) {
            let on = felt == 5 || felt == 3 && !o.input;
            news |= core::mem::replace(&mut o.plugged, on) != on;
        }
        if news && felt != 0 {
            self.bus.put(io, at, TAKEN, felt).or_else(calm)?;
        }
        Ok(news)
    }

    /// Prepara la porta `k` per il DSP: ogni parte al flusso `tag` (zero: sciolta).
    pub fn bind(&mut self, io: &Io, k: usize, tag: u32) {
        self.outs[k].tag = tag;
        if self.stage != Stage::Ready {
            return;
        }
        let o = &self.outs[k];
        o.parts.iter().for_each(|&(l, p)| self.bus.bind(io, l, p, o.input, tag));
    }

    /// Accende o spegne ciò che la porta `k` ha dentro i chip. Con più amplificatori dice a ognuno il suo canale.
    pub fn light(&self, io: &Io, k: usize, on: bool) -> Result<(), Miss> {
        let o = &self.outs[k];
        for (i, c) in o.chips.iter().map(|c| &self.chips[*c]).enumerate() {
            if on && c.model.is_some_and(|m| m.amp) {
                let what = if o.chips.len() == 1 { 9 } else { [1, 5][i % 2] };
                self.bus.put(io, c.at(), ctl(4, 2, 0x10, 0), what)?;
            }
            c.light(&self.bus, io, o.way, on)?;
        }
        Ok(())
    }

    /// La porta `k` non serve più: muta, spenta, via dal bus. Se il bus è fermo basta non riprenderla quando torna.
    pub fn hush(&mut self, io: &Io, k: usize) {
        if self.stage == Stage::Ready {
            let _ = self.light(io, k, false);
            let _ = self.turn(io, k, false);
        }
        self.outs[k].open = false;
    }

    /// Fa passare (o ferma) il suono della porta `k` sul bus.
    pub fn turn(&mut self, io: &Io, k: usize, on: bool) -> Result<(), Miss> {
        self.outs[k].open = on;
        let lanes: Vec<Lane> = self.outs.iter().flat_map(|o| {
            o.parts.iter().map(|&(link, pdi)| {
                let ends = o.chips.iter().map(|c| &self.chips[*c]).filter(|c| c.link == link).map(|c| (c.n, o.way.dp)).collect();
                Lane { link, pdi, input: o.input, on: o.open, ends }
            })
        }).collect();
        let on = self.outs[k].parts.iter().fold(0, |m, p| m | 1 << p.0);
        self.bus.turn(io, on, &lanes).inspect_err(|_| self.outs[k].open = false)
    }
}
