//! PDF protetti (gestore «Standard»): RC4 40/128, AES-128 e AES-256 (revisioni 2-6).
use crate::obj::{get, Dict, Obj};
use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use alloc::rc::Rc;
use alloc::vec::Vec;
use md5::{Digest, Md5};
use sha2::{Sha256, Sha384, Sha512};

const PAD: [u8; 32] =
    [0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A];

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Rc4,
    Aes128,
    Aes256,
}

pub struct Crypt {
    key: Vec<u8>,
    method: Method,
    /// Il dizionario di cifratura non si decifra.
    own: u32,
}

fn rc4(key: &[u8], data: &mut [u8]) {
    let mut s: [u8; 256] = core::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    for b in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        *b ^= s[s[i as usize].wrapping_add(s[j as usize]) as usize];
    }
}

fn cbc_decrypt(key: &[u8], iv: &[u8], data: &mut [u8]) {
    let mut prev: [u8; 16] = iv[..16].try_into().unwrap_or([0; 16]);
    let (a, b) = (aes::Aes128Dec::new_from_slice(key), aes::Aes256Dec::new_from_slice(key));
    for block in data.chunks_exact_mut(16) {
        let c: [u8; 16] = block.try_into().unwrap_or([0; 16]);
        let g = GenericArray::from_mut_slice(block);
        match (&a, &b) {
            (Ok(k), _) => k.decrypt_block(g),
            (_, Ok(k)) => k.decrypt_block(g),
            _ => return,
        }
        block.iter_mut().zip(prev).for_each(|(x, p)| *x ^= p);
        prev = c;
    }
}

/// Impronta della revisione 6 (ISO 32000-2, algoritmo 2.B).
fn hash6(pw: &[u8], salt: &[u8], extra: &[u8], r: i64) -> [u8; 32] {
    let mut k: Vec<u8> = Sha256::new().chain_update(pw).chain_update(salt).chain_update(extra).finalize().to_vec();
    let mut round = 0;
    while r >= 6 {
        let mut one = Vec::new();
        one.extend_from_slice(pw);
        one.extend_from_slice(&k);
        one.extend_from_slice(extra);
        let mut e = one.repeat(64);
        if let Ok(c) = aes::Aes128Enc::new_from_slice(&k[..16]) {
            let mut prev: [u8; 16] = k[16..32].try_into().unwrap_or([0; 16]);
            for block in e.chunks_exact_mut(16) {
                block.iter_mut().zip(prev).for_each(|(x, p)| *x ^= p);
                c.encrypt_block(GenericArray::from_mut_slice(block));
                prev.copy_from_slice(block);
            }
        }
        k = match e[..16].iter().map(|&b| b as u32).sum::<u32>() % 3 {
            0 => Sha256::digest(&e).to_vec(),
            1 => Sha384::digest(&e).to_vec(),
            _ => Sha512::digest(&e).to_vec(),
        };
        round += 1;
        if round >= 64 && *e.last().unwrap_or(&0) as u32 + 32 <= round {
            break;
        }
    }
    k[..32].try_into().unwrap_or([0; 32])
}

impl Crypt {
    pub fn new(d: &Dict, id: &[u8], password: &[u8], own: u32) -> Option<Crypt> {
        if get(d, "Filter").name() != b"Standard" {
            return None;
        }
        let (v, r) = (get(d, "V").int(), get(d, "R").int());
        let (o, u) = (get(d, "O").str(), get(d, "U").str());
        if v == 5 {
            let pw = &password[..password.len().min(127)];
            if u.len() < 48 || o.len() < 48 {
                return None;
            }
            // Password di chi apre, poi quella del proprietario.
            let (seed, salt, enc, extra): (_, _, _, &[u8]) = if hash6(pw, &u[32..40], &[], r) == u[..32] {
                (pw, &u[40..48], get(d, "UE").str(), &[])
            } else if hash6(pw, &o[32..40], &u[..48], r) == o[..32] {
                (pw, &o[40..48], get(d, "OE").str(), &u[..48])
            } else {
                return None;
            };
            let k = hash6(seed, salt, extra, r);
            let mut key = enc.get(..32)?.to_vec();
            cbc_decrypt(&k, &[0; 16], &mut key);
            return Some(Crypt { key, method: Method::Aes256, own });
        }
        let n = if v == 1 { 5 } else { (get(d, "Length").num() as usize / 8).clamp(5, 16) };
        let cf = get(d, "CF").dict().map(|c| get(c, "StdCF").clone()).unwrap_or_default();
        let aes = v == 4 && cf.dict().is_some_and(|c| get(c, "CFM").name() == b"AESV2");
        let p = get(d, "P").num() as i64 as u32;
        let plain = matches!(get(d, "EncryptMetadata"), Obj::Bool(false));
        let file_key = |pw: &[u8]| {
            let mut h = Md5::new();
            h.update(&pw[..pw.len().min(32)]);
            h.update(&PAD[..32 - pw.len().min(32)]);
            h.update(&o[..o.len().min(32)]);
            h.update(p.to_le_bytes());
            h.update(id);
            if r >= 4 && plain {
                h.update([0xFF; 4]);
            }
            let mut k = h.finalize();
            if r >= 3 {
                for _ in 0..50 {
                    k = Md5::digest(&k[..n]);
                }
            }
            k[..n].to_vec()
        };
        let check = |key: &[u8]| {
            if r == 2 {
                let mut t = PAD.to_vec();
                rc4(key, &mut t);
                t == u
            } else {
                let mut t = Md5::new().chain_update(PAD).chain_update(id).finalize().to_vec();
                for i in 0..20u8 {
                    rc4(&key.iter().map(|b| b ^ i).collect::<Vec<_>>(), &mut t);
                }
                u.get(..16) == Some(&t[..16])
            }
        };
        let mut key = file_key(password);
        if !check(&key) {
            // Password del proprietario: da `O` si ricava quella di chi apre.
            let mut h = Md5::new().chain_update(&password[..password.len().min(32)]).chain_update(&PAD[..32 - password.len().min(32)]).finalize();
            if r >= 3 {
                for _ in 0..50 {
                    h = Md5::digest(h);
                }
            }
            let ok = &h[..n];
            let mut user = o.to_vec();
            for i in (0..if r == 2 { 1 } else { 20u8 }).rev() {
                rc4(&ok.iter().map(|b| b ^ i).collect::<Vec<_>>(), &mut user);
            }
            key = file_key(&user);
            if !check(&key) {
                return None;
            }
        }
        Some(Crypt { key, method: if aes { Method::Aes128 } else { Method::Rc4 }, own })
    }

    pub fn decrypt(&self, data: &[u8], n: u32) -> Vec<u8> {
        if n == self.own {
            return data.to_vec();
        }
        let key = if self.method == Method::Aes256 {
            self.key.clone()
        } else {
            let mut h = Md5::new().chain_update(&self.key).chain_update(&n.to_le_bytes()[..3]).chain_update([0, 0]);
            if self.method == Method::Aes128 {
                h.update(b"sAlT");
            }
            h.finalize()[..(self.key.len() + 5).min(16)].to_vec()
        };
        if self.method == Method::Rc4 {
            let mut v = data.to_vec();
            rc4(&key, &mut v);
            return v;
        }
        if data.len() < 32 {
            return Vec::new();
        }
        let mut v = data[16..].to_vec();
        cbc_decrypt(&key, &data[..16], &mut v);
        let pad = *v.last().unwrap_or(&0) as usize;
        v.truncate(v.len().saturating_sub(pad.min(16)));
        v
    }

    /// Decifra le stringhe di un oggetto diretto.
    pub fn strings(&self, o: &mut Obj, n: u32) {
        match o {
            Obj::Str(s) => *s = Rc::new(self.decrypt(s, n)),
            Obj::Arr(a) => Rc::make_mut(a).iter_mut().for_each(|o| self.strings(o, n)),
            Obj::Dict(d) => Rc::make_mut(d).iter_mut().for_each(|e| self.strings(&mut e.1, n)),
            _ => {}
        }
    }
}
