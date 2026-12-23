//! Sandbox del firmware originale (docs/firmware-sandbox.md, tipo A).
//!
//! I blob arrivano col modulo GRUB "nvfw" (tar ustar di `firmware/`, file non modificati, quelli AMD
//! compressi, con la loro licenza accanto), copiato dal loader a 48 MB e tenuto fuori dall'allocatore.
//! Elenco chiuso: ogni file ha driver, misura e impronta BLAKE2s-256. Solo il suo driver lo
//! riceve, in sola lettura (`&[u8]`); la CPU non lo esegue mai, lo copia nel dispositivo (GPU, scheda Wi-Fi) e basta.

use alloc::format;
use alloc::string::String;

use blake2::{Blake2s256, Digest};

pub const NVIDIA: &str = "gpu-nvidia";
pub const AMD: &str = "gpu-amd";
const AR: &str = crate::ar9271::DRIVER;
const IW: &str = crate::iwlwifi::DRIVER;
const RT: &str = crate::rtw89::DRIVER;

/// (driver, percorso nella sua cartella, byte, BLAKE2s-256). Fonte: linux-firmware; per NVIDIA i file
/// veri dietro i collegamenti `nvidia/gp106/...` di `WHENCE` (vedi docs/gpu-nvidia.md).
const LIST: [(&str, &str, usize, &str); 27] = [
    // Una famiglia di schede per archivio (firmware/amdgpu/SOURCE.md).
    (AMD, "navi10.tar.gz", 307140, "7e4faa21694f950bda53b97acff193e7cdcf606bb0f131098eb231d9bf93ac01"),
    (AMD, "navi12.tar.gz", 323724, "5160534354396e5633788c606b9225e1e892d2ff06dba82f2dd4c6976108b357"),
    (AMD, "navi14.tar.gz", 373534, "cc7378eb4c151ea111047000192f38ccc8ae31e84bd9bf7ae1f49d912c2ec21a"),
    // Firmware chiuso di Realtek per RTL8852BE, da linux-firmware (firmware/rtw89/SOURCE.md).
    (RT, "rtw8852b_fw-2.bin", 1594394, "f4cf98f5207926f7e300928dcbbf222dcae3070b735768d488b2c658d7351fee"),
    // Firmware chiuso di Intel per AX200, AX201 e AX210, da linux-firmware (firmware/iwlwifi/SOURCE.md).
    (IW, "iwlwifi-cc-a0-77.ucode", 1368100, "adecf9ded0175a8a91ac3172db167059f8cac0e483fe1df150cfd4bdeac7cfdc"),
    (IW, "iwlwifi-QuZ-a0-hr-b0-77.ucode", 1406720, "536d8a81924b9079a9fdf645e5c1313b3e4b6ee63e20be3328ba2a729f20ad85"),
    (IW, "iwlwifi-ty-a0-gf-a0-77.ucode", 1594276, "d34502535929b09e568f251bbea5fbb032defa79794970db12f42a69df9cab5e"),
    (IW, "iwlwifi-ty-a0-gf-a0.pnvm", 55020, "73c6a20771c0b8f5026a9d491ef336f7e305316a45b945bd926d3d553567b3b2"),
    // Firmware aperto della chiavetta Wi-Fi: pacchetto Debian firmware-ath9k-htc (firmware/ath9k_htc/SOURCE.md).
    (AR, "htc_9271-1.4.0.fw", 51008, "01777093f836f926db007792a8a54b9f1266022f6bd1021e2d541e35680e150b"),
    (NVIDIA, "gm200/gr/fecs_bl.bin", 576, "37c95ed4c0833e203e8f801bd4497c1d347d572dd04d681de6a1fcb4800b4ffd"),
    (NVIDIA, "gm200/gr/gpccs_bl.bin", 576, "a18dab9e2ffebb7a599e0970ce64d886ff89cc75119d525f516362f94073a548"),
    (NVIDIA, "gp102/acr/bl.bin", 1280, "43952cb09daae998ffa40b215960130b27000b50712c4b97c947a5b1233013d0"),
    (NVIDIA, "gp102/acr/ucode_load.bin", 17152, "19c1a42ff984729a0b5be59fa678350e18ca77eb81cf50deea908d365b89ad08"),
    (NVIDIA, "gp102/gr/fecs_inst.bin", 20927, "fd33e99a986e4fcfc9fb3b85dda08de88e45b7ee5391dfbe4b0ffef2367c0625"),
    (NVIDIA, "gp102/gr/gpccs_inst.bin", 13307, "1cbfd1c2ac1ab3713c0efd3562fe8056fb68894c27bdf680227d1999efeed003"),
    (NVIDIA, "gp102/gr/sw_bundle_init.bin", 7680, "3dbca01bf0c529a75953de5c123abe9abbb4c2e5169dd4e601528ae77a9a60e1"),
    (NVIDIA, "gp102/gr/sw_ctx.bin", 6216, "39add5e43270000b8c74b33f4fef956d784200d19d48a668852af0c2ec84bb94"),
    (NVIDIA, "gp102/gr/sw_method_init.bin", 12288, "c0b3006f84d8956af2655e0db46477f352dd0ef01b955568f788830e48d71539"),
    (NVIDIA, "gp102/gr/sw_nonctx.bin", 2496, "b2c527f5f4c385d1990edf79af8db7089f7de7dec4ef06830f9a7e0468b903cf"),
    (NVIDIA, "gp102/nvdec/scrubber.bin", 3840, "013abb25d07f5945c28dc9d3b3002b597b93b22365d688a48d8d129218871095"),
    (NVIDIA, "gp102/sec2/desc-1.bin", 656, "5fe23a67c17572c69c4e8298c429ca4cccf87c46fa168908f475fd5be5bd07f1"),
    (NVIDIA, "gp102/sec2/image-1.bin", 109568, "2aacee56732287a6b4876cf9d2843df72f43109f9ebd51fcf95b6168beec7998"),
    (NVIDIA, "gp102/sec2/sig-1.bin", 192, "adc6c5e04a9cbee7e9ff4e5374777a196211a7fbed95127bb8630c9e5f074933"),
    (NVIDIA, "gp106/gr/fecs_data.bin", 2256, "e0337258d5a87724371c7ebf7bb3e9aa64f7c6c881385e6ffca1f76528fd58de"),
    (NVIDIA, "gp106/gr/fecs_sig.bin", 192, "969fcc6f389c1cdf7494d85a773bada9b57dbe56ad53b1787c3d4668e0b88762"),
    (NVIDIA, "gp106/gr/gpccs_data.bin", 1832, "abf57dd5adc57bea429715aa7bf155e4d4832c305637a9810a02431c06886c21"),
    (NVIDIA, "gp106/gr/gpccs_sig.bin", 192, "f16db4d7abeff7a14ded71f76a9ae1a5b4a1bce698c0216c126e293b3c27e7a4"),
];

fn archive() -> Option<&'static [u8]> {
    let (base, len) = crate::mem::fw_module()?;
    // SAFETY: zona copiata dal loader e tolta all'allocatore (`mem::init_phys`): nessuno ci scrive.
    Some(unsafe { core::slice::from_raw_parts(base as *const u8, len) })
}

/// Contenuto del file `name` nel tar (ustar, solo il campo nome da 100 byte, file regolari).
pub fn find<'a>(tar: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let mut o = 0;
    while o + 512 <= tar.len() && tar[o] != 0 {
        let h = &tar[o..o + 512];
        let nm = &h[..h[..100].iter().position(|&c| c == 0).unwrap_or(100)];
        let size = h[124..136].iter().filter(|c| (b'0'..=b'7').contains(c)).fold(0usize, |n, &c| n.saturating_mul(8) + (c - b'0') as usize);
        let data = tar.get(o + 512..(o + 512).checked_add(size)?)?;
        if matches!(h[156], b'0' | 0) && nm == name.as_bytes() {
            return Some(data);
        }
        o += 512 + size.div_ceil(512) * 512;
    }
    None
}

/// Cartella del driver nel modulo e licenza che deve viaggiare con i suoi file.
fn dir(driver: &str) -> (&'static str, &'static str) {
    match driver {
        IW => ("iwlwifi", "LICENCE.iwlwifi-firmware"),
        RT => ("rtw89", "LICENCE.rtlwifi-firmware.txt"),
        NVIDIA => ("nvidia", "LICENCE.nvidia"),
        AMD => ("amdgpu", "LICENSE.amdgpu"),
        _ => ("ath9k_htc", "LICENCE.open-ath9k-htc-firmware"),
    }
}

/// Blob `path` (sotto la cartella del driver) per `driver`: in elenco, suo, con misura e impronta giuste.
pub fn get(driver: &str, path: &str) -> Result<&'static [u8], String> {
    let &(owner, _, size, hash) = LIST.iter().find(|e| e.1 == path).ok_or_else(|| format!("{}: non in elenco", path))?;
    if owner != driver {
        return Err(format!("{}: e' di {}, non di {}", path, owner, driver));
    }
    #[cfg(feature = "radio-test")]
    if driver == AR {
        // L'immagine di prova non passa da GRUB, che porta il modulo.
        return Ok(include_bytes!("../../../firmware/ath9k_htc/htc_9271-1.4.0.fw"));
    }
    let tar = archive().ok_or("modulo firmware assente")?;
    // Licenza: i blob si usano solo se la sua copia viaggia con loro.
    let (d, lic) = dir(driver);
    find(tar, &format!("{}/{}", d, lic)).ok_or_else(|| format!("{} assente nel modulo", lic))?;
    let b = find(tar, &format!("{}/{}", d, path)).ok_or_else(|| format!("{}: assente nel modulo", path))?;
    if b.len() != size {
        return Err(format!("{}: {} byte invece di {}", path, b.len(), size));
    }
    let d = Blake2s256::digest(b);
    if !d.iter().zip(hash.as_bytes().chunks(2)).all(|(x, h)| format!("{:02x}", x).as_bytes() == h) {
        return Err(format!("{}: impronta BLAKE2s diversa", path));
    }
    Ok(b)
}
