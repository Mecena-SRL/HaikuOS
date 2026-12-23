//! Microcodice: trova l'aggiornamento della CPU nei file dei produttori (docs/microcode.md).
//!
//! Formati pubblici: Intel SDM vol. 3 §10.11 e contenitori AMD di linux-firmware. Il contenuto è cifrato e
//! firmato dal produttore: è la CPU a verificarlo e a rifiutarlo se non va. Qui si controlla solo che sia
//! quello giusto, intero e più nuovo.

/// Aggiornamento scelto: i byte da dare alla CPU (con l'intestazione) e la sua revisione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update<'a> {
    pub data: &'a [u8],
    pub rev: u32,
}

fn u32at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

/// La somma di tutte le parole da 32 bit fa zero (regola Intel).
fn sums_to_zero(d: &[u8]) -> bool {
    d.len() % 4 == 0 && d.chunks_exact(4).fold(0u32, |s, w| s.wrapping_add(u32::from_le_bytes([w[0], w[1], w[2], w[3]]))) == 0
}

/// Il più nuovo tra due candidati.
fn best<'a>(a: Option<Update<'a>>, b: Option<Update<'a>>) -> Option<Update<'a>> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.rev > x.rev { y } else { x }),
        (x, y) => x.or(y),
    }
}

/// Intel: `file` è una fila di aggiornamenti; `sig` è la foglia 1 (eax), `platform` il numero 0..7 dai bit
/// 50-52 dell'MSR 0x17, `rev` la revisione caricata ora. Un aggiornamento rovinato ferma la lettura del file.
pub fn intel(file: &[u8], sig: u32, platform: u32, rev: u32) -> Option<Update<'_>> {
    let mut found = None;
    let mut rest = file;
    while let Some(u) = intel_next(rest) {
        let (d, tail) = rest.split_at(u);
        rest = tail;
        let new = u32at(d, 4)?;
        // Le revisioni sono con segno: quelle negative sono di prova, non si danno mai.
        if (new as i32) > (rev as i32) && intel_fits(d, sig, 1 << (platform & 7)) && sums_to_zero(d) {
            found = best(found, Some(Update { data: d, rev: new }));
        }
    }
    found
}

/// Byte del primo aggiornamento di `d`, se l'intestazione torna.
fn intel_next(d: &[u8]) -> Option<usize> {
    let (data, total) = match (u32at(d, 28)? as usize, u32at(d, 32)? as usize) {
        (0, _) => (2000, 2048),
        s => s,
    };
    let ok = u32at(d, 0)? == 1 && u32at(d, 20)? == 1 && data % 4 == 0 && total % 1024 == 0 && total <= d.len() && data.checked_add(48)? <= total;
    ok.then_some(total)
}

/// La firma principale o una della tabella estesa (dopo i dati: numero, somma, 3 parole vuote, poi
/// firma, piattaforme e somma per ciascuna).
fn intel_fits(d: &[u8], sig: u32, pf: u32) -> bool {
    let hit = |s: usize, m: usize| u32at(d, s) == Some(sig) && u32at(d, m).is_some_and(|m| m & pf != 0);
    if hit(12, 24) {
        return true;
    }
    let ext = 48 + match u32at(d, 28) {
        Some(0) | None => return false,
        Some(n) => n as usize,
    };
    let n = u32at(d, ext).unwrap_or(0) as usize;
    n <= 64 && (0..n).any(|i| hit(ext + 20 + i * 12, ext + 24 + i * 12))
}

/// AMD: revisione minima già presente perché la CPU accetti un aggiornamento (README di linux-firmware,
/// bollettino AMD-SB-7033). Chi ha il BIOS vecchio riceve l'ultimo firmato come prima.
const AMD_BASE: [(u32, u32); 14] = [
    (0x0a00_11e1, 0x0a00_11d9),
    (0x0a00_124e, 0x0a00_1242),
    (0x0a10_115b, 0x0a10_1153),
    (0x0a10_125b, 0x0a10_124e),
    (0x0aa0_021f, 0x0aa0_0218),
    (0x0b00_217b, 0x0b00_2140),
    (0x0b00_8121, 0x0b00_8112),
    (0x0b10_1068, 0x0b10_1040),
    (0x0b20_4037, 0x0b20_4032),
    (0x0b40_4035, 0x0b40_4032),
    (0x0b40_4108, 0x0b40_4102),
    (0x0b60_0037, 0x0b60_0032),
    (0x0b60_8038, 0x0b60_8032),
    (0x0b70_0037, 0x0b70_0032),
];

/// AMD: `file` è un contenitore (o più, in fila); `sig` è la foglia 1 (eax), `rev` la revisione caricata ora.
pub fn amd(file: &[u8], sig: u32, rev: u32) -> Option<Update<'_>> {
    let mut found = None;
    let mut o = 0;
    while u32at(file, o) == Some(0x0041_4d44) && u32at(file, o + 4) == Some(0) {
        // Tabella delle equivalenze: voci da 16 byte (firma, due parole, numero dell'aggiornamento).
        let table = file.get(o + 12..(o + 12).checked_add(u32at(file, o + 8)? as usize)?)?;
        o += 12 + table.len();
        let id = table.chunks_exact(16).find(|e| u32at(e, 0) == Some(sig)).map(|e| u16::from_le_bytes([e[12], e[13]]));
        while u32at(file, o) == Some(1) {
            let d = file.get(o + 8..(o + 8).checked_add(u32at(file, o + 4)? as usize)?)?;
            o += 8 + d.len();
            // Intestazione: revisione @4, chipset @16 e @20 (zero = tutti), numero @24.
            let (new, nb, sb, of) = (u32at(d, 4)?, u32at(d, 16)?, u32at(d, 20)?, u32at(d, 24)? as u16);
            let base = AMD_BASE.iter().find(|b| b.0 == new).map_or(0, |b| b.1);
            if Some(of) == id && nb == 0 && sb == 0 && new > rev && rev >= base {
                found = best(found, Some(Update { data: d, rev: new }));
            }
        }
    }
    found
}

/// File regolari di un archivio ustar (nome senza "./", contenuto).
pub fn files(tar: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut o = 0usize;
    core::iter::from_fn(move || loop {
        let h = tar.get(o..o.checked_add(512)?)?;
        if h[0] == 0 {
            return None;
        }
        let name = &h[..h[..100].iter().position(|&c| c == 0).unwrap_or(100)];
        let size = h[124..136].iter().filter(|c| (b'0'..=b'7').contains(c)).fold(0usize, |n, &c| n.saturating_mul(8).saturating_add((c - b'0') as usize));
        let data = tar.get(o + 512..(o + 512).checked_add(size)?)?;
        o = o + 512 + size.checked_next_multiple_of(512)?;
        if matches!(h[156], b'0' | 0) {
            return Some((name.strip_prefix(b"./").unwrap_or(name), data));
        }
    })
}

/// L'aggiornamento per questa CPU nell'archivio (`microcode/intel/…`, `microcode/amd/…`), se ce n'è uno più
/// nuovo di `rev`. `vendor`: la foglia 0 di CPUID ("GenuineIntel", "AuthenticAMD").
pub fn pick<'a>(tar: &'a [u8], vendor: &[u8; 12], sig: u32, platform: u32, rev: u32) -> Option<Update<'a>> {
    let mut found = None;
    for (name, d) in files(tar) {
        let one = match vendor {
            b"GenuineIntel" if name.starts_with(b"microcode/intel/") => intel(d, sig, platform, rev),
            b"AuthenticAMD" if name.starts_with(b"microcode/amd/") => amd(d, sig, rev),
            _ => None,
        };
        found = best(found, one);
    }
    found
}
