//! Lettura minima del device tree (FDT): quanta RAM c'è. Serve all'autoconfigurazione su ARM64
//! (QEMU virt, telefoni, schede). Solo lettura, nessuna allocazione; blob rotto → `None`.

const MAGIC: u32 = 0xd00d_feed;
const BEGIN: u32 = 1;
const END: u32 = 2;
const PROP: u32 = 3;
const NOP: u32 = 4;

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Byte totali del blob (dall'intestazione), per sapere quanto leggere.
pub fn total_size(head: &[u8]) -> Option<usize> {
    (be32(head, 0)? == MAGIC).then(|| be32(head, 4).map(|n| n as usize))?
}

/// Somma delle zone `reg` dei nodi `memory*` sotto la radice, in byte.
/// Celle di indirizzo e dimensione dalla radice (default 2 e 1, come da specifica).
pub fn ram_bytes(b: &[u8]) -> Option<u64> {
    if be32(b, 0)? != MAGIC {
        return None;
    }
    let (st, strs) = (be32(b, 8)? as usize, be32(b, 12)? as usize);
    let (mut ac, mut sc) = (2usize, 1usize);
    let (mut at, mut depth, mut in_mem, mut total) = (st, 0usize, false, 0u64);
    loop {
        let tok = be32(b, at)?;
        at += 4;
        match tok {
            BEGIN => {
                let name_end = at + b.get(at..)?.iter().position(|c| *c == 0)?;
                depth += 1;
                in_mem = depth == 2 && b[at..name_end].starts_with(b"memory");
                at = (name_end + 4) & !3;
            }
            PROP => {
                let (len, off) = (be32(b, at)? as usize, be32(b, at + 4)? as usize);
                let val = b.get(at + 8..at + 8 + len)?;
                let name = b.get(strs + off..)?;
                let name = &name[..name.iter().position(|c| *c == 0)?];
                let cell = |v: &[u8], i: usize| be32(v, i * 4).map(|x| x as u64);
                if depth == 1 && name == b"#address-cells" {
                    ac = cell(val, 0)?.min(4) as usize;
                } else if depth == 1 && name == b"#size-cells" {
                    sc = cell(val, 0)?.min(4) as usize;
                } else if in_mem && name == b"reg" && ac + sc > 0 {
                    for e in val.chunks_exact((ac + sc) * 4) {
                        total = total.checked_add((0..sc).try_fold(0u64, |s, i| Some(s << 32 | cell(e, ac + i)?))?)?;
                    }
                }
                at = (at + 8 + len + 3) & !3;
            }
            END => {
                depth = depth.checked_sub(1)?;
                in_mem = false;
            }
            NOP => {}
            _ => return (total > 0).then_some(total), // FDT_END o fine
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    /// Blob minimo: radice con celle 2/2 e `memory@40000000` da 256 MB + 256 MB.
    fn blob() -> Vec<u8> {
        let strs = b"#address-cells\0#size-cells\0reg\0";
        let mut s = Vec::new();
        let w = |s: &mut Vec<u8>, v: u32| s.extend_from_slice(&v.to_be_bytes());
        let prop = |s: &mut Vec<u8>, off: u32, val: &[u8]| {
            w(s, 3);
            w(s, val.len() as u32);
            w(s, off);
            s.extend_from_slice(val);
            while s.len() % 4 != 0 {
                s.push(0);
            }
        };
        w(&mut s, 1);
        s.extend_from_slice(&[0; 4]); // nome radice vuoto
        prop(&mut s, 0, &2u32.to_be_bytes());
        prop(&mut s, 15, &2u32.to_be_bytes());
        w(&mut s, 1);
        s.extend_from_slice(b"memory@40000000\0");
        let mut reg = Vec::new();
        for (base, size) in [(0x4000_0000u64, 256u64 << 20), (0x8000_0000, 256 << 20)] {
            reg.extend_from_slice(&base.to_be_bytes());
            reg.extend_from_slice(&size.to_be_bytes());
        }
        prop(&mut s, 27, &reg);
        w(&mut s, 2);
        w(&mut s, 2);
        w(&mut s, 9);
        let st = 40u32;
        let so = st + s.len() as u32;
        let mut b = Vec::new();
        for v in [super::MAGIC, so + strs.len() as u32, st, so, 0, 17, 16, 0, strs.len() as u32, s.len() as u32] {
            w(&mut b, v);
        }
        b.extend_from_slice(&s);
        b.extend_from_slice(strs);
        b
    }

    #[test]
    fn ram_da_device_tree() {
        let b = blob();
        assert_eq!(super::total_size(&b), Some(b.len()));
        assert_eq!(super::ram_bytes(&b), Some(512 << 20));
        assert_eq!(super::ram_bytes(&b[..20]), None);
        assert_eq!(super::ram_bytes(&[0; 64]), None);
    }
}
