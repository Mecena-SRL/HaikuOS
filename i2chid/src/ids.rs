//! Controller I2C conosciuti: orologio e tempi per ID PCI (blocco LPSS di Intel) e per nome ACPI.
//! Fatti da `drivers/mfd/intel-lpss-pci.c`, `intel-lpss-acpi.c`, `drivers/acpi/acpi_apd.c` e
//! `drivers/acpi/x86/lpss.c` di Linux 7.4.

use crate::dw::Clock;

const fn clock(khz: u32, hold_ns: u32, sda_fall: u32, scl_fall: u32) -> Clock {
    Clock { khz, hold_ns, sda_fall, scl_fall, hz: 0, counts: None }
}

/// Skylake, Kaby Lake, Tiger Lake; Cannon Lake e Comet Lake (stessi tempi, altro orologio).
const SPT: Clock = clock(120_000, 230, 0, 0);
const CNL: Clock = clock(216_000, 230, 0, 0);
/// Ice Lake, Alder Lake, Raptor Lake, Meteor Lake, Broxton.
const BXT: Clock = clock(133_000, 42, 171, 208);
const APL: Clock = clock(133_000, 207, 171, 208);
const GLK: Clock = clock(133_000, 313, 171, 290);
/// Elkhart Lake, Lunar Lake, Panther Lake.
const EHL: Clock = clock(100_000, 42, 171, 208);

const PCI: &[(&Clock, &[u16])] = &[
    (&SPT, &[
        0x9D60, 0x9D61, 0x9D62, 0x9D63, 0x9D64, 0x9D65, 0xA0C5, 0xA0C6, 0xA0D8, 0xA0D9, 0xA0E8, 0xA0E9, 0xA0EA,
        0xA0EB, 0xA160, 0xA161, 0xA162, 0xA2E0, 0xA2E1, 0xA2E2, 0xA2E3, 0xA3E0, 0xA3E1, 0xA3E2, 0xA3E3,
    ]),
    (&CNL, &[
        0x02C5, 0x02C6, 0x02E8, 0x02E9, 0x02EA, 0x02EB, 0x06E8, 0x06E9, 0x06EA, 0x06EB, 0x9DC5, 0x9DC6, 0x9DE8,
        0x9DE9, 0x9DEA, 0x9DEB, 0xA368, 0xA369, 0xA36A, 0xA36B,
    ]),
    (&BXT, &[
        0x0AAC, 0x0AAE, 0x0AB0, 0x0AB2, 0x0AB4, 0x0AB6, 0x0AB8, 0x0ABA, 0x1AAC, 0x1AAE, 0x1AB0, 0x1AB2, 0x1AB4,
        0x1AB6, 0x1AB8, 0x1ABA, 0x34C5, 0x34C6, 0x34E8, 0x34E9, 0x34EA, 0x34EB, 0x43AD, 0x43AE, 0x43D8, 0x43E8,
        0x43E9, 0x43EA, 0x43EB, 0x4DC5, 0x4DC6, 0x4DE8, 0x4DE9, 0x4DEA, 0x4DEB, 0x51C5, 0x51C6, 0x51D8, 0x51D9,
        0x51E8, 0x51E9, 0x51EA, 0x51EB, 0x54C5, 0x54C6, 0x54E8, 0x54E9, 0x54EA, 0x54EB, 0x7750, 0x7751, 0x7778,
        0x7779, 0x777A, 0x777B, 0x7A4C, 0x7A4D, 0x7A4E, 0x7A4F, 0x7A7C, 0x7A7D, 0x7ACC, 0x7ACD, 0x7ACE, 0x7ACF,
        0x7AFC, 0x7AFD, 0x7E50, 0x7E51, 0x7E78, 0x7E79, 0x7E7A, 0x7E7B, 0x7F4C, 0x7F4D, 0x7F4E, 0x7F4F, 0x7F7A,
        0x7F7B, 0x98C5, 0x98C6, 0x98E8, 0x98E9, 0x98EA, 0x98EB,
    ]),
    (&APL, &[
        0x5AAC, 0x5AAE, 0x5AB0, 0x5AB2, 0x5AB4, 0x5AB6, 0x5AB8, 0x5ABA,
    ]),
    (&GLK, &[
        0x31AC, 0x31AE, 0x31B0, 0x31B2, 0x31B4, 0x31B6, 0x31B8, 0x31BA,
    ]),
    (&EHL, &[
        0x4B44, 0x4B45, 0x4B4B, 0x4B4C, 0x4B78, 0x4B79, 0x4B7A, 0x4B7B, 0x4D50, 0x4D51, 0x4D78, 0x4D79, 0x4D7A,
        0x4D7B, 0x6E4C, 0x6E4D, 0x6E4E, 0x6E4F, 0x6E7A, 0x6E7B, 0xA850, 0xA851, 0xA878, 0xA879, 0xA87A, 0xA87B,
        0xD350, 0xD351, 0xD378, 0xD379, 0xD37A, 0xD37B, 0xE350, 0xE351, 0xE378, 0xE379, 0xE37A, 0xE37B, 0xE450,
        0xE451, 0xE478, 0xE479, 0xE47A, 0xE47B,
    ]),
];

/// Controller I2C Intel con questo ID PCI (venditore 0x8086).
pub fn intel(device: u16) -> Option<Clock> {
    PCI.iter().find(|(_, ids)| ids.contains(&device)).map(|(c, _)| **c)
}

/// Controller dichiarato in ACPI coi registri nel suo `_CRS`: tempi, e se ha i registri privati LPSS
/// (reset) dentro la stessa finestra.
///
/// Fuori apposta: `AMDI0019` (bus condiviso col processore di sicurezza, vuole un arbitro) e
/// `80860F41`/`808622C1` (Bay Trail e Cherry Trail, semaforo col controllo dell'alimentazione).
pub fn acpi(hid: &str) -> Option<(Clock, bool)> {
    Some(match hid {
        "AMDI0010" | "HYGO0010" => (clock(150_000, 0, 0, 0), false),
        "AMD0010" => (clock(133_000, 0, 0, 0), false),
        // Haswell e Broadwell in modo ACPI: il firmware li lascia fuori dal reset.
        "INT33C2" | "INT33C3" | "INT3432" | "INT3433" => (clock(100_000, 0, 0, 0), false),
        "INT3442" | "INT3443" | "INT3444" | "INT3445" | "INT3446" | "INT3447" => (SPT, true),
        "INT34B2" | "INT34B3" | "INT34B4" | "INT34B5" | "INT34B6" | "INT34B7" => (CNL, true),
        "80860AAC" => (BXT, true),
        "80865AAC" => (APL, true),
        _ => return None,
    })
}
