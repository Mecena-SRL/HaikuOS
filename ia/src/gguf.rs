//! Lettore di file GGUF: non copia i pesi, li indica.
use alloc::{collections::BTreeMap, vec::Vec};

#[derive(Debug)]
pub enum Value<'a> {
    Int(i64),
    Float(f32),
    Str(&'a str),
    Array(Vec<Value<'a>>),
}

pub struct Tensor<'a> {
    pub kind: u32,
    /// Lunghezza di una riga (`ne0`) e numero di righe.
    pub cols: usize,
    pub rows: usize,
    pub data: &'a [u8],
}

pub struct Gguf<'a> {
    pub kv: BTreeMap<&'a str, Value<'a>>,
    pub tensors: BTreeMap<&'a str, Tensor<'a>>,
}

struct Reader<'a>(&'a [u8], usize);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.0.get(self.1..self.1.checked_add(n)?)?;
        self.1 += n;
        Some(s)
    }
    fn le<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }
    fn u32(&mut self) -> Option<u32> {
        self.le().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.le().map(u64::from_le_bytes)
    }
    fn str(&mut self) -> Option<&'a str> {
        let n = self.u64()? as usize;
        core::str::from_utf8(self.take(n)?).ok()
    }
    fn value(&mut self, t: u32, depth: u32) -> Option<Value<'a>> {
        use Value::*;
        Some(match t {
            0 | 7 => Int(self.le::<1>()?[0] as i64),
            1 => Int(i8::from_le_bytes(self.le()?) as i64),
            2 => Int(u16::from_le_bytes(self.le()?) as i64),
            3 => Int(i16::from_le_bytes(self.le()?) as i64),
            4 => Int(self.u32()? as i64),
            5 => Int(i32::from_le_bytes(self.le()?) as i64),
            6 => Float(f32::from_le_bytes(self.le()?)),
            8 => Str(self.str()?),
            9 if depth == 0 => {
                let (t, n) = (self.u32()?, self.u64()?);
                let mut v = Vec::new();
                for _ in 0..n {
                    v.push(self.value(t, 1)?);
                }
                Array(v)
            }
            10 | 11 => Int(self.u64()? as i64),
            12 => Float(f64::from_le_bytes(self.le()?) as f32),
            _ => return None,
        })
    }
}

impl<'a> Gguf<'a> {
    /// `None` se il file è rotto, tagliato o di un formato che non si conosce.
    pub fn parse(file: &'a [u8]) -> Option<Self> {
        let mut r = Reader(file, 0);
        if r.take(4)? != b"GGUF" || r.u32()? < 2 {
            return None;
        }
        let (nt, nk) = (r.u64()?, r.u64()?);
        let mut kv = BTreeMap::new();
        for _ in 0..nk {
            let (k, t) = (r.str()?, r.u32()?);
            kv.insert(k, r.value(t, 0)?);
        }
        let mut heads = Vec::new();
        for _ in 0..nt {
            let (name, nd) = (r.str()?, r.u32()?);
            let mut d = [1usize; 4];
            for i in 0..nd as usize {
                *d.get_mut(i)? = r.u64()? as usize;
            }
            let (kind, off) = (r.u32()?, r.u64()? as usize);
            heads.push((name, kind, d, off));
        }
        let align = match kv.get("general.alignment") {
            Some(Value::Int(a)) if *a > 0 => *a as usize,
            _ => 32,
        };
        let base = r.1.next_multiple_of(align);
        let mut tensors = BTreeMap::new();
        for (name, kind, d, off) in heads {
            let rows = d[1].checked_mul(d[2])?.checked_mul(d[3])?;
            let len = crate::quant::row_bytes(kind, d[0])?.checked_mul(rows)?;
            let start = base.checked_add(off)?;
            let data = file.get(start..start.checked_add(len)?)?;
            tensors.insert(name, Tensor { kind, cols: d[0], rows, data });
        }
        Some(Gguf { kv, tensors })
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        match self.kv.get(key)? {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn float(&self, key: &str) -> Option<f32> {
        match self.kv.get(key)? {
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }
    pub fn str(&self, key: &str) -> Option<&'a str> {
        match self.kv.get(key)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn array(&self, key: &str) -> Option<&[Value<'a>]> {
        match self.kv.get(key)? {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
}
