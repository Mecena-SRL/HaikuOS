//! Broadcom BCM4331 (MacBook Pro di inizio 2013): la scheda Wi-Fi è un piccolo bus di blocchi. Primo
//! passo: riconoscerla, elencare i blocchi e leggere l'indirizzo MAC. La radio viene dopo.
//! Fatti su registri e formati studiati in Linux (`bcma`, GPL, non copiato); codice nostro.

/// BAR0 (16 KB) e configurazione PCI della scheda.
pub trait Card {
    fn cfg_w32(&mut self, reg: u8, v: u32);
    fn cfg_r32(&mut self, reg: u8) -> u32;
    fn r16(&mut self, off: usize) -> u16;
    fn r32(&mut self, off: usize) -> u32;
    fn w32(&mut self, off: usize, v: u32);
}

/// Finestra spostabile (i primi 4 KB di BAR0) e ChipCommon, fisso nel quarto.
const WINDOW: u8 = 0x80;
const CC: usize = 0x3000;
const CHIPCTL: usize = CC + 0x28;
/// Amplificatori esterni: i loro fili sono gli stessi della SPROM, per leggerla vanno staccati.
const EXT_PA: u32 = 1 << 4 | 1 << 7 | 1 << 12;
const SPROM: usize = CC + 0x800;

/// Blocchi che servono: radio 802.11 e PCIe.
pub const D11: u16 = 0x812;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Core {
    pub id: u16,
    pub rev: u8,
    /// Indirizzo dei registri sul bus interno.
    pub base: u32,
    /// Registri di accensione e reset.
    pub wrap: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Info {
    pub chip: u16,
    pub rev: u8,
    pub cores: [Core; 8],
    /// `None`: la SPROM non c'è o la somma di controllo non torna.
    pub mac: Option<[u8; 6]>,
}

fn crc8(data: impl Iterator<Item = u8>) -> u8 {
    !data.fold(0xFF, |c, b| (0..8).fold(c ^ b, |c, _| c >> 1 ^ 0xAB * (c & 1)))
}

/// L'elenco dei blocchi (EROM): per ognuno due parole d'identità, poi le porte e gli indirizzi.
fn cores(c: &mut impl Card) -> [Core; 8] {
    let erom = c.r32(CC + 0xFC);
    c.cfg_w32(WINDOW, erom);
    let mut out = [Core::default(); 8];
    let (mut n, mut at, mut cur) = (0, 0, None::<Core>);
    let mut identity = None;
    while at < 0x1000 && n < out.len() {
        let e = c.r32(at);
        at += 4;
        if e & 1 == 0 {
            continue;
        }
        match e & 0xE {
            // Identità: la prima parola dice chi è, la seconda la revisione.
            0 => match identity.take() {
                None => {
                    if let Some(k) = cur.take().filter(|k| k.base != 0) {
                        out[n] = k;
                        n += 1;
                    }
                    identity = Some((e >> 8) as u16 & 0xFFF);
                }
                Some(id) => cur = Some(Core { id, rev: (e >> 24) as u8, ..Core::default() }),
            },
            0xE => break,
            // Indirizzo (il bit 3 dice che è a 64 bit: segue la metà alta).
            t if t & 6 == 4 => {
                if e & 8 != 0 {
                    at += 4;
                }
                if e & 0x30 == 0x30 {
                    let size = c.r32(at);
                    at += if size & 8 != 0 { 8 } else { 4 };
                }
                if let Some(k) = &mut cur {
                    let (kind, port, a) = (e >> 6 & 3, e >> 8 & 0xF, e & 0xFFFF_F000);
                    match kind {
                        0 if port == 0 && k.base == 0 => k.base = a,
                        2 | 3 if k.wrap == 0 => k.wrap = a,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(k) = cur.filter(|k| k.base != 0 && n < out.len()) {
        out[n] = k;
    }
    out
}

/// Indirizzo MAC dalla SPROM (esterna o nella memoria OTP del chip).
fn mac(c: &mut impl Card) -> Option<[u8; 6]> {
    let status = c.r32(CC + 0x2C);
    let at = if status & 2 != 0 {
        SPROM
    } else if status & 4 != 0 && c.r32(CC + 0x10) & 0x100 != 0 {
        SPROM + (c.r32(CC + 0x1C) & 0xFFF) as usize / 8
    } else {
        return None;
    };
    let ctl = c.r32(CHIPCTL);
    c.w32(CHIPCTL, ctl & !EXT_PA);
    let mut found = None;
    let mut w = [0u16; 234];
    for (i, w) in w.iter_mut().enumerate() {
        // Oltre la finestra non c'è niente.
        *w = if at + 2 * i < 0x4000 { c.r16(at + 2 * i) } else { 0xFFFF };
    }
    // Lunghezze delle revisioni 4-9, 10 e 11.
    for len in [220, 230, 234] {
        let last = w[len - 1];
        let body = w[..len - 1].iter().flat_map(|w| w.to_le_bytes()).chain([last as u8]);
        if (8..=11).contains(&(last & 0xFF)) && crc8(body) == (last >> 8) as u8 {
            let mut m = [0; 6];
            for (k, b) in m.chunks_exact_mut(2).enumerate() {
                b.copy_from_slice(&w[0x8C / 2 + k].to_be_bytes());
            }
            found = Some(m);
            break;
        }
    }
    c.w32(CHIPCTL, ctl);
    found
}

/// La scheda, o `None` se il chip non è un 4331. Rimette la finestra com'era.
pub fn probe(c: &mut impl Card) -> Option<Info> {
    let old = c.cfg_r32(WINDOW);
    let id = c.r32(CC);
    if id & 0xFFFF != 0x4331 {
        return None;
    }
    let info = Info { chip: id as u16, rev: (id >> 16 & 0xF) as u8, cores: cores(c), mac: mac(c) };
    c.cfg_w32(WINDOW, old);
    Some(info)
}
