//! Il contenitore di Microsoft (Compound File), dentro cui stanno AAF e AVB di una volta: cartelle e flussi in un file.
//! In lettura ogni catena ha un limite, così un file ostile non gira in tondo. In scrittura i flussi grandi escono man mano.
use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec,
    vec::Vec,
};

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

/// Un settore dei file che scriviamo, grande come in quelli di Avid.
const S: usize = 4096;
/// Qui Windows mette i suoi lucchetti: in un file di più di due giga questo settore resta vuoto.
const LUCCHETTO: usize = 0x7_fffe;
/// Un settore che non si usa; l'ultimo di una catena.
const LIBERO: u32 = u32::MAX;
const ULTIMO: u32 = 0xffff_fffe;

/// Una cartella da scrivere.
#[derive(Default)]
pub struct Cartella {
    pub nome: String,
    pub classe: [u8; 16],
    pub flussi: Vec<(String, Dato)>,
    pub dentro: Vec<Cartella>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dato {
    Qui(Vec<u8>),
    /// Già scritto da un [`Nastro`]: il primo settore e quanti byte (almeno 4096: i più corti stanno altrove).
    Su(u32, u64),
}

/// Scrive un contenitore in fila: prima i flussi grandi, poi il resto. La testa si sa alla fine e va in cima.
#[derive(Default)]
pub struct Nastro {
    /// Dopo ogni settore, quale viene.
    fat: Vec<u32>,
    /// Il flusso in corso: il primo settore, l'ultimo, quanti byte.
    qui: (u32, u32, u64),
    /// I byte pronti da scrivere, dopo la testa.
    pub esce: Vec<u8>,
}

impl Nastro {
    pub fn dai(&mut self, mut b: &[u8]) {
        while !b.is_empty() {
            let dentro = (self.qui.2 % S as u64) as usize;
            if dentro == 0 {
                if self.fat.len() == LUCCHETTO {
                    self.fat.push(ULTIMO);
                    self.esce.resize(self.esce.len() + S, 0);
                }
                let s = self.fat.len() as u32;
                self.fat.push(ULTIMO);
                match self.qui.2 {
                    0 => self.qui.0 = s,
                    _ => self.fat[self.qui.1 as usize] = s,
                }
                self.qui.1 = s;
            }
            let (a, z) = b.split_at(b.len().min(S - dentro));
            self.esce.extend_from_slice(a);
            self.qui.2 += a.len() as u64;
            b = z;
        }
    }
    /// Il flusso è finito: dove sta.
    pub fn finisci(&mut self) -> Dato {
        let (da, _, n) = core::mem::take(&mut self.qui);
        self.esce.resize(self.esce.len() + (n.next_multiple_of(S as u64) - n) as usize, 0);
        Dato::Su(if n > 0 { da } else { ULTIMO }, n)
    }
    fn flusso(&mut self, b: &[u8]) -> (u32, u32) {
        let prima = self.fat.len();
        self.dai(b);
        let Dato::Su(da, _) = self.finisci() else { unreachable!() };
        (da, (self.fat.len() - prima) as u32)
    }

    /// Scrive in fondo cartelle e indici, e dà la testa: i primi 4096 byte del file.
    pub fn chiudi(&mut self, radice: Cartella) -> Vec<u8> {
        let numeri = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let mut e = Elenco::default();
        e.cartella(self, radice, 5);
        let (mini, _) = self.flusso(&e.mini);
        e.dove(0, mini, e.mini.len() as u64);
        e.mini_fat.resize(e.mini_fat.len().next_multiple_of(S / 4), LIBERO);
        let (mini_fat, mini_quanti) = self.flusso(&numeri(&e.mini_fat));
        while e.voci.len() % (S / 128) != 0 {
            e.voci.push(VUOTA);
        }
        let (voci, voci_quanti) = self.flusso(e.voci.as_flattened());

        // L'indice dei settori conta anche i settori in cui sta lui, e quelli che dicono dov'è.
        let (per, da) = (S / 4, self.fat.len());
        let (mut nf, mut nd) = (0, 0);
        loop {
            let f = (da + 1 + nf + nd).div_ceil(per);
            let d = f.saturating_sub(109).div_ceil(per - 1);
            if (f, d) == (nf, nd) {
                break;
            }
            (nf, nd) = (f, d);
        }
        let mut nuovo = |che: u32| {
            if self.fat.len() == LUCCHETTO {
                self.fat.push(ULTIMO);
            }
            self.fat.push(che);
            self.fat.len() as u32 - 1
        };
        let mut dove: Vec<u32> = (0..nf).map(|_| nuovo(0xffff_fffd)).collect();
        let altri: Vec<u32> = (0..nd).map(|_| nuovo(0xffff_fffc)).collect();
        let mut coda = vec![0; (self.fat.len() - da) * S];
        let mut metti = |s: u32, b: &[u8]| coda[(s as usize - da) * S..][..S].copy_from_slice(b);
        self.fat.resize(nf * per, LIBERO);
        for (s, v) in dove.iter().zip(self.fat.chunks(per)) {
            metti(*s, &numeri(v));
        }
        dove.resize(109 + nd * (per - 1), LIBERO);
        for (i, v) in dove[109..].chunks(per - 1).enumerate() {
            metti(altri[i], &numeri(&[v, &[*altri.get(i + 1).unwrap_or(&ULTIMO)]].concat()));
        }
        self.esce.append(&mut coda);

        let mut t = vec![0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
        // Così la testa dice che è un AAF a settori da 4096.
        t.extend([1, 2, 1, 0x0d, 0, 2, 0, 0, 6, 0x0e, 0x2b, 0x34, 3, 2, 1, 1]);
        t.extend([0x3e, 0, 4, 0, 0xfe, 0xff, 12, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
        t.extend(numeri(&[voci_quanti, nf as u32, voci, 0, S as u32, mini_fat, mini_quanti, *altri.first().unwrap_or(&ULTIMO), nd as u32]));
        t.extend(numeri(&dove[..109]));
        t.resize(S, 0);
        t
    }
}

/// Una voce dell'elenco che non c'è: nessun fratello, nessun figlio.
const VUOTA: [u8; 128] = {
    let mut v = [0; 128];
    let mut i = 68;
    while i < 80 {
        v[i] = 0xff;
        i += 1;
    }
    v
};

/// Le voci di cartelle e flussi, e i flussi piccoli, che stanno tutti insieme a blocchi di 64 byte.
#[derive(Default)]
struct Elenco {
    voci: Vec<[u8; 128]>,
    mini: Vec<u8>,
    mini_fat: Vec<u32>,
}

impl Elenco {
    fn voce(&mut self, nome: &str, tipo: u8) -> usize {
        let mut v = VUOTA;
        for (i, c) in nome.encode_utf16().take(31).enumerate() {
            v[2 * i..2 * i + 2].copy_from_slice(&c.to_le_bytes());
            v[64] = 2 * i as u8 + 4;
        }
        (v[66], v[67]) = (tipo, 1);
        self.voci.push(v);
        self.voci.len() - 1
    }
    fn dove(&mut self, i: usize, da: u32, lungo: u64) {
        self.voci[i][116..120].copy_from_slice(&da.to_le_bytes());
        self.voci[i][120..].copy_from_slice(&lungo.to_le_bytes());
    }

    fn cartella(&mut self, n: &mut Nastro, c: Cartella, tipo: u8) -> usize {
        let io = self.voce(if tipo == 5 { "Root Entry" } else { &c.nome }, tipo);
        self.voci[io][80..96].copy_from_slice(&c.classe);
        let mut figli: Vec<(String, usize)> = Vec::new();
        for (nome, d) in c.flussi {
            let i = self.voce(&nome, 2);
            let (da, lungo) = match d {
                Dato::Su(da, lungo) => (da, lungo),
                Dato::Qui(b) if b.len() >= S => (n.flusso(&b).0, b.len() as u64),
                Dato::Qui(b) => {
                    let (da, quanti) = (self.mini_fat.len() as u32, b.len().div_ceil(64) as u32);
                    self.mini_fat.extend((1..=quanti).map(|k| if k < quanti { da + k } else { ULTIMO }));
                    self.mini.extend_from_slice(&b);
                    self.mini.resize(self.mini_fat.len() * 64, 0);
                    (if quanti > 0 { da } else { ULTIMO }, b.len() as u64)
                }
            };
            self.dove(i, da, lungo);
            figli.push((nome, i));
        }
        for d in c.dentro {
            figli.push((d.nome.to_string(), self.cartella(n, d, 1)));
        }
        // Chi cerca scende un albero: prima i nomi corti, poi in ordine d'alfabeto.
        figli.sort_by_cached_key(|(n, _)| (n.len(), n.to_ascii_uppercase()));
        let v: Vec<usize> = figli.into_iter().map(|x| x.1).collect();
        let rossi = if (v.len() + 1).is_power_of_two() { u32::MAX } else { v.len().max(1).ilog2() };
        let cima = self.albero(&v, rossi);
        self.voci[io][76..80].copy_from_slice(&cima.to_le_bytes());
        io
    }
    /// Un albero in pari: rossi solo quelli dell'ultimo piano, se non è pieno.
    fn albero(&mut self, v: &[usize], piani: u32) -> u32 {
        let Some(&m) = v.get(v.len() / 2) else { return LIBERO };
        let (a, z) = (&v[..v.len() / 2], &v[v.len() / 2 + 1..]);
        let (a, z) = (self.albero(a, piani.wrapping_sub(1)), self.albero(z, piani.wrapping_sub(1)));
        self.voci[m][67] = (piani != 0) as u8;
        self.voci[m][68..72].copy_from_slice(&a.to_le_bytes());
        self.voci[m][72..76].copy_from_slice(&z.to_le_bytes());
        m as u32
    }
}
