//! File `.ucode` di Intel: intestazione e campi tipo-lunghezza-valore. Il contenuto non si guarda
//! e non si tocca: si leggono solo gli indirizzi di carico delle sezioni.

const MAGIC: u32 = 0x0a4c_5749;
const HEADER: usize = 88;
const TLV_PHY_SKU: u32 = 23;
const TLV_SECTION: u32 = 19;
/// Caricatore del firmware per la generazione 3: la scheda lo esegue per primo.
const TLV_LOADER: u32 = 52;
/// Versioni dei comandi: numero, gruppo, versione, versione dell'avviso.
const TLV_VERSIONS: u32 = 48;
/// Capacità del firmware: numero del gruppo di 32, poi i bit.
const TLV_CAPABLE: u32 = 30;
const TLV_HW_TYPE: u32 = 58;
const TLV_SKU: u32 = 64;
/// Separatori tra le sezioni: prima LMAC, poi UMAC, poi le pagine del firmware.
const SEP_CPU: u32 = 0xffff_cccc;
const SEP_PAGING: u32 = 0xaaaa_bbbb;
const SEP_OLD: u32 = 0xdddd_eeee;
/// Voci per tabella nelle informazioni di contesto.
pub const MAX_SECTIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Lmac,
    Umac,
    Paging,
}

/// Un file firmware controllato.
#[derive(Clone, Copy)]
pub struct Image<'f> {
    data: &'f [u8],
    /// Tipo, passo e variante della radio (bit 0-5), antenne.
    pub phy: u32,
    /// Versione (maggiore = API).
    pub version: u32,
    /// Pagine da 4 KB per tutte le sezioni.
    pub pages: usize,
    /// Caricatore, vuoto se il file non lo porta.
    pub loader: &'f [u8],
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

struct Tlvs<'f>(&'f [u8]);

impl<'f> Iterator for Tlvs<'f> {
    type Item = (u32, &'f [u8]);
    fn next(&mut self) -> Option<Self::Item> {
        let (t, len) = (u32_at(self.0, 0)?, u32_at(self.0, 4)? as usize);
        let end = 8usize.checked_add(len)?;
        let v = self.0.get(8..end)?;
        self.0 = self.0.get(end.next_multiple_of(4)..).unwrap_or(&[]);
        Some((t, v))
    }
}

impl<'f> Image<'f> {
    /// Controlla il file: firma, sezioni nell'ordine atteso, non più di 64 per parte.
    pub fn parse(data: &'f [u8]) -> Option<Image<'f>> {
        if u32_at(data, 0)? != 0 || u32_at(data, 4)? != MAGIC || data.len() < HEADER {
            return None;
        }
        let mut im = Image { data, phy: 0, version: u32_at(data, 72)?, pages: 0, loader: &[] };
        im.phy = Tlvs(&data[HEADER..]).find(|t| t.0 == TLV_PHY_SKU).and_then(|t| u32_at(t.1, 0))?;
        im.loader = Tlvs(&data[HEADER..]).find(|t| t.0 == TLV_LOADER).map_or(&[], |t| t.1);
        let mut n = [0usize; 3];
        for (p, s) in im.sections() {
            n[p as usize] += 1;
            im.pages += s.len().div_ceil(4096);
        }
        n.iter().all(|&n| (1..=MAX_SECTIONS).contains(&n)).then_some(im)
    }

    /// Versione di un comando, se il file la dice.
    pub fn version(&self, (group, cmd): (u8, u8)) -> Option<u8> {
        let v = Tlvs(&self.data[HEADER..]).find(|t| t.0 == TLV_VERSIONS)?.1;
        v.chunks_exact(4).find(|v| v[0] == cmd && v[1] == group.max(1)).map(|v| v[2])
    }

    /// Il firmware dichiara la capacità `n`.
    pub fn capable(&self, n: u32) -> bool {
        Tlvs(&self.data[HEADER..]).any(|t| t.0 == TLV_CAPABLE && u32_at(t.1, 0) == Some(n / 32) && u32_at(t.1, 4).is_some_and(|b| b >> (n % 32) & 1 != 0))
    }

    /// Sezioni in ordine, senza l'indirizzo che le precede.
    pub fn sections(&self) -> impl Iterator<Item = (Part, &'f [u8])> {
        let mut part = Part::Lmac;
        Tlvs(&self.data[HEADER..]).filter(|t| t.0 == TLV_SECTION).filter_map(move |(_, v)| {
            match u32_at(v, 0)? {
                SEP_CPU => part = Part::Umac,
                SEP_PAGING => part = Part::Paging,
                _ => return Some((part, &v[4..])),
            }
            None
        })
    }
}

/// I due pezzi del file `.pnvm` (dati della radio) per la dotazione `sku`, il MAC e la radio dati.
/// Il firmware API 77 li vuole uno dopo l'altro in memoria, quello di BE200 e BE201 in buffer separati.
pub fn pnvm(data: &[u8], sku: [u32; 3], mac: u16, rf: u16) -> Option<[&[u8]; 2]> {
    let mut all = Tlvs(data);
    while let Some((t, v)) = all.next() {
        if t != TLV_SKU || (0..3).any(|i| u32_at(v, 4 * i) != Some(sku[i])) {
            continue;
        }
        let section = || Tlvs(all.0).take_while(|t| t.0 != TLV_SKU);
        let hw = mac as u32 | (rf as u32) << 16;
        let mut parts = section().filter(|t| t.0 == TLV_SECTION && u32_at(t.1, 0).is_some_and(|a| a != SEP_OLD)).map(|t| &t.1[4..]);
        if !section().any(|t| t.0 == TLV_HW_TYPE && u32_at(t.1, 0) == Some(hw)) {
            continue;
        }
        if let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) {
            return Some([a, b]);
        }
    }
    None
}
