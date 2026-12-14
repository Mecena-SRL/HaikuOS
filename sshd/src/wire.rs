//! Tipi di base del protocollo SSH (RFC 4251): numeri, stringhe, mpint.
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Default)]
pub struct W(pub Vec<u8>);

impl W {
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
        self
    }
    pub fn str(&mut self, v: &str) -> &mut Self {
        self.bytes(v.as_bytes())
    }
    /// Numero grande senza segno (K dello scambio di chiavi).
    pub fn mpint(&mut self, be: &[u8]) -> &mut Self {
        let s = be.iter().position(|b| *b != 0).map_or(&be[0..0], |i| &be[i..]);
        let pad = s.first().is_some_and(|b| b & 0x80 != 0);
        self.u32(s.len() as u32 + pad as u32);
        if pad {
            self.0.push(0);
        }
        self.0.extend_from_slice(s);
        self
    }
}

pub struct R<'a> {
    b: &'a [u8],
}

impl<'a> R<'a> {
    pub fn new(b: &'a [u8]) -> R<'a> {
        R { b }
    }
    pub fn rest(&self) -> &'a [u8] {
        self.b
    }
    pub fn u8(&mut self) -> Option<u8> {
        let (a, r) = self.b.split_first()?;
        self.b = r;
        Some(*a)
    }
    pub fn u32(&mut self) -> Option<u32> {
        let (a, r) = self.b.split_at_checked(4)?;
        self.b = r;
        Some(u32::from_be_bytes(a.try_into().ok()?))
    }
    pub fn u64(&mut self) -> Option<u64> {
        let (a, r) = self.b.split_at_checked(8)?;
        self.b = r;
        Some(u64::from_be_bytes(a.try_into().ok()?))
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        let (a, r) = self.b.split_at_checked(n)?;
        self.b = r;
        Some(a)
    }
    pub fn str(&mut self) -> Option<&'a str> {
        core::str::from_utf8(self.bytes()?).ok()
    }
    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.b = self.b.get(n..)?;
        Some(())
    }
}

/// Un nome appare in un elenco separato da virgole.
pub fn has(list: &str, name: &str) -> bool {
    list.split(',').any(|n| n == name)
}

pub fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}
