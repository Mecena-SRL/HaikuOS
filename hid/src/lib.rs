//! Parser del report descriptor USB HID (docs/kernel-study.md, riga 10). Nessun I/O, nessuna allocazione.
//! Produce l'elenco dei campi: in quale bit del report sta ogni dato e a quale usage corrisponde.
#![cfg_attr(not(test), no_std)]

/// Un campo del report: `size` bit, `count` volte, a partire dal bit `bit` (dall'inizio del report).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub report_id: u8,
    pub bit: u32,
    pub size: u32,
    pub count: u32,
    pub usage_page: u16,
    /// Primo usage dei campi (0 se assente).
    pub usage: u16,
    /// Gli usage dichiarati uno per uno, al massimo 8: il valore `k` ha quello in posizione `k`. Più di
    /// uno solo per gli elenchi e i pulsanti in fila: gli altri campi si dividono.
    pub usages: [u16; 8],
    pub nusages: u8,
    pub logical_min: i32,
    pub logical_max: i32,
    /// Misura fisica dell'intervallo logico in micrometri (0 se il descrittore non dà una lunghezza).
    pub um: u32,
    /// Applicazione che contiene il campo: pagina << 16 | usage della collezione di primo livello.
    pub app: u32,
    /// Input (true) o output/feature (false).
    pub input: bool,
    /// Feature (true): si legge con GET_REPORT di tipo feature.
    pub feature: bool,
    /// Costante/padding (true) o dato (false).
    pub constant: bool,
    /// Variabile (true): un valore per usage. Array (false): indice di usage.
    pub variable: bool,
    /// Spostamento (true, come un mouse) o posizione (false, come un tocco).
    pub relative: bool,
}

impl Field {
    /// Usage del valore `k` del campo; se ne sono dichiarati meno, l'ultimo vale per gli altri (HID
    /// 1.11, 6.2.2.8). 0 se non ne ha.
    pub fn usage_at(&self, k: u32) -> u16 {
        match self.nusages {
            0 => 0,
            n => self.usages[(k as usize).min(n as usize - 1)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Descrittore troncato o item con lunghezza non valida.
    Truncated,
    /// Lo spazio `out` è pieno.
    Full,
    /// Pop senza push, o End Collection senza Collection.
    Stack,
}

#[derive(Clone, Copy, Default)]
struct State {
    usage_page: u16,
    logical_min: i32,
    logical_max: i32,
    /// Lo stesso byte letto senza segno: vale quando il minimo non è negativo.
    logical_max_u: u32,
    physical: (i32, i32),
    unit: u32,
    exp: i32,
    size: u32,
    count: u32,
    report_id: u8,
}

impl State {
    fn max(&self) -> i32 {
        if self.logical_min >= 0 && self.logical_max < 0 && self.logical_max_u <= i32::MAX as u32 {
            return self.logical_max_u as i32;
        }
        self.logical_max
    }

    /// Lunghezza fisica in micrometri: centimetri (0x11) o pollici (0x13), per 10^esponente.
    /// Senza intervallo fisico vale quello logico (HID 1.11, 6.2.2.7).
    fn um(&self) -> u32 {
        let mut v = match self.unit {
            0x11 => 10_000i64,
            0x13 => 25_400,
            _ => return 0,
        };
        let (a, b) = if self.physical == (0, 0) { (self.logical_min, self.max()) } else { self.physical };
        v *= (b as i64 - a as i64).max(0);
        for _ in 0..self.exp.unsigned_abs() {
            v = if self.exp < 0 { v / 10 } else { v.saturating_mul(10) };
        }
        v.min(u32::MAX as i64) as u32
    }
}

/// Intervalli di usage di un campo, estremi compresi: pagina << 16 | usage.
pub type Usages<'a> = &'a [(u32, u32)];

/// Intervalli tenuti per campo: chi ne elenca di più (raro) perde gli ultimi.
const RANGES: usize = 48;

/// Analizza il descrittore e scrive i campi di input/output/feature in `out`.
/// Ritorna quanti campi sono stati scritti.
pub fn parse(desc: &[u8], out: &mut [Field]) -> Result<usize, Error> {
    let mut n = 0;
    walk(desc, |f, _, _, _| {
        // Più usage in un campo variabile: un campo per usage, l'ultimo vale per il resto.
        // I pulsanti in fila restano insieme.
        let listed = &f.usages[..f.nusages as usize];
        let row = f.usage_page == 0x09 && listed.windows(2).all(|w| w[1] == w[0].wrapping_add(1));
        let parts = if f.variable && !row { (listed.len() as u32).min(f.count).max(1) } else { 1 };
        for k in 0..parts {
            let mut one = f;
            if parts > 1 {
                one.bit += k * f.size;
                one.count = if k + 1 == parts { f.count - k } else { 1 };
                one.usage = f.usages[k as usize];
                (one.usages, one.nusages) = ([one.usage, 0, 0, 0, 0, 0, 0, 0], 1);
            }
            *out.get_mut(n).ok_or(Error::Full)? = one;
            n += 1;
        }
        Ok(())
    })?;
    Ok(n)
}

/// Come `parse`, ma di ogni campo dice tutti gli usage, l'applicazione (usage della raccolta più esterna: tastiera,
/// mouse, gamepad...) e se il valore è relativo.
pub fn walk(desc: &[u8], mut each: impl FnMut(Field, Usages, u32, bool) -> Result<(), Error>) -> Result<(), Error> {
    let mut st = State::default();
    let mut stack = [State::default(); 4];
    let mut sp = 0usize;
    let mut usages = [0u16; 8];
    let mut nusages = 0usize;
    // Bit correnti per ogni (report id, tipo): input, output e feature hanno posizioni separate
    // (HID 1.11, 6.2.2.5). Fino a 32 combinazioni distinte.
    let mut bits = [(0u8, 0u8, 0u32); 32];
    let mut nbits = 0usize;
    let mut ranges = [(0u32, 0u32); RANGES];
    let (mut nranges, mut low) = (0usize, 0u32);
    let (mut depth, mut app) = (0usize, 0u32);
    let mut i = 0usize;

    while i < desc.len() {
        let prefix = desc[i];
        if prefix == 0xFE {
            return Err(Error::Truncated); // item lungo: non supportato, non serve per le periferiche comuni
        }
        let len = match prefix & 3 {
            3 => 4,
            n => n as usize,
        };
        if i + 1 + len > desc.len() {
            return Err(Error::Truncated);
        }
        let data = &desc[i + 1..i + 1 + len];
        let val = data.iter().rev().fold(0u32, |a, &b| (a << 8) | b as u32);
        let sval = match len {
            1 => data[0] as i8 as i32,
            2 => i16::from_le_bytes([data[0], data[1]]) as i32,
            4 => val as i32,
            _ => 0,
        };
        let tag = prefix & 0xFC;
        // Un usage da 4 byte porta anche la pagina.
        let wide = |page: u16| if len == 4 { val } else { (page as u32) << 16 | val };
        match tag {
            // Global
            0x04 => st.usage_page = val as u16,
            0x14 => st.logical_min = sval,
            0x24 => {
                st.logical_max = sval;
                st.logical_max_u = val;
            }
            0x34 => st.physical.0 = sval,
            0x44 => st.physical.1 = sval,
            // Esponente: un nibble con segno.
            0x54 => st.exp = if val & 8 != 0 { (val & 15) as i32 - 16 } else { (val & 15) as i32 },
            0x64 => st.unit = val,
            0x74 => st.size = val,
            0x94 => st.count = val,
            0x84 => st.report_id = val as u8,
            0xA4 => {
                if sp == stack.len() {
                    return Err(Error::Stack);
                }
                stack[sp] = st;
                sp += 1;
            }
            0xB4 => {
                if sp == 0 {
                    return Err(Error::Stack);
                }
                sp -= 1;
                let rid = st.report_id;
                st = stack[sp];
                st.report_id = rid;
            }
            // Local
            0x08 => {
                if nusages < usages.len() {
                    usages[nusages] = val as u16;
                    nusages += 1;
                }
                if nranges < RANGES {
                    ranges[nranges] = (wide(st.usage_page), wide(st.usage_page));
                    nranges += 1;
                }
            }
            0x18 => low = wide(st.usage_page),
            0x28 if nranges < RANGES => {
                ranges[nranges] = (low, wide(st.usage_page).max(low));
                nranges += 1;
            }
            // Main
            0x80 | 0x90 | 0xB0 => {
                // Input, Output, Feature.
                let slot = match bits[..nbits].iter().position(|b| b.0 == st.report_id && b.1 == tag) {
                    Some(p) => p,
                    None => {
                        if nbits == bits.len() {
                            return Err(Error::Full);
                        }
                        bits[nbits] = (st.report_id, tag, 0);
                        nbits += 1;
                        nbits - 1
                    }
                };
                let bit = bits[slot].2;
                let f = Field {
                    report_id: st.report_id,
                    bit,
                    size: st.size,
                    count: st.count,
                    usage_page: st.usage_page,
                    usage: if nusages > 0 { usages[0] } else { ranges[..nranges].first().map_or(0, |r| r.0 as u16) },
                    usages,
                    nusages: nusages as u8,
                    logical_min: st.logical_min,
                    logical_max: st.max(),
                    um: st.um(),
                    app,
                    input: tag == 0x80,
                    feature: tag == 0xB0,
                    constant: val & 1 != 0,
                    variable: val & 2 != 0,
                    relative: val & 4 != 0,
                };
                each(f, &ranges[..nranges], app, val & 4 != 0)?;
                bits[slot].2 = bits[slot].2.saturating_add(st.size.saturating_mul(st.count));
                (nusages, nranges) = (0, 0);
            }
            // Le usage locali si consumano.
            0xA0 => {
                if depth == 0 {
                    app = ranges[..nranges].first().map_or(0, |r| r.0);
                }
                depth += 1;
                (nusages, nranges) = (0, 0);
            }
            0xC0 => {
                depth = depth.saturating_sub(1);
                (nusages, nranges) = (0, 0);
            }
            _ => {}              // tag sconosciuti: ignorati
        }
        i += 1 + len;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tastiera boot (HID 1.11, appendice B): 8 bit di modificatori, 1 riservato,
    // 5 LED di output, 3 bit di padding, 6 codici tasto da 1 byte.
    const KBD: [u8; 63] = [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25,
        0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x05,
        0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91,
        0x01, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x15, 0x00, 0x25, 0x65, 0x75, 0x08, 0x95, 0x06,
        0x81, 0x00, 0xC0,
    ];

    #[test]
    fn tastiera_boot() {
        let mut out = [Field::default(); 8];
        let n = parse(&KBD, &mut out).unwrap();
        assert_eq!(n, 5);
        // Modificatori: 8 x 1 bit, variabili, input.
        assert_eq!((out[0].usage_page, out[0].size, out[0].count), (0x07, 1, 8));
        assert_eq!((out[0].bit, out[0].logical_max, out[0].variable), (0, 1, true));
        // Riservato: costante, 8 bit, a partire dal bit 8.
        assert!(out[1].constant && out[1].bit == 8);
        // LED: output, 5 bit, usage page 0x08. Il report di output ha posizioni sue: bit 0.
        assert!(!out[2].input && !out[2].feature && out[2].usage_page == 0x08 && out[2].count == 5);
        assert_eq!(out[2].bit, 0);
        // Padding dopo i LED: 3 bit, dal bit 5 del report di output.
        assert!(out[3].constant && out[3].bit == 5 && out[3].size == 3);
        // Codici tasto: array di 6 byte, dal bit 16 del report di input (come il protocollo boot).
        assert!(!out[4].variable && out[4].bit == 16 && out[4].count == 6);
        assert_eq!((out[4].logical_min, out[4].logical_max), (0, 0x65));
    }

    #[test]
    fn usage_multipli_misure_e_applicazione() {
        // Touchpad: conferma e punta in un campo solo, X e Y insieme, 0..4095 su 10,5 cm, massimo a 16 bit senza segno.
        let d = [
            0x05, 0x0D, 0x09, 0x05, 0xA1, 0x01, 0x09, 0x22, 0xA1, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02, 0x09, 0x47,
            0x09, 0x42, 0x81, 0x02, 0x95, 0x06, 0x81, 0x03, 0x05, 0x01, 0x26, 0xFF, 0x0F, 0x46, 0x1A, 0x04, 0x55, 0x0E, 0x65, 0x11,
            0x75, 0x10, 0x95, 0x02, 0x09, 0x30, 0x09, 0x31, 0x81, 0x02, 0xC0, 0x05, 0x09, 0x26, 0xFF, 0xFF, 0x09, 0x01, 0x09, 0x02,
            0x75, 0x01, 0x81, 0x02, 0xC0,
        ];
        let mut out = [Field::default(); 8];
        assert_eq!(parse(&d, &mut out), Ok(6));
        let v: [(u16, u16, u32, u32); 6] = core::array::from_fn(|i| (out[i].usage_page, out[i].usage, out[i].bit, out[i].count));
        assert_eq!(v, [(0x0D, 0x47, 0, 1), (0x0D, 0x42, 1, 1), (0x0D, 0, 2, 6), (1, 0x30, 8, 1), (1, 0x31, 24, 1), (9, 1, 40, 2)]);
        assert_eq!((out[3].um, out[3].logical_max, out[5].logical_max), (105_000, 4095, 0xFFFF));
        assert!(out[..6].iter().all(|f| f.app == 0x000D_0005));
    }

    #[test]
    fn tutti_gli_usage() {
        let mut v = Vec::new();
        walk(&KBD, |f, u, app, rel| {
            v.push((f.bit, u.to_vec(), app, rel));
            Ok(())
        })
        .unwrap();
        assert_eq!(v[0], (0, vec![(0x7_00E0, 0x7_00E7)], 0x1_0006, false));
        assert_eq!((&v[2].1, &v[4].1), (&vec![(0x8_0001, 0x8_0005)], &vec![(0x7_0000, 0x7_0065)]));
        // Due usage elencati, il secondo con la pagina sua; poi un campo relativo.
        let d = [0x05, 0x0C, 0x09, 0xE9, 0x0B, 0x81, 0, 1, 0, 0x75, 1, 0x95, 2, 0x81, 0x06];
        walk(&d, |_, u, _, rel| Ok(assert_eq!((u, rel), (&[(0xC_00E9, 0xC_00E9), (0x1_0081, 0x1_0081)][..], true)))).unwrap();
    }

    #[test]
    fn troncato_e_pieno() {
        let mut out = [Field::default(); 8];
        assert_eq!(parse(&KBD[..9], &mut out), Err(Error::Truncated));
        let mut one = [Field::default(); 1];
        assert_eq!(parse(&KBD, &mut one), Err(Error::Full));
    }

    #[test]
    fn stack_sbilanciato() {
        let mut out = [Field::default(); 2];
        assert_eq!(parse(&[0xB4], &mut out), Err(Error::Stack));
    }

    #[test]
    fn report_id_separati() {
        // Due report con ID 1 e 2: ognuno parte dal bit 0.
        let d = [
            0x05, 0x01, 0x85, 0x01, 0x75, 0x08, 0x95, 0x01, 0x81, 0x01, 0x85, 0x02, 0x75, 0x04,
            0x95, 0x02, 0x81, 0x01,
        ];
        let mut out = [Field::default(); 4];
        let n = parse(&d, &mut out).unwrap();
        assert_eq!(n, 2);
        assert_eq!((out[0].report_id, out[0].bit), (1, 0));
        assert_eq!((out[1].report_id, out[1].bit, out[1].size), (2, 0, 4));
    }
}
