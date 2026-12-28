//! Sandbox del firmware originale (docs/firmware-sandbox.md, tipo A).
//!
//! I blob arrivano col modulo GRUB "nvfw" (tar ustar di `firmware/`, file non modificati, quelli AMD
//! e Bluetooth compressi, con la loro licenza accanto), copiato dal loader a 80 MB e tenuto fuori dall'allocatore. Sul
//! Nexus 7, il cui kernel usa questo stesso file, il tar sta dopo il kernel (`armv7/scripts/mkboot.py`).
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

/// (driver, percorso nella sua cartella, byte, BLAKE2s-256). Fonte: linux-firmware; per NVIDIA i file
/// veri dietro i collegamenti di `WHENCE`, uno solo di quelli uguali (vedi docs/gpu-nvidia.md).
const LIST: [(&str, &str, usize, &str); 106] = [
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
    (RT, "rtw8852b_fw-2.bin", 1594394, "f4cf98f5207926f7e300928dcbbf222dcae3070b735768d488b2c658d7351fee"),
    (IW, "iwlwifi-cc-a0-77.ucode", 1368100, "adecf9ded0175a8a91ac3172db167059f8cac0e483fe1df150cfd4bdeac7cfdc"),
    (IW, "iwlwifi-QuZ-a0-hr-b0-77.ucode", 1406720, "536d8a81924b9079a9fdf645e5c1313b3e4b6ee63e20be3328ba2a729f20ad85"),
    (IW, "iwlwifi-ty-a0-gf-a0-77.ucode", 1594276, "d34502535929b09e568f251bbea5fbb032defa79794970db12f42a69df9cab5e"),
    (IW, "iwlwifi-ty-a0-gf-a0.pnvm", 55020, "73c6a20771c0b8f5026a9d491ef336f7e305316a45b945bd926d3d553567b3b2"),
    (IW, "iwlwifi-Qu-b0-hr-b0-77.ucode", 1406576, "5bb6b98e0f3d93130365565b507e6282fca6570f9be3843394a5eeae848f881f"),
    (IW, "iwlwifi-Qu-c0-hr-b0-77.ucode", 1406592, "97f9093e61ffe98baf5dbc6d5fd54b41510821663855ded6e66fb059271f4a6c"),
    (IW, "iwlwifi-so-a0-gf-a0-72.ucode", 1560532, "5b646dcc4ca194b240b1d0ea10fe8bcd760c051094db7cc76991c8a20a37cd7a"),
    (IW, "iwlwifi-so-a0-gf-a0.pnvm", 55208, "9ac38320b94a80b059b7c253f6292cd229d37a0d69731036e348395e1c553e8a"),
    (IW, "iwlwifi-so-a0-hr-b0-72.ucode", 1470384, "ef1ed372fe370eebfa9b86525cfd0ef2d497cf63d94c0e1761720e3d1c74897e"),
    // I controller Bluetooth, una famiglia per archivio (firmware/bluetooth/SOURCE.md).
    (BLUETOOTH, "intel-7.tar.lzma", 80480, "09d3efde86938c389b4e6a883e9b7db2547d85fb85043ede2e0d4b87498c7c44"),
    (BLUETOOTH, "intel-8.tar.lzma", 508156, "0e7568b9b3ba3e11823acd0aa5779c4aba85750aef461f0dd40711c540c7060a"),
    (BLUETOOTH, "intel-9.tar.lzma", 691805, "5cdba34eed83f06032b40b84a72ced912abd8240180fd63f0b833082f4ab2b33"),
    (BLUETOOTH, "intel-ax200.tar.lzma", 516633, "d7a202b7e5e6f004b5146ef73eb8f0b528310d1c6a77ace2259d2277a01433bd"),
    (BLUETOOTH, "intel-ax210.tar.lzma", 996839, "fc43b6373fdbcd877e9021246fc4d2b9f60ba174503c8052013e7af9d66552f0"),
    (BLUETOOTH, "intel-be200.tar.lzma", 638286, "defb962a6411aa0a8ee26d58701e717209012ec20dd2c18f963fbbe62ffb3ac9"),
    (BLUETOOTH, "mt7902.tar.lzma", 516213, "a5cd9d9a82051aa1aa1dea3226f88e185e41f32b9fb67520be966232da9a5bc1"),
    (BLUETOOTH, "mt7920.tar.lzma", 323695, "9af0e15b1e64543a5ee9a7c73e4d0fa1752dc184d01210c30205cb39fad33d10"),
    (BLUETOOTH, "mt7922.tar.lzma", 524996, "7c154fc2d764d076e7c6b56f86c7a12155e56ee317db61edc356dd095e9cacfe"),
    (BLUETOOTH, "mt7925.tar.lzma", 454495, "637d919a5331544436da7a2fe240cbdb52dc9b211531b94eef5124bf363b4cd6"),
    (BLUETOOTH, "mt7961.tar.lzma", 337731, "bd1868cf2412fbb8925fa555d26c422e6647e841dee6867d4b4f6a3410b9ad11"),
    (BLUETOOTH, "qualcomm.tar.lzma", 426649, "88d0f6de97cf699febf5c5cda376ce4d52c37710856a35aa0f48ec34ff1abee9"),
    (BLUETOOTH, "realtek.tar.lzma", 416846, "42554547908992f0ccd747b9d4cf449eba2baa0e1d86f1278b2670646da0d237"),
    (NVIDIA, "gm200/acr/bl.bin", 832, "95102217121d14df98bffa514da5f8b8b399b20ff84add94686d3cdbc3bc3c61"),
    (NVIDIA, "gm200/acr/ucode_load.bin", 10144, "784525cc24933ac218842f511a260ba8fc73b4a025f7aa32ae20beba370b832a"),
    (NVIDIA, "gm200/acr/ucode_unload.bin", 1440, "cf9c7443d23a99e5738b137d32b0688d0760fe354cf5ddb0dbf328ee4307b953"),
    (NVIDIA, "gm200/gr/fecs_bl.bin", 576, "37c95ed4c0833e203e8f801bd4497c1d347d572dd04d681de6a1fcb4800b4ffd"),
    (NVIDIA, "gm200/gr/fecs_data.bin", 1968, "689c2348ccab46050a1748a715bd86f06aec61346e74a3a59432bf50ef89b566"),
    (NVIDIA, "gm200/gr/fecs_inst.bin", 16271, "88fac6547df03417052d89bdbb747de62eb316a3af997a23662ab7ac884427a0"),
    (NVIDIA, "gm200/gr/fecs_sig.bin", 76, "e782a69c643e26d9da88454f183a0a046e244b130a695409632c805d41b44b30"),
    (NVIDIA, "gm200/gr/gpccs_bl.bin", 576, "a18dab9e2ffebb7a599e0970ce64d886ff89cc75119d525f516362f94073a548"),
    (NVIDIA, "gm200/gr/gpccs_data.bin", 2056, "f4f84433133cbba67ff9b4cc0c372a57335a2ff35f0e6b725c3c29114d04a31d"),
    (NVIDIA, "gm200/gr/gpccs_inst.bin", 9768, "e100baad6e169964d916cbd14061fef72985fce974a4cd45de39194b2ba8328a"),
    (NVIDIA, "gm200/gr/gpccs_sig.bin", 76, "d15acb810582e45f6f28acdbcaf769e04e23354178b3b0fcf88e08c445868464"),
    (NVIDIA, "gm200/gr/sw_bundle_init.bin", 7616, "ce24333ec72b00bff1c199084f41a5b440d7294e2630b80e0256d96fceb060aa"),
    (NVIDIA, "gm200/gr/sw_ctx.bin", 5592, "f927a5db47b8337509965d8921b50ee02d5209ec76cae49d9e3a467f2b4176c8"),
    (NVIDIA, "gm200/gr/sw_method_init.bin", 10800, "4ba910789cf44bbda4e2b0e412ef18e55c817aef1351f71ff0b4992b42cc947d"),
    (NVIDIA, "gm200/gr/sw_nonctx.bin", 1440, "7b662ec66a4dbdcb1f61499264c5eeffa28ced1687c0f39e7517c75d1ef1cb95"),
    (NVIDIA, "gm204/gr/fecs_data.bin", 1968, "f90095f8ab5ea9988fa60432ba5acd573bde9985ed57bcc4a389e57fe7556024"),
    (NVIDIA, "gm204/gr/fecs_sig.bin", 76, "d64c749f4f30521f1ef377255a96a78c7e668ebc87c60086a6c6a3620515ae2f"),
    (NVIDIA, "gm204/gr/gpccs_data.bin", 2056, "61bf07170543b498928c4858db8680026e12243dc07a8ea3f23bd5967c8e9b20"),
    (NVIDIA, "gm204/gr/gpccs_sig.bin", 76, "5468c8014552746a60710c9994c0260daf860778910a1f7b2160f22d2971d943"),
    (NVIDIA, "gm206/acr/ucode_load.bin", 10144, "cba7bb686f096cd2c1375d044e0b5125cab8adbfc467e56c672902d202d4d404"),
    (NVIDIA, "gm206/acr/ucode_unload.bin", 1440, "6e8a736bc9982a9edf3b62fd824acd3f0b21d913705abef09f47e7d9cfa7e58a"),
    (NVIDIA, "gm206/gr/fecs_data.bin", 1968, "99da03d7b82c74c04dfaa64da89498749c1d28e3d1c90cac32f3543d62d6590a"),
    (NVIDIA, "gm206/gr/fecs_sig.bin", 76, "2e29048d0ccd13f6245c1a8fc2e4e925dee504ff931aa4cc1f222d5f15ae7a4a"),
    (NVIDIA, "gm206/gr/gpccs_data.bin", 2056, "3a65c0ff26354a646b04e9feb8d43cb52480dcfd11c31857f2689cb876807943"),
    (NVIDIA, "gm206/gr/gpccs_sig.bin", 76, "e9053d8d043b5d82fc2bf15b67f696c46eb4e1483ae354cdfa0b19f64e9bd593"),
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
        _ => ("ath9k_htc", "LICENCE.open-ath9k-htc-firmware"),
    }
}

/// L'immagine di prova delle radio non passa da GRUB, che porta il modulo: i suoi blob li ha dentro.
fn inside(_path: &str) -> Option<&'static [u8]> {
    #[cfg(feature = "radio-test")]
    match _path {
        "htc_9271-1.4.0.fw" => return Some(include_bytes!("../../../firmware/ath9k_htc/htc_9271-1.4.0.fw")),
        "intel-ax200.tar.lzma" => return Some(include_bytes!("../../../firmware/bluetooth/intel-ax200.tar.lzma")),
        "realtek.tar.lzma" => return Some(include_bytes!("../../../firmware/bluetooth/realtek.tar.lzma")),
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
        p if p.starts_with("rtw8852b") => "rtw8852b",
        p if p.starts_with("WIFI_") => "mt7921",
        p if p.starts_with("iwlwifi-ty") || p.starts_with("iwlwifi-so") => "ax210",
        _ => "ax200",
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
