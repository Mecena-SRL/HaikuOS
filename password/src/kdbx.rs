//! File di KeePass, KeePassXC e simili: **KDBX 4** (AES-256 o ChaCha20; Argon2d, Argon2id o AES-KDF;
//! gzip). Si legge ciò che scrivono loro; si scrive ChaCha20 + Argon2id, che loro aprono.
//! Il cestino e la cronologia del file non si importano.
use crate::totp::{base32, base64, Totp};
use crate::vault::{Field, Item, Kind};
use crate::Rand;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes256;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use chacha20::cipher::{KeyIvInit, StreamCipher};
use chacha20::ChaCha20;
use hmac::{Hmac, Mac};
use kintsugi::argon2::{argon2, Params};
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroize;

const SIG: [u8; 8] = [0x03, 0xd9, 0xa2, 0x9a, 0x67, 0xfb, 0x4b, 0xb5];
const AES: [u8; 16] = [0x31, 0xc1, 0xf2, 0xe6, 0xbf, 0x71, 0x43, 0x50, 0xbe, 0x58, 0x05, 0x21, 0x6a, 0xfc, 0x5a, 0xff];
const CHACHA: [u8; 16] = [0xd6, 0x03, 0x8a, 0x2b, 0x8b, 0x6f, 0x4c, 0xb5, 0xa5, 0x24, 0x33, 0x9a, 0x31, 0xdb, 0xb5, 0x9a];
const ARGON2D: [u8; 16] = [0xef, 0x63, 0x6d, 0xdf, 0x8c, 0x29, 0x44, 0x4b, 0x91, 0xf7, 0xa9, 0xa4, 0x03, 0xe3, 0x0a, 0x0c];
const ARGON2ID: [u8; 16] = [0x9e, 0x29, 0x8b, 0x19, 0x56, 0xdb, 0x47, 0x73, 0xb2, 0x3d, 0xfc, 0x3e, 0xc6, 0xf0, 0xa1, 0xe6];
const AESKDF: [u8; 16] = [0xc9, 0xd9, 0xf3, 0x9a, 0x62, 0x8a, 0x44, 0x60, 0xbf, 0x74, 0x0d, 0x08, 0xc1, 0x8a, 0x4f, 0xea];
/// XML più grande di così non è un portachiavi.
const MAX_XML: usize = 32 << 20;

#[derive(Debug, PartialEq)]
pub enum Error {
    /// Non è un KDBX 4 leggibile (versione 3 o file rotto).
    Format,
    /// Password sbagliata o file manomesso.
    Open,
    /// Chiede più memoria o giri di quanti ne possiamo dare.
    Heavy,
}

fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
    let (h, t) = b.split_at_checked(n).ok_or(Error::Format)?;
    *b = t;
    Ok(h)
}
fn num(b: &[u8]) -> u64 {
    b.iter().rev().take(8).fold(0, |n, &x| n << 8 | x as u64)
}
/// Campo `id u8 | lunghezza u32 | dati`.
fn tlv<'a>(b: &mut &'a [u8]) -> Result<(u8, &'a [u8]), Error> {
    let id = take(b, 1)?[0];
    let n = num(take(b, 4)?) as usize;
    Ok((id, take(b, n)?))
}
fn push_tlv(o: &mut Vec<u8>, id: u8, v: &[u8]) {
    o.push(id);
    o.extend((v.len() as u32).to_le_bytes());
    o.extend(v);
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("chiave di ogni lunghezza");
    parts.iter().for_each(|p| m.update(p));
    m.finalize().into_bytes().into()
}
fn block_key(base: &[u8], i: u64) -> [u8; 64] {
    Sha512::new().chain_update(i.to_le_bytes()).chain_update(base).finalize().into()
}

/// Parametri della derivazione (`VariantDictionary`): chiave → valore.
fn kdf(mut d: &[u8], password: &[u8]) -> Result<[u8; 32], Error> {
    take(&mut d, 2)?;
    let mut vars = Vec::new();
    while take(&mut d, 1)?[0] != 0 {
        let n = num(take(&mut d, 4)?) as usize;
        let k = take(&mut d, n)?;
        let n = num(take(&mut d, 4)?) as usize;
        vars.push((k, take(&mut d, n)?));
    }
    let get = |k: &str| vars.iter().find(|v| v.0 == k.as_bytes()).map(|v| v.1);
    let need = |k: &str| get(k).ok_or(Error::Format);
    let composite: [u8; 32] = Sha256::digest(Sha256::digest(password)).into();
    let uuid = need("$UUID")?;
    let mut out = composite;
    if uuid == AESKDF {
        let rounds = num(need("R")?);
        if rounds > 100_000_000 {
            return Err(Error::Heavy);
        }
        let c = Aes256::new_from_slice(need("S")?).map_err(|_| Error::Format)?;
        for half in out.chunks_exact_mut(16) {
            for _ in 0..rounds {
                c.encrypt_block(half.into());
            }
        }
        return Ok(Sha256::digest(out).into());
    }
    let y = if uuid == ARGON2D { 0 } else if uuid == ARGON2ID { 2 } else { return Err(Error::Format) };
    let small = |n: u64| u32::try_from(n).map_err(|_| Error::Heavy);
    let par = Params { t: small(num(need("I")?))?, m: small(num(need("M")?) / 1024)?, p: small(num(need("P")?))? };
    let par = par.check().map_err(|_| Error::Heavy)?;
    let salt = need("S")?;
    if num(need("V")?) != 0x13 || salt.len() < 8 {
        return Err(Error::Format);
    }
    argon2(y, &mut out, &composite, salt, get("K").unwrap_or(&[]), get("A").unwrap_or(&[]), par);
    Ok(out)
}

/// Chiave del cifrario e base delle HMAC.
fn keys(seed: &[u8], kdf_params: &[u8], password: &str) -> Result<([u8; 32], [u8; 64]), Error> {
    let mut t = kdf(kdf_params, password.as_bytes())?;
    let cipher = Sha256::new().chain_update(seed).chain_update(t).finalize().into();
    let base = Sha512::new().chain_update(seed).chain_update(t).chain_update([1]).finalize().into();
    t.zeroize();
    Ok((cipher, base))
}

/// AES-256-CBC in lettura, sul posto; toglie il riempimento PKCS#7.
fn cbc_open(key: &[u8; 32], iv: &[u8], data: &mut Vec<u8>) -> Result<(), Error> {
    let c = Aes256::new(key.into());
    let mut prev: [u8; 16] = iv.try_into().map_err(|_| Error::Format)?;
    if data.is_empty() || data.len() % 16 != 0 {
        return Err(Error::Format);
    }
    for b in data.chunks_exact_mut(16) {
        let ct: [u8; 16] = b.try_into().expect("16");
        c.decrypt_block(b.into());
        b.iter_mut().zip(prev).for_each(|(a, p)| *a ^= p);
        prev = ct;
    }
    let pad = *data.last().expect("non vuoto") as usize;
    if !(1..=16).contains(&pad) {
        return Err(Error::Format);
    }
    data.truncate(data.len() - pad);
    Ok(())
}

fn gunzip(d: &[u8]) -> Result<Vec<u8>, Error> {
    let mut b = d;
    let h = take(&mut b, 10)?;
    if h[..3] != [0x1f, 0x8b, 8] {
        return Err(Error::Format);
    }
    if h[3] & 4 != 0 {
        let n = num(take(&mut b, 2)?) as usize;
        take(&mut b, n)?;
    }
    for flag in [8, 16] {
        if h[3] & flag != 0 {
            while take(&mut b, 1)?[0] != 0 {}
        }
    }
    if h[3] & 2 != 0 {
        take(&mut b, 2)?;
    }
    miniz_oxide::inflate::decompress_to_vec_with_limit(b, MAX_XML).map_err(|_| Error::Format)
}

/// La chiave e il nonce dei valori protetti dentro l'XML.
fn inner_stream(key: &[u8]) -> ChaCha20 {
    let h = Sha512::digest(key);
    ChaCha20::new_from_slices(&h[..32], &h[32..44]).expect("32+12")
}

/// Le voci di un file KDBX 4; `now` in millisecondi.
pub fn open(file: &[u8], password: &str, now: u64, r: Rand) -> Result<Vec<Item>, Error> {
    let mut b = file;
    if take(&mut b, 8)? != SIG || num(take(&mut b, 4)?) >> 16 != 4 {
        return Err(Error::Format);
    }
    let (mut cipher, mut gzip, mut seed, mut iv, mut params) = (&[][..], false, &[][..], &[][..], &[][..]);
    loop {
        let (id, v) = tlv(&mut b)?;
        match id {
            0 => break,
            2 => cipher = v,
            3 => gzip = num(v) == 1,
            4 => seed = v,
            7 => iv = v,
            11 => params = v,
            _ => {}
        }
    }
    let header = &file[..file.len() - b.len()];
    if take(&mut b, 32)? != Sha256::digest(header).as_slice() {
        return Err(Error::Format);
    }
    let (mut key, base) = keys(seed, params, password)?;
    if take(&mut b, 32)? != hmac(&block_key(&base, u64::MAX), &[header]) {
        return Err(Error::Open);
    }
    let mut data = Vec::new();
    for i in 0u64.. {
        let tag = take(&mut b, 32)?;
        let len = take(&mut b, 4)?;
        let block = take(&mut b, num(len) as usize)?;
        if tag != hmac(&block_key(&base, i), &[&i.to_le_bytes(), len, block]) {
            return Err(Error::Open);
        }
        if block.is_empty() {
            break;
        }
        data.extend_from_slice(block);
    }
    if cipher == AES {
        cbc_open(&key, iv, &mut data)?;
    } else if cipher == CHACHA {
        ChaCha20::new_from_slices(&key, iv).map_err(|_| Error::Format)?.apply_keystream(&mut data);
    } else {
        return Err(Error::Format);
    }
    key.zeroize();
    if gzip {
        let plain = gunzip(&data);
        data.zeroize();
        data = plain?;
    }
    let mut b = &data[..];
    let (mut stream, mut id) = (0, &[][..]);
    loop {
        let (t, v) = tlv(&mut b)?;
        match t {
            0 => break,
            1 => stream = num(v),
            2 => id = v,
            _ => {}
        }
    }
    let items = match core::str::from_utf8(b) {
        // 3 = ChaCha20, l'unico che scrive KDBX 4.
        Ok(xml) if stream == 3 => Ok(parse(xml, &mut inner_stream(id), now, r)),
        _ => Err(Error::Format),
    };
    data.zeroize();
    items
}

fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.split('&');
    o.push_str(it.next().unwrap_or(""));
    for part in it {
        let Some((e, rest)) = part.split_once(';') else {
            o.push('&');
            o.push_str(part);
            continue;
        };
        let c = match e {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => e.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).or_else(|| e.strip_prefix('#').map(str::parse)).and_then(Result::ok).and_then(char::from_u32),
        };
        o.extend(c);
        o.push_str(rest);
    }
    o
}

/// Lettore XML quanto basta: apre, chiude, testo, attributo `Protected`.
fn parse(xml: &str, stream: &mut ChaCha20, now: u64, r: Rand) -> Vec<Item> {
    let mut stack: Vec<&str> = Vec::new();
    // UUID dei gruppi aperti; `bin` è il cestino.
    let mut groups: Vec<String> = Vec::new();
    let (mut bin, mut key, mut value) = (String::new(), String::new(), String::new());
    let mut entry: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    for seg in xml.split('<').skip(1) {
        let Some((tag, text)) = seg.split_once('>') else { continue };
        if tag.starts_with(['?', '!']) {
            continue;
        }
        let history = stack.contains(&"History");
        if let Some(name) = tag.strip_prefix('/') {
            match name {
                "String" if !history => entry.push((core::mem::take(&mut key), core::mem::take(&mut value))),
                "Group" => _ = groups.pop(),
                "Entry" if !history => {
                    if !groups.iter().any(|g| *g == bin) {
                        out.extend(item(&entry, now, r));
                    }
                    entry.iter_mut().for_each(|(_, v)| v.zeroize());
                    entry.clear();
                }
                _ => {}
            }
            stack.pop();
            continue;
        }
        let empty = tag.ends_with('/');
        let name = tag.split([' ', '/']).next().unwrap_or("");
        let mut t = unescape(text);
        if tag.contains("Protected=\"True\"") && !empty {
            // Il flusso avanza per ogni valore protetto, anche nella cronologia e nel cestino.
            let mut raw = base64(text.trim()).unwrap_or_default();
            stream.apply_keystream(&mut raw);
            t = String::from_utf8_lossy(&raw).into_owned();
            raw.zeroize();
        }
        match (name, stack.last().copied()) {
            ("RecycleBinUUID", _) => bin = t,
            ("Group", _) if !empty => groups.push(String::new()),
            ("UUID", Some("Group")) => groups.last_mut().into_iter().for_each(|g| g.clone_from(&t)),
            ("Key", Some("String")) if !history => key = t,
            ("Value", Some("String")) if !history => value = t,
            _ => {}
        }
        if !empty {
            stack.push(name);
        }
    }
    out
}

fn item(e: &[(String, String)], now: u64, r: Rand) -> Option<Item> {
    let get = |k: &str| e.iter().find(|x| x.0 == k).map(|x| x.1.as_str()).filter(|v| !v.is_empty());
    let kind = match get("HaikuKind") {
        Some("2") => Kind::Wifi,
        Some("3") => Kind::Passkey,
        Some("4") => Kind::Note,
        Some("5") => Kind::Card,
        _ if get("Password").is_none() && get("URL").is_none() && get("UserName").is_none() && get("otp").is_none() && get("TOTP Seed").is_none() => Kind::Note,
        _ => Kind::Login,
    };
    let mut f: Vec<(Field, Vec<u8>)> = Vec::new();
    let mut put = |k: Field, v: Option<Vec<u8>>| f.extend(v.filter(|v| !v.is_empty()).map(|v| (k, v)));
    let text = |k| get(k).map(|v| v.as_bytes().to_vec());
    let bin = |k| get(k).and_then(base64);
    put(Field::Title, text("Title"));
    put(Field::User, text("UserName"));
    put(Field::Secret, if kind == Kind::Passkey { bin("Password") } else { text("Password") });
    put(Field::Site, get("URL").map(|u| crate::csv::host(u).as_bytes().to_vec()));
    put(Field::Notes, text("Notes"));
    // KeePassXC: `otp` è un otpauth://; il vecchio modo di KeeOtp ha il segreto a parte.
    let otp = get("otp").and_then(Totp::parse).or_else(|| base32(get("TOTP Seed")?).map(Totp::new));
    put(Field::Totp, otp.map(|t| t.to_uri().into_bytes()));
    put(Field::CredId, bin("HaikuCredId"));
    put(Field::Handle, bin("HaikuHandle"));
    let mut id = [0u8; 16];
    r(&mut id);
    (!f.is_empty()).then_some(Item { kind, id, when: now, fields: f })
}

fn b64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &x)| n | (x as u32) << (16 - 8 * i));
        for i in 0..4 {
            o.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

fn escape(o: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '\r' => o.push_str("&#13;"),
            // I controlli non stanno in un XML.
            c if c < ' ' && !matches!(c, '\t' | '\n') => {}
            c => o.push(c),
        }
    }
}

/// XML delle voci, coi segreti cifrati nel flusso interno.
fn xml(items: &[Item], stream: &mut ChaCha20, r: Rand) -> String {
    let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<KeePassFile><Meta><Generator>HaikuOS Password</Generator></Meta><Root><Group>");
    let uuid = |o: &mut String, id: &[u8]| {
        o.push_str("<UUID>");
        o.push_str(&b64(id));
        o.push_str("</UUID>");
    };
    let mut gid = [0u8; 16];
    r(&mut gid);
    uuid(&mut o, &gid);
    o.push_str("<Name>Password</Name>");
    for it in items.iter().filter(|i| !matches!(i.kind, Kind::Gone | Kind::Group)) {
        o.push_str("<Entry>");
        uuid(&mut o, &it.id);
        let get = |f| it.get(f).map(|v| String::from_utf8_lossy(v).into_owned());
        let secret = if it.kind == Kind::Passkey { it.get(Field::Secret).map(b64) } else { get(Field::Secret) };
        let kind = (it.kind != Kind::Login).then(|| (it.kind as u8).to_string());
        let rows = [
            ("Title", get(Field::Title), false),
            ("UserName", get(Field::User), false),
            ("Password", secret, true),
            ("URL", get(Field::Site).map(|s| alloc::format!("https://{s}")), false),
            ("Notes", get(Field::Notes), false),
            ("otp", get(Field::Totp), true),
            ("HaikuKind", kind, false),
            ("HaikuCredId", it.get(Field::CredId).map(b64), false),
            ("HaikuHandle", it.get(Field::Handle).map(b64), false),
        ];
        for (k, v, protected) in rows {
            let Some(v) = v else { continue };
            o.push_str("<String><Key>");
            o.push_str(k);
            if protected {
                let mut raw = v.into_bytes();
                stream.apply_keystream(&mut raw);
                o.push_str("</Key><Value Protected=\"True\">");
                o.push_str(&b64(&raw));
            } else {
                o.push_str("</Key><Value>");
                escape(&mut o, &v);
            }
            o.push_str("</Value></String>");
        }
        o.push_str("</Entry>");
    }
    o.push_str("</Group></Root></KeePassFile>");
    o
}

/// File KDBX 4 cifrato con `password` (ChaCha20, Argon2id con `par`).
pub fn save(items: &[Item], password: &str, par: Params, r: Rand) -> Vec<u8> {
    let (mut seed, mut iv, mut salt, mut id) = ([0u8; 32], [0u8; 12], [0u8; 32], [0u8; 64]);
    r(&mut seed);
    r(&mut iv);
    r(&mut salt);
    r(&mut id);
    let mut vars = alloc::vec![0, 1];
    let mut var = |t: u8, k: &str, v: &[u8]| {
        vars.push(t);
        vars.extend((k.len() as u32).to_le_bytes());
        vars.extend(k.as_bytes());
        vars.extend((v.len() as u32).to_le_bytes());
        vars.extend(v);
    };
    var(0x42, "$UUID", &ARGON2ID);
    var(0x42, "S", &salt);
    var(0x04, "P", &par.p.to_le_bytes());
    var(0x05, "M", &(par.m as u64 * 1024).to_le_bytes());
    var(0x05, "I", &(par.t as u64).to_le_bytes());
    var(0x04, "V", &0x13u32.to_le_bytes());
    vars.push(0);
    let mut o = Vec::from(SIG);
    o.extend(0x0004_0000u32.to_le_bytes());
    push_tlv(&mut o, 2, &CHACHA);
    push_tlv(&mut o, 3, &0u32.to_le_bytes());
    push_tlv(&mut o, 4, &seed);
    push_tlv(&mut o, 7, &iv);
    push_tlv(&mut o, 11, &vars);
    push_tlv(&mut o, 0, b"\r\n\r\n");
    let (mut key, base) = keys(&seed, &vars, password).expect("parametri nostri");
    let header = o.clone();
    o.extend(Sha256::digest(&header));
    o.extend(hmac(&block_key(&base, u64::MAX), &[&header]));

    let mut data = Vec::new();
    push_tlv(&mut data, 1, &3u32.to_le_bytes());
    push_tlv(&mut data, 2, &id);
    push_tlv(&mut data, 0, &[]);
    let mut x = xml(items, &mut inner_stream(&id), r);
    data.extend(x.as_bytes());
    x.zeroize();
    ChaCha20::new_from_slices(&key, &iv).expect("32+12").apply_keystream(&mut data);
    key.zeroize();
    for (i, block) in [&data[..], &[]].into_iter().enumerate() {
        let (i, len) = (i as u64, (block.len() as u32).to_le_bytes());
        o.extend(hmac(&block_key(&base, i), &[&i.to_le_bytes(), &len, block]));
        o.extend(len);
        o.extend(block);
    }
    o
}
