//! Manopole dello storage per il profilo macchina (docs/machine-profile.md): varianti finite,
//! la variante 0 è la base sicura. Si registrano nel `Tuner` di `haiku-profile`, che ha al
//! massimo 4 varianti per manopola.

use crate::{Info, Tuning};

/// Profondità di coda provate.
pub const DEPTHS: [u8; 4] = [1, 4, 16, 32];
/// Dimensioni di richiesta provate, in KB.
pub const SIZES_KB: [u32; 4] = [4, 16, 64, 128];

/// Varianti utili per un disco: solo quelle entro i suoi limiti (almeno la base).
pub fn depth_variants(info: &Info) -> u8 {
    DEPTHS.iter().filter(|d| **d <= info.max_depth.max(1)).count().max(1) as u8
}

pub fn size_variants(info: &Info) -> u8 {
    let min = info.sector_size.max(512);
    SIZES_KB.iter().filter(|k| *k * 1024 <= info.max_req.max(min) && *k * 1024 >= min).count().max(1) as u8
}

/// Regolazione dalle varianti scelte, limitata al disco.
pub fn tuning(info: &Info, depth_v: u8, size_v: u8) -> Tuning {
    let d = DEPTHS[(depth_v as usize).min(3)];
    let k = SIZES_KB[(size_v as usize).min(3)];
    info.clamp(Tuning { depth: d, req_bytes: k * 1024 })
}

/// Velocità in decimi di MB/s (MB = 2^20 byte) per `bytes` in `us` microsecondi.
pub fn mb10_per_s(bytes: u64, us: u64) -> u64 {
    if us == 0 {
        return 0;
    }
    (bytes as u128 * 10 * 1_000_000 / (us as u128 * (1 << 20))) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Text};

    fn info(kind: Kind, depth: u8, req: u32, ss: u32) -> Info {
        Info { kind, sectors: 1 << 20, sector_size: ss, max_depth: depth, max_req: req, model: Text::empty(), serial: Text::empty(), rotational: None, trim: false, trim_zeroes: false }
    }

    #[test]
    fn varianti_entro_i_limiti() {
        let ide = info(Kind::Ide, 1, 512, 512);
        assert_eq!((depth_variants(&ide), size_variants(&ide)), (1, 1));
        let ahci = info(Kind::Ahci, 32, 1 << 20, 512);
        assert_eq!((depth_variants(&ahci), size_variants(&ahci)), (4, 4));
        let nvme = info(Kind::Nvme, 15, 64 * 1024, 512);
        assert_eq!((depth_variants(&nvme), size_variants(&nvme)), (2, 3));
        // Settore da 4 KB: la base da 4 KB resta valida.
        assert_eq!(size_variants(&info(Kind::Nvme, 1, 128 * 1024, 4096)), 4);
    }

    #[test]
    fn regolazione_da_varianti() {
        let a = info(Kind::Ahci, 32, 1 << 20, 512);
        assert_eq!(tuning(&a, 0, 0), Tuning::BASE);
        assert_eq!(tuning(&a, 3, 3), Tuning { depth: 32, req_bytes: 128 * 1024 });
        let n = info(Kind::Nvme, 15, 64 * 1024, 512);
        assert_eq!(tuning(&n, 3, 3), Tuning { depth: 15, req_bytes: 64 * 1024 });
        // IDE: la richiesta resta di un settore.
        assert_eq!(tuning(&info(Kind::Ide, 1, 512, 512), 0, 0), Tuning { depth: 1, req_bytes: 512 });
    }

    #[test]
    fn velocita() {
        assert_eq!(mb10_per_s(8 << 20, 1_000_000), 80);
        assert_eq!(mb10_per_s(1 << 20, 3_000_000), 3);
        assert_eq!(mb10_per_s(1, 0), 0);
    }
}
