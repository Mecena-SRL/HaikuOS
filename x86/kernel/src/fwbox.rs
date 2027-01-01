//! Sandbox del firmware originale (docs/firmware-sandbox.md, tipo A).
//!
//! I blob arrivano col modulo GRUB "nvfw" (tar ustar di `firmware/`, file non modificati, quelli di GPU,
//! Bluetooth e DSP audio in archivi compressi, con la loro licenza accanto), copiato dal loader a 72 MB e tenuto fuori
//! dall'allocatore. Sul Nexus 7, il cui kernel usa questo stesso file, il tar sta dopo il kernel
//! (`armv7/scripts/mkboot.py`).
//! Elenco chiuso: ogni file ha driver, misura e impronta BLAKE2s-256. Solo il suo driver lo
//! riceve, in sola lettura (`&[u8]`); la CPU non lo esegue mai, lo copia nel dispositivo (GPU, radio) e basta.

use alloc::format;
use alloc::string::String;

use blake2::{Blake2s256, Digest};

pub const NVIDIA: &str = "gpu-nvidia";
pub const AMD: &str = "gpu-amd";
pub const ADRENO: &str = "gpu-adreno";
pub const AR: &str = "wifi-ar9271";
pub const BLUETOOTH: &str = "bluetooth";
pub const IW: &str = "wifi-iwlwifi";
pub const RT: &str = "wifi-rtw89";
pub const MT: &str = "wifi-mt7921";
pub const SOF: &str = "audio-sof";

/// (driver, percorso nella sua cartella, byte, BLAKE2s-256).
const LIST: [(&str, &str, usize, &str); 64] = [
    // I due programmi della GPU del Nexus 7 (firmware/qcom/SOURCE.md).
    (ADRENO, "a300_pfp.fw", 1156, "da193316f3dd48a183ce81c6962e47e413255b2a6407c53c7b376e8ad996debf"),
    (ADRENO, "a300_pm4.fw", 9220, "255f951b62c0a821ae89ffc638c321eee5ddfdc8bc0b8fcaeea3c36e4808f6d7"),
    // Una generazione di schede per archivio (firmware/amdgpu/SOURCE.md).
    (AMD, "gcn1.tar.lzma", 12416, "6489c24a9a227422c70d697cf268ff30a992ada27adc6ec61b991370a8294206"),
    (AMD, "gcn2.tar.lzma", 19283, "2622fa153c89d5d9513ac5ac213bfd591cb0ac1485f35197360d273edd724e3b"),
    (AMD, "gcn3.tar.lzma", 270114, "355704477a33b3246de2b098765e3cc41c21925663f222818f27c37c642a877e"),
    (AMD, "rdna1.tar.lzma", 372697, "cac38bd5dff6eb0ba2463b146f9b81f9e698972b9afa1f82bee6c657e7a4c438"),
    (AMD, "rdna2.tar.lzma", 666558, "e3278199c34fe7199fc5ad25cc1fc5fb5a8cf14f36c3898f39ffd6c5e137be2e"),
    (AMD, "vega.tar.lzma", 489081, "f1f9e58440a2a00a0b2559210935b20054bf0e3e5a39fb70a8e1c4fd8bdacb0c"),
    // Firmware aperto della chiavetta Wi-Fi: pacchetto Debian firmware-ath9k-htc (firmware/ath9k_htc/SOURCE.md).
    (AR, "htc_9271-1.4.0.fw", 51008, "01777093f836f926db007792a8a54b9f1266022f6bd1021e2d541e35680e150b"),
    // Wi-Fi: i file originali, che viaggiano negli archivi di `family` (firmware/iwlwifi/SOURCE.md, firmware/rtw89/SOURCE.md, firmware/mt7921/SOURCE.md).
    (MT, "WIFI_MT7961_patch_mcu_1_2_hdr.bin", 92192, "e090101dc92246b2eedbbcf160a6d47a0f7092626d54daf6fd14afc3e20b0ac1"),
    (MT, "WIFI_RAM_CODE_MT7961_1.bin", 888788, "b55b0b9251c7c186c94bb04d3752643562c6efe4030deda41eff512a18ad472e"),
    (MT, "WIFI_MT7922_patch_mcu_1_1_hdr.bin", 137632, "34079d97d9cf63599d0f6c35876bec798e06663dbb997a8b2dd94fe793caae5a"),
    (MT, "WIFI_RAM_CODE_MT7922_1.bin", 1234260, "7076bb469ee1f3e71a6ca2d60a99b12082c88e8dde1a1150fda7cd413b8c01eb"),
    (MT, "WIFI_MT7961_patch_mcu_1a_2_hdr.bin", 100384, "fb5c825d73caec45d50249bdfb1f3ed8d045071a06782afb314be66ab0889785"),
    (MT, "WIFI_RAM_CODE_MT7961_1a.bin", 802808, "cb342456d45ecc12fe085c0c9f2c52064f5d6f8b667dd79823ceab65857fd1af"),
    (MT, "WIFI_MT7902_patch_mcu_1_1_hdr.bin", 119328, "d60e8f193685fa0e2874b46478c4a3130ef97989acf4bca464a3dc18cd36bce3"),
    (MT, "WIFI_RAM_CODE_MT7902_1.bin", 716944, "efd07ba630b13eda7e17a7ac263c4e1969780af986194d2ea0d2c0904725563b"),
    (MT, "WIFI_MT7925_PATCH_MCU_1_1_hdr.bin", 197792, "6f43f4494665847a2cf7894f934945a76976c8e8b3b2dbfd10ab0d704afcefa8"),
    (MT, "WIFI_RAM_CODE_MT7925_1_1.bin", 1246968, "0f517de1af7550365524e9beed9a69fd2125f537187a59142383dafead6218bc"),
    (RT, "rtw8852b_fw-2.bin", 1594394, "f4cf98f5207926f7e300928dcbbf222dcae3070b735768d488b2c658d7351fee"),
    (RT, "rtw8852bt_fw.bin", 928458, "793225330e2d5789df5081a443ccaba573b5c98e80cad15ad29213c77ec11309"),
    (RT, "rtw8851b_fw-1.bin", 1408706, "44917049c11e346503f828cb14341b954450cdbfaca1709d4f02180383742405"),
    (IW, "iwlwifi-cc-a0-77.ucode", 1368100, "adecf9ded0175a8a91ac3172db167059f8cac0e483fe1df150cfd4bdeac7cfdc"),
    (IW, "iwlwifi-QuZ-a0-hr-b0-77.ucode", 1406720, "536d8a81924b9079a9fdf645e5c1313b3e4b6ee63e20be3328ba2a729f20ad85"),
    (IW, "iwlwifi-ty-a0-gf-a0-77.ucode", 1594276, "d34502535929b09e568f251bbea5fbb032defa79794970db12f42a69df9cab5e"),
    (IW, "iwlwifi-ty-a0-gf-a0.pnvm", 55020, "73c6a20771c0b8f5026a9d491ef336f7e305316a45b945bd926d3d553567b3b2"),
    (IW, "iwlwifi-Qu-b0-hr-b0-77.ucode", 1406576, "5bb6b98e0f3d93130365565b507e6282fca6570f9be3843394a5eeae848f881f"),
    (IW, "iwlwifi-Qu-c0-hr-b0-77.ucode", 1406592, "97f9093e61ffe98baf5dbc6d5fd54b41510821663855ded6e66fb059271f4a6c"),
    (IW, "iwlwifi-so-a0-gf-a0-72.ucode", 1560532, "5b646dcc4ca194b240b1d0ea10fe8bcd760c051094db7cc76991c8a20a37cd7a"),
    (IW, "iwlwifi-so-a0-gf-a0.pnvm", 55208, "9ac38320b94a80b059b7c253f6292cd229d37a0d69731036e348395e1c553e8a"),
    (IW, "iwlwifi-so-a0-hr-b0-72.ucode", 1470384, "ef1ed372fe370eebfa9b86525cfd0ef2d497cf63d94c0e1761720e3d1c74897e"),
    (IW, "iwlwifi-gl-c0-fm-c0-92.ucode", 1913128, "a83a91761f43970bd9e5036bf89102a58b3162caa533ddbdccced8dd2426cb83"),
    (IW, "iwlwifi-gl-c0-fm-c0.pnvm", 295036, "51069818f2e2a21fdd64019d5c65127afc14717e9c8beef209ffadbb63cd7fbe"),
    (IW, "iwlwifi-bz-b0-fm-c0-93.ucode", 1931432, "da8354ee6aa7d26e71468851fee764653dda1caedc1585d0329a00ac0653f7d5"),
    (IW, "iwlwifi-bz-b0-fm-c0.pnvm", 295356, "4015038995fe6b82b71d7040883be22a004b97e1494fa9e1e6e0c4cc0e9cacaf"),
    // I controller Bluetooth, una famiglia per archivio (firmware/bluetooth/SOURCE.md).
    (BLUETOOTH, "intel-7.tar.lzma", 80480, "09d3efde86938c389b4e6a883e9b7db2547d85fb85043ede2e0d4b87498c7c44"),
    (BLUETOOTH, "intel-8.tar.lzma", 508156, "0e7568b9b3ba3e11823acd0aa5779c4aba85750aef461f0dd40711c540c7060a"),
    (BLUETOOTH, "intel-9.tar.lzma", 691805, "5cdba34eed83f06032b40b84a72ced912abd8240180fd63f0b833082f4ab2b33"),
    (BLUETOOTH, "intel-ax200.tar.lzma", 516633, "d7a202b7e5e6f004b5146ef73eb8f0b528310d1c6a77ace2259d2277a01433bd"),
    (BLUETOOTH, "intel-ax210.tar.lzma", 996839, "fc43b6373fdbcd877e9021246fc4d2b9f60ba174503c8052013e7af9d66552f0"),
    (BLUETOOTH, "intel-be200.tar.lzma", 638286, "defb962a6411aa0a8ee26d58701e717209012ec20dd2c18f963fbbe62ffb3ac9"),
    (BLUETOOTH, "mt7922.tar.lzma", 524996, "7c154fc2d764d076e7c6b56f86c7a12155e56ee317db61edc356dd095e9cacfe"),
    (BLUETOOTH, "mt7925.tar.lzma", 454495, "637d919a5331544436da7a2fe240cbdb52dc9b211531b94eef5124bf363b4cd6"),
    (BLUETOOTH, "mt7961.tar.lzma", 337731, "bd1868cf2412fbb8925fa555d26c422e6647e841dee6867d4b4f6a3410b9ad11"),
    (BLUETOOTH, "qualcomm.tar.lzma", 426649, "88d0f6de97cf699febf5c5cda376ce4d52c37710856a35aa0f48ec34ff1abee9"),
    (BLUETOOTH, "realtek.tar.lzma", 416846, "42554547908992f0ccd747b9d4cf449eba2baa0e1d86f1278b2670646da0d237"),
    // Altri controller Bluetooth, nel pacco di sistema: il modulo è pieno.
    (BLUETOOTH, "intel-0190.tar.lzma", 944509, "05ed2052bbe9685249262c1347b1534e805d79b682285b9a014418fa6198312b"),
    (BLUETOOTH, "intel-02a2.tar.lzma", 774911, "a72e2b84dff0cc521cca72a5c0d2e7cc08791bb9ae1674b9a9636a42a4502da9"),
    (BLUETOOTH, "intel-ax211.tar.lzma", 1003582, "82a337dfbadccde339759a252c6ca964d601b799b99be82a8d970dbbf72ae10d"),
    (BLUETOOTH, "intel-be201.tar.lzma", 642759, "1d4065839f8f2fbbcb8c1765d824f4a36008717eda9b1ea539d98936562a16e2"),
    (BLUETOOTH, "mt7668.tar.lzma", 232864, "b5f004caf12f1ef376d21df9b7c76e6fa5a9fc56c9ba6fc2c8d770eea8100e13"),
    (BLUETOOTH, "mt7902.tar.lzma", 516213, "a5cd9d9a82051aa1aa1dea3226f88e185e41f32b9fb67520be966232da9a5bc1"),
    (BLUETOOTH, "mt7920.tar.lzma", 323695, "9af0e15b1e64543a5ee9a7c73e4d0fa1752dc184d01210c30205cb39fad33d10"),
    (BLUETOOTH, "qualcomm-2.tar.lzma", 70255, "39041d1966672f4e9965ab6eb32a6ad2f79f60680bd856f8920e785bc458ff25"),
    // Una generazione di schede per archivio (firmware/nvidia/SOURCE.md).
    (NVIDIA, "ga.tar.lzma", 470142, "dc30f478636e5c91cc13783f50cdab1e455f0e40ea79b6d61375ce06789cae9f"),
    (NVIDIA, "gm.tar.lzma", 22756, "7d8e0e5263612619477734da558078b90452f6f81fd610b2e231e0fc51b5fe21"),
    (NVIDIA, "gp.tar.lzma", 57519, "650e13a509559f22594d322daf55a7e1d2184c36717b2092e825c75a5e1ce961"),
    (NVIDIA, "tu.tar.lzma", 99156, "f5a6e47f52511ba23744348db335e70ed4652ff90639824dd2849d0f39607a60"),
    // Il processore audio dei portatili Intel, una generazione per archivio (firmware/sof/SOURCE.md).
    (SOF, "ace1.tar.lzma", 521548, "40c5093595b95a8e4e25298f07e6a68cb8979552956db311282bcc17bdc6dd29"),
    (SOF, "ace2.tar.lzma", 496749, "f55b859ea18a190d27ea41c00964fedf1a1e40bc4513f87b49872620ce1a2568"),
    (SOF, "ace3.tar.lzma", 270724, "df6adbc4e5c5f00c32d4bc273bc6814522512c2f7969ecbf6e9f9e52bd6c50aa"),
    (SOF, "cavs18.tar.lzma", 200379, "550a524b952bcb585c17f8bb2d39a45a342a6b9b1f33590bd33b5b5047fd6290"),
    (SOF, "cavs20.tar.lzma", 215458, "5185b6cca90783ded4d30c9719d7cc78a66dae2c50a16b90df2ac95b10e1f151"),
    (SOF, "cavs25.tar.lzma", 313902, "bba71c35f20a3e79600bfe4ee70ed80cd73d4839dcf55b3fd5395f5e39a68fca"),
];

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

/// Cartella del driver nel modulo e licenza che deve viaggiare con `path`.
fn dir(driver: &str, path: &str) -> (&'static str, &'static str) {
    match driver {
        BLUETOOTH if path.starts_with("intel") => ("bluetooth", "LICENCE.ibt-firmware"),
        BLUETOOTH if path.starts_with("mt") => ("bluetooth", "LICENCE.mediatek"),
        BLUETOOTH if path.starts_with("qualcomm") => ("bluetooth", "LICENSE.QualcommAtheros-ath10k"),
        BLUETOOTH => ("bluetooth", "LICENCE.rtlwifi-firmware.txt"),
        IW => ("iwlwifi", "LICENCE.iwlwifi-firmware"),
        RT => ("rtw89", "LICENCE.rtlwifi-firmware.txt"),
        MT => ("mt7921", "LICENCE.mediatek"),
        NVIDIA => ("nvidia", "LICENCE.nvidia"),
        AMD => ("amdgpu", "LICENSE.amdgpu"),
        ADRENO => ("qcom", "LICENSE.qcom"),
        SOF => ("sof", "LICENCE.sof"),
        _ => ("ath9k_htc", "LICENCE.open-ath9k-htc-firmware"),
    }
}

/// I blob che non stanno nel modulo: quelli nel pacco di sistema (`sistema/`), con la licenza accanto a quella
/// degli altri; e quelli dell'immagine di prova delle radio, che non passa da GRUB.
fn inside(_path: &str) -> Option<&'static [u8]> {
    #[cfg(feature = "radio-test")]
    match _path {
        "htc_9271-1.4.0.fw" => return Some(include_bytes!("../../../firmware/ath9k_htc/htc_9271-1.4.0.fw")),
        "realtek.tar.lzma" => return Some(include_bytes!("../../../firmware/bluetooth/realtek.tar.lzma")),
        _ => {}
    }
    #[cfg(target_arch = "x86_64")]
    match _path {
        "intel-0190.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/intel-0190.tar.lzma")),
        "intel-02a2.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/intel-02a2.tar.lzma")),
        "intel-ax211.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/intel-ax211.tar.lzma")),
        "intel-be201.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/intel-be201.tar.lzma")),
        "mt7668.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/mt7668.tar.lzma")),
        "mt7902.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/mt7902.tar.lzma")),
        "mt7920.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/mt7920.tar.lzma")),
        "qualcomm-2.tar.lzma" => return Some(haiku_sistema::grande!("../../../firmware/bluetooth/pacco/qualcomm-2.tar.lzma")),
        _ => {}
    }
    None
}

/// Il file `name` nella cartella di `driver`. Senza la sua licenza accanto un blob non si usa.
fn file(driver: &str, name: &str) -> Result<&'static [u8], String> {
    let tar = crate::mem::fw_module().ok_or("modulo firmware assente")?;
    let (d, lic) = dir(driver, name);
    find(tar, &format!("{}/{}", d, lic)).ok_or_else(|| format!("{} assente nel modulo", lic))?;
    find(tar, &format!("{}/{}", d, name)).ok_or_else(|| format!("{}: assente nel modulo", name))
}

/// `path` è in elenco per `driver`, e `b` ha la sua misura e la sua impronta.
fn check(driver: &str, path: &str, b: &[u8]) -> Result<(), String> {
    let &(owner, _, size, hash) = LIST.iter().find(|e| e.1 == path).ok_or_else(|| format!("{}: non in elenco", path))?;
    if owner != driver {
        return Err(format!("{}: e' di {}, non di {}", path, owner, driver));
    }
    if b.len() != size {
        return Err(format!("{}: {} byte invece di {}", path, b.len(), size));
    }
    let d = Blake2s256::digest(b);
    if !d.iter().zip(hash.as_bytes().chunks(2)).all(|(x, h)| format!("{:02x}", x).as_bytes() == h) {
        return Err(format!("{}: impronta BLAKE2s diversa", path));
    }
    Ok(())
}

/// Blob `path` (sotto la cartella del driver) per `driver`: in elenco, suo, con misura e impronta giuste.
pub fn get(driver: &str, path: &str) -> Result<&'static [u8], String> {
    let b = inside(path).map_or_else(|| file(driver, path), Ok)?;
    check(driver, path, b)?;
    Ok(b)
}

#[cfg(target_arch = "x86_64")]
fn unpack(b: &[u8], name: &str) -> Result<alloc::vec::Vec<u8>, String> {
    // Fra le proprietà e i dati c'è la misura, che lì non è scritta.
    let b = b.get(..5).zip(b.get(13..)).map(|(p, d)| [p, d].concat());
    b.and_then(|b| haiku_scarta::lzma::apri(&b, 16 << 20)).ok_or_else(|| format!("{name}: rovinato"))
}

/// L'archivio di `scripts/mkfw.sh` in cui viaggia un file Wi-Fi.
#[cfg(target_arch = "x86_64")]
fn family(path: &str) -> &'static str {
    match path {
        p if p.starts_with("rtw") => "rtw89",
        p if p.starts_with("WIFI_") => "mt7921",
        _ => "iwlwifi",
    }
}

/// Come `get`, per un file Wi-Fi: misura e impronta sono dell'originale, dentro l'archivio.
/// Aperto una volta sola: la scheda lo richiede a ogni riavvio del suo firmware. Solo dal core 0.
#[cfg(target_arch = "x86_64")]
pub fn get_packed(driver: &str, path: &'static str) -> Result<&'static [u8], String> {
    static mut OPEN: alloc::vec::Vec<(&str, &[u8])> = alloc::vec::Vec::new();
    // SAFETY: solo dal core 0, e nessun giro lascia il riferimento a metà.
    let open = unsafe { &mut *core::ptr::addr_of_mut!(OPEN) };
    if let Some(f) = open.iter().find(|f| f.0 == path) {
        return Ok(f.1);
    }
    let name = family(path);
    let tar = unpack(file(driver, &format!("{name}.tar.lzma"))?, name)?;
    let b = find(&tar, path).ok_or_else(|| format!("{path}: assente in {name}"))?;
    check(driver, path, b)?;
    let b: &'static [u8] = alloc::boxed::Box::leak(b.to_vec().into_boxed_slice());
    open.push((path, b));
    Ok(b)
}

/// L'archivio `name`.tar.lzma di `driver`, aperto.
#[cfg(target_arch = "x86_64")]
pub fn open(driver: &str, name: &str) -> Result<alloc::vec::Vec<u8>, String> {
    unpack(get(driver, &format!("{name}.tar.lzma"))?, name)
}
