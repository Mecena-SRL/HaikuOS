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

/// Controller degli interrupt ARM descritto dal device tree. Coppie (indirizzo per la CPU, byte).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gic {
    pub v3: bool,
    pub dist: (u64, u64),
    /// GICv2: l'interfaccia CPU. GICv3: le zone dei redistributori.
    pub cpu: [(u64, u64); 4],
    /// GICv3: passo tra redistributori, 0 = lo dice il registro TYPER.
    pub stride: u64,
}

const LEVELS: usize = 8;

/// Un nodo aperto: celle dei figli e la sua finestra `ranges` (`None` = i figli non stanno nello spazio della CPU).
#[derive(Clone, Copy, Default)]
struct Bus<'a> {
    ac: usize,
    sc: usize,
    ranges: Option<&'a [u8]>,
}

fn cells(b: &[u8], at: usize, n: usize) -> Option<u64> {
    (0..n).try_fold(0u64, |v, i| Some(v << 32 | be32(b, 4 * (at + i))? as u64))
}

/// Indirizzo `a` di un figlio del nodo `up.last()`, visto dalla CPU: risale i `ranges` fino alla radice.
fn translate(up: &[Bus], mut a: u64) -> Option<u64> {
    for w in up.windows(2).rev() {
        let (parent, b) = (w[0], w[1]);
        let r = b.ranges?;
        if r.is_empty() {
            continue;
        }
        a = r.chunks_exact(4 * (b.ac + parent.ac + b.sc)).find_map(|e| {
            let (from, to, len) = (cells(e, 0, b.ac)?, cells(e, b.ac, parent.ac)?, cells(e, b.ac + parent.ac, b.sc)?);
            a.checked_sub(from).filter(|o| *o < len).and_then(|o| to.checked_add(o))
        })?;
    }
    Some(a)
}

/// Il primo GICv2 o GICv3 del blob (`arm,gic-v3`, `arm,gic-400`, `arm,cortex-a15-gic`, …).
pub fn gic(b: &[u8]) -> Option<Gic> {
    if be32(b, 0)? != MAGIC {
        return None;
    }
    let (mut at, strs) = (be32(b, 8)? as usize, be32(b, 12)? as usize);
    let mut up = [Bus::default(); LEVELS];
    let mut depth = 0usize;
    // Del nodo aperto: versione, `reg`, zone e passo dei redistributori.
    let (mut v3, mut reg, mut zones, mut stride) = (None, None::<&[u8]>, 1usize, 0u64);
    loop {
        let tok = be32(b, at)?;
        at += 4;
        // Le proprietà vengono prima dei figli: a un inizio o una fine il nodo aperto è completo.
        if matches!(tok, BEGIN | END) {
            if let (Some(v3), Some(reg), true) = (v3, reg, (2..=LEVELS).contains(&depth)) {
                let bus = up[depth - 2];
                let one = |i: usize| {
                    let i = i * (bus.ac + bus.sc);
                    Some((translate(&up[..depth - 1], cells(reg, i, bus.ac)?)?, cells(reg, i + bus.ac, bus.sc)?))
                };
                let mut g = Gic { v3, dist: one(0)?, stride, ..Gic::default() };
                for (i, c) in g.cpu.iter_mut().enumerate().take(if v3 { zones } else { 1 }) {
                    *c = one(1 + i)?;
                }
                return Some(g);
            }
            (v3, reg, zones, stride) = (None, None, 1, 0);
        }
        match tok {
            BEGIN => {
                at = (at + b.get(at..)?.iter().position(|c| *c == 0)? + 4) & !3;
                if depth < LEVELS {
                    up[depth] = Bus { ac: 2, sc: 1, ranges: None };
                }
                depth += 1;
            }
            PROP => {
                let (len, off) = (be32(b, at)? as usize, be32(b, at + 4)? as usize);
                let val = b.get(at + 8..(at + 8).checked_add(len)?)?;
                let name = b.get(strs.checked_add(off)?..)?;
                let name = &name[..name.iter().position(|c| *c == 0)?];
                if let Some(bus) = depth.checked_sub(1).and_then(|d| up.get_mut(d)) {
                    match name {
                        b"#address-cells" => bus.ac = (be32(val, 0)? as usize).clamp(1, 2),
                        b"#size-cells" => bus.sc = (be32(val, 0)? as usize).min(2),
                        b"ranges" => bus.ranges = Some(val),
                        _ => {}
                    }
                }
                match name {
                    b"compatible" => {
                        v3 = val.split(|c| *c == 0).find_map(|c| match c {
                            b"arm,gic-v3" => Some(true),
                            b"arm,gic-400" | b"arm,cortex-a15-gic" | b"arm,cortex-a9-gic" | b"arm,cortex-a7-gic" | b"qcom,msm-qgic2" => Some(false),
                            _ => None,
                        })
                    }
                    b"reg" => reg = Some(val),
                    b"#redistributor-regions" => zones = (be32(val, 0)? as usize).clamp(1, 4),
                    b"redistributor-stride" => stride = cells(val, 0, val.len() / 4)?,
                    _ => {}
                }
                at = (at + 8 + len + 3) & !3;
            }
            END => depth = depth.checked_sub(1)?,
            NOP => {}
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    /// Nodi in testo: `+nome`, `-`, oppure proprietà con le sue celle.
    fn tree(items: &[(&str, &[u32])], compatible: &str) -> Vec<u8> {
        let (mut s, mut names) = (Vec::new(), Vec::new());
        let w = |s: &mut Vec<u8>, v: u32| s.extend_from_slice(&v.to_be_bytes());
        for (n, v) in items {
            if let Some(n) = n.strip_prefix('+') {
                w(&mut s, 1);
                s.extend_from_slice(n.as_bytes());
                s.push(0);
            } else if *n == "-" {
                w(&mut s, 2);
            } else {
                let val: Vec<u8> = if *n == "compatible" { [compatible.as_bytes(), b"\0"].concat() } else { v.iter().flat_map(|c| c.to_be_bytes()).collect() };
                w(&mut s, 3);
                w(&mut s, val.len() as u32);
                w(&mut s, names.len() as u32);
                names.extend_from_slice(n.as_bytes());
                names.push(0);
                s.extend_from_slice(&val);
            }
            s.resize(s.len().next_multiple_of(4), 0);
        }
        w(&mut s, 9);
        let mut b = Vec::new();
        let so = 40 + s.len() as u32;
        for v in [super::MAGIC, so + names.len() as u32, 40, so, 0, 17, 16, 0, names.len() as u32, s.len() as u32] {
            w(&mut b, v);
        }
        [b, s, names].concat()
    }

    #[test]
    fn gic_di_qemu() {
        let t: [(&str, &[u32]); 9] = [
            ("+", &[]), ("#address-cells", &[2]), ("#size-cells", &[2]),
            ("+intc@8000000", &[]), ("reg", &[0, 0x800_0000, 0, 0x1_0000, 0, 0x80A_0000, 0, 0xF6_0000]), ("compatible", &[]), ("ranges", &[]),
            ("-", &[]), ("-", &[]),
        ];
        let b = tree(&t, "arm,gic-v3");
        let g = super::gic(&b).unwrap();
        assert_eq!((g.v3, g.dist, g.cpu[0], g.cpu[1]), (true, (0x800_0000, 0x1_0000), (0x80A_0000, 0xF6_0000), (0, 0)));
        assert!(!super::gic(&tree(&t, "arm,cortex-a15-gic")).unwrap().v3);
        assert_eq!(super::gic(&tree(&t, "arm,pl011")), None);
        // Blob tagliato in ogni punto: niente panico.
        for n in 0..b.len() {
            let _ = super::gic(&b[..n]);
        }
    }

    #[test]
    fn gic_dietro_un_bus() {
        // Bus a 32 bit spostato di 0xF_0000_0000, due zone di redistributori.
        let t: [(&str, &[u32]); 14] = [
            ("+", &[]), ("#address-cells", &[2]), ("#size-cells", &[2]),
            ("+soc", &[]), ("#address-cells", &[1]), ("#size-cells", &[1]), ("ranges", &[0, 0xF, 0, 0x1000_0000]),
            ("+gic", &[]), ("compatible", &[]), ("#redistributor-regions", &[2]), ("redistributor-stride", &[0, 0x4_0000]),
            ("reg", &[0x10_0000, 0x1_0000, 0x20_0000, 0x8_0000, 0x40_0000, 0x8_0000]),
            ("-", &[]), ("-", &[]),
        ];
        let g = super::gic(&tree(&t, "arm,gic-v3")).unwrap();
        assert_eq!((g.dist.0, g.cpu[0].0, g.cpu[1], g.stride), (0xF_0010_0000, 0xF_0020_0000, (0xF_0040_0000, 0x8_0000), 0x4_0000));
    }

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
