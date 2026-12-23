//! Sandbox del firmware originale (docs/firmware-sandbox.md, tipo A).
//!
//! I blob arrivano col modulo GRUB "nvfw" (tar ustar di `firmware/`, file non modificati, quelli AMD
//! compressi, con la loro licenza accanto), copiato dal loader a 80 MB e tenuto fuori dall'allocatore. Sul
//! Nexus 7, il cui kernel usa questo stesso file, il tar sta dopo il kernel (`armv7/scripts/mkboot.py`).
//! Elenco chiuso: ogni file ha driver, misura e impronta BLAKE2s-256. Solo il suo driver lo
//! riceve, in sola lettura (`&[u8]`); la CPU non lo esegue mai, lo copia nel dispositivo (GPU, chiavetta) e basta.

use alloc::format;
use alloc::string::String;

use blake2::{Blake2s256, Digest};

pub const NVIDIA: &str = "gpu-nvidia";
pub const AMD: &str = "gpu-amd";
pub const ADRENO: &str = "gpu-adreno";
pub const AR: &str = "wifi-ar9271";

/// (driver, percorso nella sua cartella, byte, BLAKE2s-256). Fonte: linux-firmware; per NVIDIA i file
/// veri dietro i collegamenti `nvidia/gp10x/...` di `WHENCE`, uno solo di quelli uguali (vedi docs/gpu-nvidia.md).
const LIST: [(&str, &str, usize, &str); 49] = [
    // I due programmi della GPU del Nexus 7 (firmware/qcom/SOURCE.md).
    (ADRENO, "a300_pfp.fw", 1156, "da193316f3dd48a183ce81c6962e47e413255b2a6407c53c7b376e8ad996debf"),
    (ADRENO, "a300_pm4.fw", 9220, "255f951b62c0a821ae89ffc638c321eee5ddfdc8bc0b8fcaeea3c36e4808f6d7"),
    // Una famiglia di schede per archivio (firmware/amdgpu/SOURCE.md).
    (AMD, "navi10.tar.gz", 307140, "7e4faa21694f950bda53b97acff193e7cdcf606bb0f131098eb231d9bf93ac01"),
    (AMD, "navi12.tar.gz", 323724, "5160534354396e5633788c606b9225e1e892d2ff06dba82f2dd4c6976108b357"),
    (AMD, "navi14.tar.gz", 373534, "cc7378eb4c151ea111047000192f38ccc8ae31e84bd9bf7ae1f49d912c2ec21a"),
    // Firmware aperto della chiavetta Wi-Fi: pacchetto Debian firmware-ath9k-htc (firmware/ath9k_htc/SOURCE.md).
    (AR, "htc_9271-1.4.0.fw", 51008, "01777093f836f926db007792a8a54b9f1266022f6bd1021e2d541e35680e150b"),
    (NVIDIA, "gm200/gr/fecs_bl.bin", 576, "37c95ed4c0833e203e8f801bd4497c1d347d572dd04d681de6a1fcb4800b4ffd"),
    (NVIDIA, "gm200/gr/gpccs_bl.bin", 576, "a18dab9e2ffebb7a599e0970ce64d886ff89cc75119d525f516362f94073a548"),
    (NVIDIA, "gp102/acr/bl.bin", 1280, "43952cb09daae998ffa40b215960130b27000b50712c4b97c947a5b1233013d0"),
    (NVIDIA, "gp102/acr/ucode_load.bin", 17152, "19c1a42ff984729a0b5be59fa678350e18ca77eb81cf50deea908d365b89ad08"),
    (NVIDIA, "gp102/gr/fecs_data.bin", 2256, "c8816970af174a4f5f8d80339fc3cfc0125bdae8d3421d74f3409a9194279e62"),
    (NVIDIA, "gp102/gr/fecs_inst.bin", 20927, "fd33e99a986e4fcfc9fb3b85dda08de88e45b7ee5391dfbe4b0ffef2367c0625"),
    (NVIDIA, "gp102/gr/fecs_sig.bin", 192, "a966e2545136766571dea09aa168877b78068b10a236536978e0e96ab250bea4"),
    (NVIDIA, "gp102/gr/gpccs_data.bin", 1832, "1a5763297ee55fd4cc723e76e287ce15262ae4d9fc11ff64f9134739949b4ed1"),
    (NVIDIA, "gp102/gr/gpccs_inst.bin", 13307, "1cbfd1c2ac1ab3713c0efd3562fe8056fb68894c27bdf680227d1999efeed003"),
    (NVIDIA, "gp102/gr/gpccs_sig.bin", 192, "981957cd0b52f57b58682c57e7f1ff38c000c9c291288161fb73e8dc95dd917e"),
    (NVIDIA, "gp102/gr/sw_bundle_init.bin", 7680, "3dbca01bf0c529a75953de5c123abe9abbb4c2e5169dd4e601528ae77a9a60e1"),
    (NVIDIA, "gp102/gr/sw_ctx.bin", 6216, "39add5e43270000b8c74b33f4fef956d784200d19d48a668852af0c2ec84bb94"),
    (NVIDIA, "gp102/gr/sw_method_init.bin", 12288, "c0b3006f84d8956af2655e0db46477f352dd0ef01b955568f788830e48d71539"),
    (NVIDIA, "gp102/gr/sw_nonctx.bin", 2496, "b2c527f5f4c385d1990edf79af8db7089f7de7dec4ef06830f9a7e0468b903cf"),
    (NVIDIA, "gp102/nvdec/scrubber.bin", 3840, "013abb25d07f5945c28dc9d3b3002b597b93b22365d688a48d8d129218871095"),
    (NVIDIA, "gp102/sec2/desc-1.bin", 656, "5fe23a67c17572c69c4e8298c429ca4cccf87c46fa168908f475fd5be5bd07f1"),
    (NVIDIA, "gp102/sec2/image-1.bin", 109568, "2aacee56732287a6b4876cf9d2843df72f43109f9ebd51fcf95b6168beec7998"),
    (NVIDIA, "gp102/sec2/sig-1.bin", 192, "adc6c5e04a9cbee7e9ff4e5374777a196211a7fbed95127bb8630c9e5f074933"),
    (NVIDIA, "gp104/gr/fecs_data.bin", 2576, "b7508ddae1c35567e2b527bb94f33c39bcb5d81cc87df5b5b33ca36efb751607"),
    (NVIDIA, "gp104/gr/fecs_inst.bin", 22760, "02a13d57a40f5cbab0337cf3204ba12e1cec62ab29141a655858612188d735a2"),
    (NVIDIA, "gp104/gr/fecs_sig.bin", 192, "0fa393369a08717acb0127ccd0b86f8a132d81020672bc35ab73ce196ba12a77"),
    (NVIDIA, "gp104/gr/gpccs_data.bin", 1832, "6677ddbea50f4d62fd92fa233614ffe725272c709e48498daa29cbb048bd72c8"),
    (NVIDIA, "gp104/gr/gpccs_sig.bin", 192, "60664f45bac0a35282dc575154aee4fbfb6ab9dd436b21beb46b887da743a448"),
    (NVIDIA, "gp106/gr/fecs_data.bin", 2256, "e0337258d5a87724371c7ebf7bb3e9aa64f7c6c881385e6ffca1f76528fd58de"),
    (NVIDIA, "gp106/gr/fecs_sig.bin", 192, "969fcc6f389c1cdf7494d85a773bada9b57dbe56ad53b1787c3d4668e0b88762"),
    (NVIDIA, "gp106/gr/gpccs_data.bin", 1832, "abf57dd5adc57bea429715aa7bf155e4d4832c305637a9810a02431c06886c21"),
    (NVIDIA, "gp106/gr/gpccs_sig.bin", 192, "f16db4d7abeff7a14ded71f76a9ae1a5b4a1bce698c0216c126e293b3c27e7a4"),
    (NVIDIA, "gp107/gr/fecs_bl.bin", 576, "991184326bea2ad1613c4b49f3e5e8657f97cfee98ee14a7b413ba444ed4624c"),
    (NVIDIA, "gp107/gr/fecs_data.bin", 2756, "33aa4d49aab5d9017eaab5ff3b715cba412a77314da2127cc124b8aff33bec97"),
    (NVIDIA, "gp107/gr/fecs_inst.bin", 22879, "52e486ec0cf3a19439c64d54849db87a0e2c37452ac58b29a5851a1944b433b3"),
    (NVIDIA, "gp107/gr/fecs_sig.bin", 192, "c3411c772127c16216e2d0184887eb970388e1780bfdbd43bed5a5de1df11438"),
    (NVIDIA, "gp107/gr/gpccs_bl.bin", 576, "7907ccda17d2978119339834b9170571fba1b14a9e9f862a36745b2a70fbca92"),
    (NVIDIA, "gp107/gr/gpccs_data.bin", 2100, "a4152cbec419865177bb7c85b3fa4c7576c88344d6c86164e2da19d42f490d42"),
    (NVIDIA, "gp107/gr/gpccs_inst.bin", 12587, "3e78df90bfabc84fd44d3414ae19d8037dbbc94c21549d79672ed1cd8bae93ae"),
    (NVIDIA, "gp107/gr/gpccs_sig.bin", 192, "8de77580276114573ac4ed3792f26c359a345a019bdcc97cd1c2e8e0e00cdfdb"),
    (NVIDIA, "gp107/gr/sw_ctx.bin", 6000, "d4a728eb3c6fefad7b8abf7e49540e6c221508eb02524b671cdc33396c8351ad"),
    (NVIDIA, "gp107/gr/sw_nonctx.bin", 2496, "39d87115cb914368f5dab77ce5c7020179be0c0b436c15ce79ef0631fb545c2f"),
    (NVIDIA, "gp108/gr/fecs_data.bin", 2248, "72080762ca89878428ea4762f4eea4ceecbe738ad213056cef5479226283c708"),
    (NVIDIA, "gp108/gr/fecs_inst.bin", 21161, "29a37287179d5d3342947c20df36b6db439fd3f6f5176fa14ef423ca253a5fbb"),
    (NVIDIA, "gp108/gr/fecs_sig.bin", 192, "32774fb891b355166730a0d2a0823cf67277be459624f4889be9057a310511f6"),
    (NVIDIA, "gp108/gr/gpccs_data.bin", 2092, "58875da3fe090e081381a7d6a905aaeb9c33288da2e921b4612a51a66545b9a8"),
    (NVIDIA, "gp108/gr/gpccs_inst.bin", 13095, "c53be00c6d6bb632cbcc35891d22b303a0a327ecf148e1df44e2ca792f2d213c"),
    (NVIDIA, "gp108/gr/gpccs_sig.bin", 192, "a52bd9737ec7b048dd827b52ad7c735f7000b4edbcde209151b6a6e89f772018"),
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
        NVIDIA => ("nvidia", "LICENCE.nvidia"),
        AMD => ("amdgpu", "LICENSE.amdgpu"),
        ADRENO => ("qcom", "LICENSE.qcom"),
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
