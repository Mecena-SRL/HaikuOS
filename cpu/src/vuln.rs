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

/// Ciò che CPUID e gli MSR dicono sulle difese da Spectre v2 (0 dove la foglia manca).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Defences {
    /// Foglia 7, EDX; foglia 7 sotto-foglia 2, EDX.
    pub edx7: u32,
    pub edx7_2: u32,
    /// Foglia 0x8000_0008, EBX; foglia 0x8000_0021, EAX (AMD).
    pub ebx8: u32,
    pub eax21: u32,
    pub caps: u64,
}

/// Come difendersi da Spectre v2 su questa CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spectre {
    /// La CPU protegge da sé i salti indiretti del kernel: niente retpoline.
    pub direct: bool,
    /// Valore di `IA32_SPEC_CTRL`, da scrivere una volta per core; `None` se il registro manca.
    pub spec_ctrl: Option<u64>,
    /// AMD: IBRS automatico, bit 21 di EFER.
    pub auto_ibrs: bool,
    /// C'è la barriera che fa dimenticare i salti imparati (`IA32_PRED_CMD`, bit 0).
    pub ibpb: bool,
}

pub const SPEC_CTRL_MSR: u32 = 0x48;
pub const PRED_CMD_MSR: u32 = 0x49;

/// Si accende solo ciò che la CPU dichiara: scrivere un bit che non c'è darebbe un errore. Nel dubbio si
/// tengono i retpoline, che funzionano ovunque.
pub fn spectre(d: Defences) -> Spectre {
    let bit = |v: u32, n: u32| v >> n & 1 != 0;
    let intel = bit(d.edx7, 26); // IBRS e IBPB
    let auto_ibrs = bit(d.eax21, 8);
    let eibrs = intel && d.caps & 1 << 1 != 0;
    // Con il solo eIBRS un'app può ancora sviare il kernel con la storia dei salti (BHI).
    let (bhi_no, bhi_ctrl) = (d.caps & 1 << 20 != 0, bit(d.edx7_2, 4));
    let direct = auto_ibrs || eibrs && (bhi_no || bhi_ctrl);
    let stibp = bit(d.edx7, 27) || bit(d.ebx8, 15);
    let has = intel || stibp || bit(d.ebx8, 14);
    let mut v = 0;
    v |= (eibrs as u64) | (stibp as u64) << 1;
    v |= ((eibrs && bhi_ctrl) as u64) << 10;
    // Coi retpoline: i `ret` non devono ripiegare sulla tabella dei salti indiretti.
    v |= ((!direct && intel && bit(d.edx7_2, 2)) as u64) << 6;
    Spectre { direct, spec_ctrl: has.then_some(v), auto_ibrs, ibpb: intel || bit(d.ebx8, 12) }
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

    #[test]
    fn difese_da_spectre() {
        let none = Defences::default();
        // Niente microcodice: solo retpoline, nessun registro toccato.
        assert_eq!(spectre(none), Spectre { direct: false, spec_ctrl: None, auto_ibrs: false, ibpb: false });
        // Skylake col microcodice: IBPB e STIBP, retpoline.
        let sky = Defences { edx7: 3 << 26, ..none };
        assert_eq!(spectre(sky), Spectre { direct: false, spec_ctrl: Some(2), auto_ibrs: false, ibpb: true });
        // eIBRS senza difesa da BHI: restano i retpoline, e i `ret` si tengono a bada se si può.
        let ice = Defences { edx7: 3 << 26, caps: 2, ..none };
        assert_eq!(spectre(ice).spec_ctrl, Some(3));
        assert!(!spectre(ice).direct);
        assert_eq!(spectre(Defences { edx7_2: 1 << 2, ..ice }).spec_ctrl, Some(3 | 1 << 6));
        // Alder Lake: BHI_DIS_S. Più nuovi: BHI_NO.
        let adl = spectre(Defences { edx7_2: 1 << 2 | 1 << 4, ..ice });
        assert_eq!((adl.direct, adl.spec_ctrl), (true, Some(3 | 1 << 10)));
        assert!(spectre(Defences { caps: 2 | 1 << 20, ..ice }).direct);
        // Zen 2: IBPB, IBRS, STIBP. Zen 4: anche IBRS automatico. Zen 1: solo IBPB, senza registro.
        let zen2 = Defences { ebx8: 1 << 12 | 1 << 14 | 1 << 15, ..none };
        assert_eq!(spectre(zen2), Spectre { direct: false, spec_ctrl: Some(2), auto_ibrs: false, ibpb: true });
        let zen4 = spectre(Defences { eax21: 1 << 8, ..zen2 });
        assert!(zen4.direct && zen4.auto_ibrs);
        assert_eq!(spectre(Defences { ebx8: 1 << 12, ..none }), Spectre { direct: false, spec_ctrl: None, auto_ibrs: false, ibpb: true });
    }
}
