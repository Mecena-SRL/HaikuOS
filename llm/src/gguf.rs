//! Lettura dei file GGUF, versioni 2 e 3. Il file viene da fuori: ogni lunghezza si controlla prima di
//! usarla, e ciò che non torna è un errore, mai un accesso fuori posto.

use alloc::{collections::BTreeMap, string::String, vec, vec::Vec};

use crate::Error;

/// Da dove si legge il modello.
pub trait Src {
    fn len(&self) -> u64;
    /// Riempie `out` dai byte da `at`; falso se non riesce.
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool;
}

impl Src for &[u8] {
    fn len(&self) -> u64 {
        <[u8]>::len(self) as u64
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let part = usize::try_from(at).ok().and_then(|a| self.get(a..a.checked_add(out.len())?));
        part.map(|p| out.copy_from_slice(p)).is_some()
    }
}

/// Oltre, il file non è un modello che si possa tenere in un PC.
const MAX_HEAD: u64 = 64 << 20;
const MAX_KEYS: u64 = 4096;
const MAX_TENSORS: u64 = 16384;

/// Tante scritte una dopo l'altra: un vocabolario ne ha anche 150 mila.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strs {
    bytes: Vec<u8>,
    ends: Vec<u32>,
}

impl Strs {
    pub fn len(&self) -> usize {
        self.ends.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }
    pub fn get(&self, i: usize) -> &[u8] {
        let from = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.bytes[from..self.ends[i] as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Strs(Strs),
    Ints(Vec<i32>),
    Floats(Vec<f32>),
}

/// Come sono scritti i numeri di una matrice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    F32,
    F16,
    Bf16,
    Q4_0,
    Q8_0,
    Q5_0,
    Q4K,
    Q5K,
    Q6K,
}

impl Kind {
    fn new(n: u32) -> Option<Kind> {
        Some(match n {
            0 => Kind::F32,
            1 => Kind::F16,
            2 => Kind::Q4_0,
            6 => Kind::Q5_0,
            8 => Kind::Q8_0,
            12 => Kind::Q4K,
            13 => Kind::Q5K,
            14 => Kind::Q6K,
            30 => Kind::Bf16,
            _ => return None,
        })
    }
    /// Numeri e byte di un blocco.
    pub fn block(self) -> (usize, usize) {
        match self {
            Kind::F32 => (1, 4),
            Kind::F16 | Kind::Bf16 => (1, 2),
            Kind::Q4_0 => (32, 18),
            Kind::Q5_0 => (32, 22),
            Kind::Q8_0 => (32, 34),
            Kind::Q4K => (256, 144),
            Kind::Q5K => (256, 176),
            Kind::Q6K => (256, 210),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tensor {
    pub kind: Kind,
    /// Numeri di una riga, e righe.
    pub cols: usize,
    pub rows: usize,
    /// Posto nel file.
    pub at: u64,
}

impl Tensor {
    pub fn row_bytes(&self) -> usize {
        let (n, b) = self.kind.block();
        self.cols / n * b
    }
}

#[derive(Clone, Debug, Default)]
pub struct File {
    pub meta: BTreeMap<String, Val>,
    pub tensors: BTreeMap<String, Tensor>,
}

struct Rd<'a> {
    src: &'a mut dyn Src,
    at: u64,
    buf: Vec<u8>,
    from: u64,
}

impl Rd<'_> {
    fn take(&mut self, out: &mut [u8]) -> Result<(), Error> {
        let mut done = 0;
        while done < out.len() {
            let off = self.at - self.from;
            if off >= self.buf.len() as u64 {
                let n = (self.src.len().min(MAX_HEAD).saturating_sub(self.at)).min(1 << 18) as usize;
                self.buf.resize(n, 0);
                self.from = self.at;
                if n == 0 || !self.src.read(self.at, &mut self.buf) {
                    self.buf.clear();
                    return Err(Error::Broken);
                }
                continue;
            }
            let have = &self.buf[off as usize..];
            let n = have.len().min(out.len() - done);
            out[done..done + n].copy_from_slice(&have[..n]);
            (done, self.at) = (done + n, self.at + n as u64);
        }
        Ok(())
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut b = [0; N];
        self.take(&mut b)?;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.arr()?))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.arr()?))
    }
    /// Una quantità di cose lunghe almeno `size` byte: se nel file non ci stanno, è rotto.
    fn count(&mut self, size: u64) -> Result<usize, Error> {
        let n = self.u64()?;
        let room = self.src.len().min(MAX_HEAD).saturating_sub(self.at);
        if n.checked_mul(size).is_none_or(|b| b > room) { Err(Error::Broken) } else { Ok(n as usize) }
    }
    fn str(&mut self) -> Result<String, Error> {
        let n = self.count(1)?;
        let mut b = vec![0; n];
        self.take(&mut b)?;
        Ok(String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }
    fn num(&mut self, ty: u32) -> Result<Val, Error> {
        Ok(match ty {
            0 => Val::Int(self.arr::<1>()?[0] as i64),
            1 => Val::Int(self.arr::<1>()?[0] as i8 as i64),
            2 => Val::Int(u16::from_le_bytes(self.arr()?) as i64),
            3 => Val::Int(i16::from_le_bytes(self.arr()?) as i64),
            4 => Val::Int(self.u32()? as i64),
            5 => Val::Int(self.u32()? as i32 as i64),
            6 => Val::Float(f32::from_le_bytes(self.arr()?) as f64),
            7 => Val::Bool(self.arr::<1>()?[0] != 0),
            10 | 11 => Val::Int(self.u64()? as i64),
            12 => Val::Float(f64::from_le_bytes(self.arr()?)),
            _ => return Err(Error::Broken),
        })
    }
    fn val(&mut self, ty: u32) -> Result<Val, Error> {
        match ty {
            8 => Ok(Val::Str(self.str()?)),
            9 => {
                let ty = self.u32()?;
                match ty {
                    8 => {
                        let n = self.count(8)?;
                        let mut v = Strs { bytes: Vec::new(), ends: Vec::with_capacity(n) };
                        for _ in 0..n {
                            let len = self.count(1)?;
                            let from = v.bytes.len();
                            v.bytes.resize(from + len, 0);
                            self.take(&mut v.bytes[from..])?;
                            v.ends.push(v.bytes.len() as u32);
                        }
                        Ok(Val::Strs(v))
                    }
                    6 | 12 => {
                        let n = self.count(4)?;
                        let mut v = Vec::with_capacity(n);
                        for _ in 0..n {
                            let Val::Float(x) = self.num(ty)? else { return Err(Error::Broken) };
                            v.push(x as f32);
                        }
                        Ok(Val::Floats(v))
                    }
                    _ => {
                        let n = self.count(1)?;
                        let mut v = Vec::with_capacity(n);
                        for _ in 0..n {
                            v.push(match self.num(ty)? {
                                Val::Int(x) => x as i32,
                                Val::Bool(x) => x as i32,
                                _ => return Err(Error::Broken),
                            });
                        }
                        Ok(Val::Ints(v))
                    }
                }
            }
            _ => self.num(ty),
        }
    }
}

impl File {
    /// Legge tutto tranne i pesi.
    pub fn open(src: &mut dyn Src) -> Result<File, Error> {
        let len = src.len();
        let mut r = Rd { src, at: 0, buf: Vec::new(), from: 0 };
        if &r.arr::<4>().map_err(|_| Error::NotModel)? != b"GGUF" || !matches!(r.u32()?, 2 | 3) {
            return Err(Error::NotModel);
        }
        let (tensors, keys) = (r.u64()?, r.u64()?);
        if tensors > MAX_TENSORS || keys > MAX_KEYS {
            return Err(Error::Broken);
        }
        let mut f = File::default();
        for _ in 0..keys {
            let (k, ty) = (r.str()?, r.u32()?);
            let v = r.val(ty)?;
            f.meta.insert(k, v);
        }
        for _ in 0..tensors {
            let name = r.str()?;
            let dims = r.u32()?;
            if !(1..=4).contains(&dims) {
                return Err(Error::Broken);
            }
            let mut d = [1u64; 4];
            for d in &mut d[..dims as usize] {
                *d = r.u64()?;
            }
            let (kind, at) = (r.u32()?, r.u64()?);
            let Some(kind) = Kind::new(kind) else { return Err(Error::Unsupported(alloc::format!("numeri di tipo {kind}"))) };
            let rows = d[1].checked_mul(d[2]).and_then(|n| n.checked_mul(d[3])).ok_or(Error::Broken)?;
            let (n, b) = kind.block();
            let bytes = (d[0] / n as u64).checked_mul(b as u64).and_then(|b| b.checked_mul(rows)).ok_or(Error::Broken)?;
            if d[0] == 0 || rows == 0 || d[0] % n as u64 != 0 || d[0] > 1 << 24 || rows > 1 << 24 || bytes > len {
                return Err(Error::Broken);
            }
            f.tensors.insert(name, Tensor { kind, cols: d[0] as usize, rows: rows as usize, at });
        }
        let align = f.int("general.alignment").unwrap_or(32);
        if align <= 0 || align > 1 << 20 {
            return Err(Error::Broken);
        }
        let data = r.at.next_multiple_of(align as u64);
        for t in f.tensors.values_mut() {
            let end = data.checked_add(t.at).and_then(|a| a.checked_add(t.row_bytes() as u64 * t.rows as u64));
            if end.is_none_or(|e| e > len) {
                return Err(Error::Broken);
            }
            t.at += data;
        }
        Ok(f)
    }

    pub fn int(&self, k: &str) -> Option<i64> {
        match self.meta.get(k)? {
            Val::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn float(&self, k: &str) -> Option<f32> {
        match self.meta.get(k)? {
            Val::Float(v) => Some(*v as f32),
            _ => None,
        }
    }
    pub fn bool(&self, k: &str) -> Option<bool> {
        match self.meta.get(k)? {
            Val::Bool(v) => Some(*v),
            _ => None,
        }
    }
    pub fn str(&self, k: &str) -> Option<&str> {
        match self.meta.get(k)? {
            Val::Str(v) => Some(v),
            _ => None,
        }
    }
}
