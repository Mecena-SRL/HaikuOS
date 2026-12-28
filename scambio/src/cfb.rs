//! Il contenitore di Microsoft (Compound File), dentro cui stanno AAF e AVB di una volta: cartelle e flussi in un file.
//! Solo lettura; ogni catena ha un limite, così un file ostile non gira in tondo.
use alloc::{collections::BTreeMap, string::String, vec::Vec};

const FINE: u32 = 0xffff_fffa;
/// Quanto si legge al massimo di un flusso (le proprietà sono piccole).
const MASSIMO: u64 = 64 << 20;

pub struct Voce {
    /// Il CLSID: in un AAF dice la classe dell'oggetto.
    pub classe: [u8; 16],
    figli: u32,
    fratelli: [u32; 2],
    inizio: u32,
    lungo: u64,
    nome: String,
}

pub struct Cfb<'a> {
    b: &'a [u8],
    settore: usize,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini: Vec<u8>,
    voci: Vec<Voce>,
}

fn u32_a(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

impl<'a> Cfb<'a> {
    pub fn apri(b: &'a [u8]) -> Option<Cfb<'a>> {
        if !b.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
            return None;
        }
        let settore = match b.get(30..32)? {
            [9, 0] => 512,
            [12, 0] => 4096,
            _ => return None,
        };
        let mut c = Cfb { b, settore, fat: Vec::new(), mini_fat: Vec::new(), mini: Vec::new(), voci: Vec::new() };
        // Dove stanno i settori della FAT: 109 nella testa, gli altri in una catena.
        let mut dove: Vec<u32> = (0..109).filter_map(|i| u32_a(b, 76 + 4 * i)).filter(|&s| s < FINE).collect();
        let mut s = u32_a(b, 68)?;
        for _ in 0..b.len() / settore {
            let Some(x) = c.blocco(s) else { break };
            let n = x.len() / 4 - 1;
            dove.extend((0..n).filter_map(|i| u32_a(x, 4 * i)).filter(|&s| s < FINE));
            s = u32_a(x, 4 * n)?;
        }
        dove.truncate(b.len() / settore + 1);
        for s in dove {
            let x = c.blocco(s)?;
            c.fat.extend(x.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)));
        }
        let cartelle = c.catena(u32_a(b, 48)?, u64::MAX)?;
        for e in cartelle.as_chunks::<128>().0 {
            let n = u16::from_le_bytes([e[64], e[65]]).clamp(2, 64) as usize - 2;
            let nome = char::decode_utf16(e[..n].as_chunks::<2>().0.iter().map(|w| u16::from_le_bytes(*w))).map(|c| c.unwrap_or('?')).collect();
            c.voci.push(Voce {
                nome,
                classe: e[80..96].try_into().ok()?,
                fratelli: [u32_a(e, 68)?, u32_a(e, 72)?],
                figli: u32_a(e, 76)?,
                inizio: u32_a(e, 116)?,
                lungo: u32_a(e, 120)? as u64 | if settore == 4096 { (u32_a(e, 124)? as u64) << 32 } else { 0 },
            });
        }
        let radice = c.voci.first()?;
        let (inizio, lungo) = (radice.inizio, radice.lungo);
        c.mini = c.catena(inizio, lungo)?;
        let mf = u32_a(b, 60)?;
        if mf < FINE {
            c.mini_fat = c.catena(mf, u64::MAX)?.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
        }
        Some(c)
    }

    fn blocco(&self, s: u32) -> Option<&'a [u8]> {
        if s >= FINE {
            return None;
        }
        let a = (s as usize + 1).checked_mul(self.settore)?;
        self.b.get(a..a + self.settore)
    }

    /// I settori di una catena, fino a `lungo` byte.
    fn catena(&self, mut s: u32, lungo: u64) -> Option<Vec<u8>> {
        let mut o = Vec::new();
        for _ in 0..=self.b.len() / self.settore {
            if s >= FINE || o.len() as u64 >= lungo || o.len() as u64 > MASSIMO {
                break;
            }
            o.extend_from_slice(self.blocco(s)?);
            s = *self.fat.get(s as usize)?;
        }
        o.truncate(lungo.min(o.len() as u64) as usize);
        Some(o)
    }

    pub fn voce(&self, i: u32) -> Option<&Voce> {
        self.voci.get(i as usize)
    }

    /// I figli di una cartella, per nome.
    pub fn figli(&self, di: u32) -> BTreeMap<&str, u32> {
        let mut o = BTreeMap::new();
        let mut da_fare: Vec<u32> = self.voce(di).map(|v| v.figli).into_iter().collect();
        let mut giri = 0;
        while let Some(i) = da_fare.pop() {
            let Some(v) = self.voce(i) else { continue };
            giri += 1;
            if giri > self.voci.len() {
                break;
            }
            o.insert(v.nome.as_str(), i);
            da_fare.extend(v.fratelli);
        }
        o
    }

    /// Il contenuto di un flusso.
    pub fn flusso(&self, i: u32) -> Option<Vec<u8>> {
        let v = self.voce(i)?;
        if v.lungo >= 4096 {
            return self.catena(v.inizio, v.lungo);
        }
        let (mut s, mut o) = (v.inizio, Vec::new());
        for _ in 0..64 {
            if s >= FINE || o.len() as u64 >= v.lungo {
                break;
            }
            let a = s as usize * 64;
            o.extend_from_slice(self.mini.get(a..a + 64)?);
            s = *self.mini_fat.get(s as usize)?;
        }
        o.truncate(v.lungo as usize);
        Some(o)
    }
}
