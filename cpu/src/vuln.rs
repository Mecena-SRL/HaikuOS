//! Difetti delle CPU x86 che il kernel deve coprire. Regola di Linux (`cpu/common.c`): è sicuro solo
//! chi è noto come sicuro, tutti gli altri si considerano vulnerabili.

/// Foglia 7 di CPUID, EDX bit 29: c'è il registro `IA32_ARCH_CAPABILITIES`.
pub const HAS_ARCH_CAPS: u32 = 1 << 29;
/// Foglia 7 di CPUID, EDX bit 10: `verw` svuota i buffer interni (microcodice aggiornato).
pub const MD_CLEAR: u32 = 1 << 10;
/// `IA32_ARCH_CAPABILITIES`: numero dell'MSR, e i bit "non vulnerabile" a Meltdown e a MDS.
pub const ARCH_CAPS_MSR: u32 = 0x10A;
const RDCL_NO: u64 = 1;
const MDS_NO: u64 = 1 << 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vuln {
    /// Un'app può leggere ciò che è mappato, anche se vietato: il kernel esce dalle sue tabelle.
    pub meltdown: bool,
    /// Un'app può leggere resti nei buffer interni: si svuotano prima di tornarle il core.
    pub mds: bool,
    /// Vulnerabile a MDS e senza il microcodice che rende utile `verw`.
    pub old_microcode: bool,
}

/// `vendor`: foglia 0 di CPUID; `edx7`: EDX della foglia 7 (0 se manca); `caps`:
/// `IA32_ARCH_CAPABILITIES` (0 se manca).
pub fn x86(vendor: &[u8; 12], edx7: u32, caps: u64) -> Vuln {
    let amd = matches!(vendor, b"AuthenticAMD" | b"HygonGenuine");
    let meltdown = !amd && caps & RDCL_NO == 0;
    let mds = vendor == b"GenuineIntel" && caps & MDS_NO == 0;
    Vuln { meltdown, mds, old_microcode: mds && edx7 & MD_CLEAR == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chi_e_vulnerabile() {
        let v = |vendor, edx7, caps| {
            let v = x86(vendor, edx7, caps);
            (v.meltdown, v.mds, v.old_microcode)
        };
        assert_eq!(v(b"AuthenticAMD", 0, 0), (false, false, false));
        assert_eq!(v(b"HygonGenuine", 0, 0), (false, false, false));
        // Haswell col microcodice vecchio e con quello nuovo.
        assert_eq!(v(b"GenuineIntel", 0, 0), (true, true, true));
        assert_eq!(v(b"GenuineIntel", MD_CLEAR, 0), (true, true, false));
        // Whiskey Lake: Meltdown risolto, MDS no. Ice Lake: tutti e due risolti.
        assert_eq!(v(b"GenuineIntel", MD_CLEAR | HAS_ARCH_CAPS, RDCL_NO), (false, true, false));
        assert_eq!(v(b"GenuineIntel", MD_CLEAR | HAS_ARCH_CAPS, RDCL_NO | MDS_NO), (false, false, false));
        // Produttore sconosciuto: si considera vulnerabile.
        assert_eq!(v(b"CentaurHauls", 0, 0), (true, false, false));
    }
}
