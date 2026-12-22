//! Generato da tools/gpu-catalog.py: solo fatti (ID, nomi, licenze). Non modificare a mano.
use super::catalog::{Chip, Family, Firmware as W, Goal as G, Reuse as U};

// Virtio: linux:drivers/gpu/drm/virtio, mesa:src/gallium/drivers/virgl
// Vmware: linux:drivers/gpu/drm/vmwgfx, mesa:src/gallium/drivers/svga
// Qxl: linux:drivers/gpu/drm/qxl
// Vbox: linux:drivers/gpu/drm/vboxvideo
// Bochs: linux:drivers/gpu/drm/tiny/bochs.c
// Hyperv: linux:drivers/gpu/drm/hyperv
// I810: linux:drivers/video/fbdev/i810, linux:drivers/video/fbdev/i740fb.c
// IntelGen2: linux:drivers/gpu/drm/i915
// IntelGen3: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/i915
// IntelGen4: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/crocus, mesa:src/intel
// IntelGen5: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/crocus, mesa:src/intel
// IntelGen6: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/crocus, mesa:src/intel
// IntelGen7: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/crocus, mesa:src/intel
// IntelGen8: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/iris, mesa:src/intel
// IntelGen9: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/iris, mesa:src/intel
// IntelGen11: linux:drivers/gpu/drm/i915, mesa:src/gallium/drivers/iris, mesa:src/intel
// IntelXe: linux:drivers/gpu/drm/i915, linux:drivers/gpu/drm/xe, mesa:src/gallium/drivers/iris, mesa:src/intel
// IntelXeHpg: linux:drivers/gpu/drm/i915, linux:drivers/gpu/drm/xe, mesa:src/gallium/drivers/iris, mesa:src/intel
// IntelXe2: linux:drivers/gpu/drm/xe, mesa:src/gallium/drivers/iris, mesa:src/intel
// IntelSgx: linux:drivers/gpu/drm/gma500
// Mach64: linux:drivers/video/fbdev/aty/atyfb_base.c, linux:drivers/video/fbdev/aty/mach64_accel.c
// Rage128: linux:drivers/video/fbdev/aty/aty128fb.c
// R100: linux:drivers/gpu/drm/radeon
// R300: linux:drivers/gpu/drm/radeon, mesa:src/gallium/drivers/r300
// R600: linux:drivers/gpu/drm/radeon, mesa:src/gallium/drivers/r600
// Evergreen: linux:drivers/gpu/drm/radeon, mesa:src/gallium/drivers/r600
// Gfx6: linux:drivers/gpu/drm/amd, linux:drivers/gpu/drm/radeon, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Gfx7: linux:drivers/gpu/drm/amd, linux:drivers/gpu/drm/radeon, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Gfx8: linux:drivers/gpu/drm/amd, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Gfx9: linux:drivers/gpu/drm/amd, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Cdna: linux:drivers/gpu/drm/amd, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Gfx10: linux:drivers/gpu/drm/amd, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Gfx103: linux:drivers/gpu/drm/amd, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Gfx11: linux:drivers/gpu/drm/amd, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Gfx12: linux:drivers/gpu/drm/amd, mesa:src/gallium/drivers/radeonsi, mesa:src/amd
// Riva: linux:drivers/video/fbdev/riva
// Celsius: linux:drivers/gpu/drm/nouveau
// Rankine: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Curie: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Tesla: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Fermi: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Kepler: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Maxwell1: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Maxwell: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Pascal: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Volta: linux:drivers/gpu/drm/nouveau, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Turing: linux:drivers/gpu/drm/nouveau, linux:drivers/gpu/nova-core, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Ampere: linux:drivers/gpu/drm/nouveau, linux:drivers/gpu/nova-core, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// Blackwell: linux:drivers/gpu/drm/nouveau, linux:drivers/gpu/nova-core, mesa:src/gallium/drivers/nouveau, mesa:src/nouveau
// TegraUlp: linux:drivers/gpu/drm/tegra
// Adreno2: linux:drivers/gpu/drm/msm/adreno, mesa:src/gallium/drivers/freedreno, mesa:src/freedreno
// Adreno3: linux:drivers/gpu/drm/msm/adreno, mesa:src/gallium/drivers/freedreno, mesa:src/freedreno
// Adreno4: linux:drivers/gpu/drm/msm/adreno, mesa:src/gallium/drivers/freedreno, mesa:src/freedreno
// Adreno5: linux:drivers/gpu/drm/msm/adreno, mesa:src/gallium/drivers/freedreno, mesa:src/freedreno
// Adreno6: linux:drivers/gpu/drm/msm/adreno, mesa:src/gallium/drivers/freedreno, mesa:src/freedreno
// Adreno7: linux:drivers/gpu/drm/msm/adreno, mesa:src/gallium/drivers/freedreno, mesa:src/freedreno
// Adreno8: linux:drivers/gpu/drm/msm/adreno, mesa:src/gallium/drivers/freedreno, mesa:src/freedreno
// Utgard: linux:drivers/gpu/drm/lima, mesa:src/gallium/drivers/lima
// Midgard: linux:drivers/gpu/drm/panfrost, mesa:src/gallium/drivers/panfrost, mesa:src/panfrost
// Bifrost: linux:drivers/gpu/drm/panfrost, mesa:src/gallium/drivers/panfrost, mesa:src/panfrost
// Valhall: linux:drivers/gpu/drm/panfrost, mesa:src/gallium/drivers/panfrost, mesa:src/panfrost
// ValhallCsf: linux:drivers/gpu/drm/panthor, linux:drivers/gpu/drm/tyr, mesa:src/gallium/drivers/panfrost, mesa:src/panfrost
// Rogue: linux:drivers/gpu/drm/imagination, mesa:src/imagination
// Agx: asahi:drivers/gpu/drm/asahi, mesa:src/gallium/drivers/asahi, mesa:src/asahi
// Agx3: nessun driver aperto
// Vc4: linux:drivers/gpu/drm/vc4, mesa:src/gallium/drivers/vc4
// V3d: linux:drivers/gpu/drm/v3d, mesa:src/gallium/drivers/v3d, mesa:src/broadcom
// Vivante: linux:drivers/gpu/drm/etnaviv, mesa:src/gallium/drivers/etnaviv, mesa:src/etnaviv
// Arise: deepin:drivers/gpu/drm/arise
// Jingjia: deepin:drivers/gpu/drm/mwv207
// Loongson: linux:drivers/gpu/drm/loongson
// Phytium: deepin:drivers/gpu/drm/phytium
// Moore: nessun driver aperto
// Cinesi: nessun driver aperto
// Maleoon: nessun driver aperto
// Xclipse: nessun driver aperto
// Sm750: deepin:drivers/gpu/drm/smidrm
// Bmc: linux:drivers/gpu/drm/ast, linux:drivers/gpu/drm/mgag200, linux:drivers/gpu/drm/hisilicon/hibmc, deepin:drivers/gpu/drm/inspur
// Matrox: linux:drivers/video/fbdev/matrox
// Voodoo: linux:drivers/video/fbdev/tdfxfb.c, linux:drivers/video/fbdev/sstfb.c
// S3: linux:drivers/video/fbdev/s3fb.c, linux:drivers/video/fbdev/savage
// Sis: linux:drivers/video/fbdev/sis
// Via: linux:drivers/video/fbdev/via, linux:drivers/video/fbdev/vt8623fb.c
// Trident: linux:drivers/video/fbdev/tridentfb.c
// Vecchie: linux:drivers/video/fbdev/cirrusfb.c, linux:drivers/video/fbdev/neofb.c, linux:drivers/video/fbdev/pm2fb.c, linux:drivers/video/fbdev/pm3fb.c, linux:drivers/video/fbdev/kyro, linux:drivers/video/fbdev/cyber2000fb.c, linux:drivers/video/fbdev/arkfb.c, linux:drivers/video/fbdev/chipsfb.c, linux:drivers/video/fbdev/asiliantfb.c, linux:drivers/video/fbdev/imsttfb.c, linux:drivers/video/fbdev/sm712fb.c, linux:drivers/video/fbdev/gxt4500.c, linux:drivers/video/fbdev/geode

#[rustfmt::skip]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fam {
    Virtio, Vmware, Qxl, Vbox, Bochs, Hyperv, I810, IntelGen2, IntelGen3, IntelGen4,
    IntelGen5, IntelGen6, IntelGen7, IntelGen8, IntelGen9, IntelGen11, IntelXe, IntelXeHpg, IntelXe2, IntelSgx,
    Mach64, Rage128, R100, R300, R600, Evergreen, Gfx6, Gfx7, Gfx8, Gfx9,
    Cdna, Gfx10, Gfx103, Gfx11, Gfx12, Riva, Celsius, Rankine, Curie, Tesla,
    Fermi, Kepler, Maxwell1, Maxwell, Pascal, Volta, Turing, Ampere, Blackwell, TegraUlp,
    Adreno2, Adreno3, Adreno4, Adreno5, Adreno6, Adreno7, Adreno8, Utgard, Midgard, Bifrost,
    Valhall, ValhallCsf, Rogue, Agx, Agx3, Vc4, V3d, Vivante, Arise, Jingjia,
    Loongson, Phytium, Moore, Cinesi, Maleoon, Xclipse, Sm750, Bmc, Matrox, Voodoo,
    S3, Sis, Via, Trident, Vecchie,
}

/// Nell'ordine di `Fam`.
#[rustfmt::skip]
pub static FAMILIES: [Family; 85] = [
    Family { fam: Fam::Virtio, maker: "QEMU", name: "virtio-gpu", years: "2015-", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Vmware, maker: "VMware", name: "SVGA II e 3", years: "1999-", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Qxl, maker: "Red Hat", name: "QXL", years: "2009-", fw: W::None, reuse: U::PerFile, goal: G::Display },
    Family { fam: Fam::Vbox, maker: "Oracle", name: "VirtualBox VBoxVGA", years: "2007-", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::Bochs, maker: "QEMU", name: "Bochs e VGA standard", years: "2002-", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Hyperv, maker: "Microsoft", name: "Hyper-V", years: "2008-", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::I810, maker: "Intel", name: "i740, i810 e i815", years: "1998-2001", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::IntelGen2, maker: "Intel", name: "Gen2, i830-i865", years: "2002-2004", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::IntelGen3, maker: "Intel", name: "Gen3, GMA 900-3150", years: "2004-2010", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::IntelGen4, maker: "Intel", name: "Gen4, GMA X3000-X4500", years: "2006-2009", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelGen5, maker: "Intel", name: "Gen5, Ironlake", years: "2010", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelGen6, maker: "Intel", name: "Gen6, HD 2000/3000", years: "2011", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelGen7, maker: "Intel", name: "Gen7, HD 2500-5200", years: "2012-2014", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelGen8, maker: "Intel", name: "Gen8, HD 5300-6200", years: "2014-2016", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelGen9, maker: "Intel", name: "Gen9, HD 500-UHD 630", years: "2015-2021", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelGen11, maker: "Intel", name: "Gen11, Iris Plus", years: "2019-2021", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelXe, maker: "Intel", name: "Xe LP, Iris Xe", years: "2020-2024", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelXeHpg, maker: "Intel", name: "Xe HPG e LPG, Arc A e Core Ultra 1", years: "2022-2025", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelXe2, maker: "Intel", name: "Xe2 e Xe3, Arc B e Core Ultra 2-3", years: "2024-", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::IntelSgx, maker: "Intel", name: "Atom con PowerVR SGX", years: "2008-2012", fw: W::None, reuse: U::PerFile, goal: G::Display },
    Family { fam: Fam::Mach64, maker: "ATI", name: "Mach64 e 3D Rage", years: "1994-2000", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Rage128, maker: "ATI", name: "Rage 128", years: "1998-2001", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::R100, maker: "ATI", name: "R100 e R200, Radeon 7000-9250", years: "2000-2004", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::R300, maker: "ATI", name: "R300-R500, Radeon 9500-X1950", years: "2002-2007", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::R600, maker: "AMD", name: "TeraScale, HD 2000-4000", years: "2007-2009", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Evergreen, maker: "AMD", name: "TeraScale 2 e 3, HD 5000-6000", years: "2009-2012", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx6, maker: "AMD", name: "GCN 1, HD 7000", years: "2012-2013", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx7, maker: "AMD", name: "GCN 2, R9 290", years: "2013-2015", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx8, maker: "AMD", name: "GCN 3 e 4, RX 400-500", years: "2014-2018", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx9, maker: "AMD", name: "Vega e Ryzen", years: "2017-2021", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Cdna, maker: "AMD", name: "CDNA, Instinct MI", years: "2020-", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx10, maker: "AMD", name: "RDNA 1, RX 5000", years: "2019-2020", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx103, maker: "AMD", name: "RDNA 2, RX 6000 e Steam Deck", years: "2020-2023", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx11, maker: "AMD", name: "RDNA 3, RX 7000", years: "2022-", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Gfx12, maker: "AMD", name: "RDNA 4, RX 9000", years: "2025-", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Riva, maker: "NVIDIA", name: "Riva 128 e TNT", years: "1997-1999", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Celsius, maker: "NVIDIA", name: "GeForce 256-4", years: "1999-2003", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::Rankine, maker: "NVIDIA", name: "GeForce FX", years: "2003-2004", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::Curie, maker: "NVIDIA", name: "GeForce 6 e 7", years: "2004-2006", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::Tesla, maker: "NVIDIA", name: "Tesla, GeForce 8-300", years: "2006-2010", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Fermi, maker: "NVIDIA", name: "Fermi, GeForce 400-500", years: "2010-2012", fw: W::Open, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Kepler, maker: "NVIDIA", name: "Kepler, GeForce 600-700", years: "2012-2014", fw: W::Open, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Maxwell1, maker: "NVIDIA", name: "Maxwell 1, GTX 750", years: "2014", fw: W::Open, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Maxwell, maker: "NVIDIA", name: "Maxwell 2, GTX 900 e Tegra X1", years: "2014-2016", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Pascal, maker: "NVIDIA", name: "Pascal, GTX 1000", years: "2016-2018", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Volta, maker: "NVIDIA", name: "Volta", years: "2017", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Turing, maker: "NVIDIA", name: "Turing, GTX 1600 e RTX 2000", years: "2018-2020", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Ampere, maker: "NVIDIA", name: "Ampere e Ada, RTX 3000-4000", years: "2020-2024", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Blackwell, maker: "NVIDIA", name: "Hopper e Blackwell, RTX 5000", years: "2022-", fw: W::Signed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::TegraUlp, maker: "NVIDIA", name: "GeForce ULP, Tegra 2-4", years: "2010-2013", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Adreno2, maker: "Qualcomm", name: "Adreno 200-225", years: "2008-2012", fw: W::Closed, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::Adreno3, maker: "Qualcomm", name: "Adreno 305-330", years: "2012-2014", fw: W::Closed, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::Adreno4, maker: "Qualcomm", name: "Adreno 405-430", years: "2014-2015", fw: W::Closed, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::Adreno5, maker: "Qualcomm", name: "Adreno 505-540", years: "2016-2018", fw: W::Signed, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::Adreno6, maker: "Qualcomm", name: "Adreno 605-690", years: "2018-2023", fw: W::Signed, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::Adreno7, maker: "Qualcomm", name: "Adreno 702-750 e X1", years: "2022-", fw: W::Signed, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::Adreno8, maker: "Qualcomm", name: "Adreno 810-840 e X2", years: "2024-", fw: W::Signed, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::Utgard, maker: "ARM", name: "Mali 300-470", years: "2008-2016", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::Midgard, maker: "ARM", name: "Mali T600-T880", years: "2012-2017", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Bifrost, maker: "ARM", name: "Mali G31-G76", years: "2016-2020", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Valhall, maker: "ARM", name: "Mali G57-G78", years: "2019-2022", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::ValhallCsf, maker: "ARM", name: "Mali G310-G925 e G1", years: "2021-", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Rogue, maker: "Imagination", name: "PowerVR Rogue, A e B", years: "2014-", fw: W::Closed, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Agx, maker: "Apple", name: "AGX, M1 e M2", years: "2020-2023", fw: W::BuiltIn, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Agx3, maker: "Apple", name: "AGX, M3 e dopo", years: "2023-", fw: W::BuiltIn, reuse: U::Nothing, goal: G::Name },
    Family { fam: Fam::Vc4, maker: "Broadcom", name: "VideoCore IV, Raspberry Pi 0-3", years: "2012-2018", fw: W::None, reuse: U::PerFile, goal: G::Full },
    Family { fam: Fam::V3d, maker: "Broadcom", name: "VideoCore VI e VII, Raspberry Pi 4-5", years: "2019-", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Vivante, maker: "VeriSilicon", name: "Vivante GC", years: "2008-", fw: W::None, reuse: U::Free, goal: G::Full },
    Family { fam: Fam::Arise, maker: "Glenfly", name: "Arise e Zhaoxin", years: "2021-", fw: W::None, reuse: U::Free, goal: G::Display },
    Family { fam: Fam::Jingjia, maker: "Jingjia Micro", name: "JM7200 e JM9", years: "2018-", fw: W::Closed, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Loongson, maker: "Loongson", name: "7A1000 e 7A2000", years: "2017-", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Phytium, maker: "Phytium", name: "X100 e E2000", years: "2020-", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Moore, maker: "Moore Threads", name: "MTT S", years: "2022-", fw: W::Closed, reuse: U::Nothing, goal: G::Name },
    Family { fam: Fam::Cinesi, maker: "Lisuan, Sietium, Innosilicon", name: "7G100, GenBu, Fantasy", years: "2021-", fw: W::Closed, reuse: U::Nothing, goal: G::Name },
    Family { fam: Fam::Maleoon, maker: "Huawei", name: "Maleoon", years: "2023-", fw: W::Closed, reuse: U::Nothing, goal: G::Name },
    Family { fam: Fam::Xclipse, maker: "Samsung", name: "Xclipse (RDNA)", years: "2022-", fw: W::Signed, reuse: U::Nothing, goal: G::Name },
    Family { fam: Fam::Sm750, maker: "Silicon Motion", name: "SM750-SM770", years: "2011-", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Bmc, maker: "ASPEED e altri", name: "schede dei server (BMC)", years: "2002-", fw: W::None, reuse: U::PerFile, goal: G::Display },
    Family { fam: Fam::Matrox, maker: "Matrox", name: "Millennium-G550", years: "1995-2001", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Voodoo, maker: "3dfx", name: "Voodoo", years: "1996-2000", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::S3, maker: "S3", name: "Trio, ViRGE e Savage", years: "1994-2003", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Sis, maker: "SiS", name: "SiS 300-660 e XGI", years: "1999-2005", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Via, maker: "VIA", name: "UniChrome e Chrome9", years: "2002-2011", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Trident, maker: "Trident", name: "Blade e CyberBlade", years: "1995-2002", fw: W::None, reuse: U::Facts, goal: G::Display },
    Family { fam: Fam::Vecchie, maker: "varie", name: "altre schede PCI degli anni 90", years: "1992-2003", fw: W::None, reuse: U::Facts, goal: G::Display },
];

#[rustfmt::skip]
pub static CHIPS: [Chip; 312] = [
    Chip { name: "7A1000 e 7A2000", fam: Fam::Loongson },
    Chip { name: "JM7200", fam: Fam::Jingjia },
    Chip { name: "JM7200 e JM9", fam: Fam::Jingjia },
    Chip { name: "Krackan", fam: Fam::Gfx11 },
    Chip { name: "Kaveri", fam: Fam::Gfx7 },
    Chip { name: "Granite Ridge", fam: Fam::Gfx103 },
    Chip { name: "Cyan Skillfish", fam: Fam::Gfx10 },
    Chip { name: "Mendocino", fam: Fam::Gfx103 },
    Chip { name: "Strix", fam: Fam::Gfx11 },
    Chip { name: "Strix Halo", fam: Fam::Gfx11 },
    Chip { name: "Phoenix", fam: Fam::Gfx11 },
    Chip { name: "Raven", fam: Fam::Gfx9 },
    Chip { name: "Renoir", fam: Fam::Gfx9 },
    Chip { name: "VanGogh", fam: Fam::Gfx103 },
    Chip { name: "Rembrandt", fam: Fam::Gfx103 },
    Chip { name: "Raphael", fam: Fam::Gfx103 },
    Chip { name: "HawkPoint", fam: Fam::Gfx11 },
    Chip { name: "Medusa Point", fam: Fam::Gfx11 },
    Chip { name: "RV380", fam: Fam::R300 },
    Chip { name: "RS100", fam: Fam::R100 },
    Chip { name: "RS200", fam: Fam::R100 },
    Chip { name: "R300", fam: Fam::R300 },
    Chip { name: "R350", fam: Fam::R300 },
    Chip { name: "RV350", fam: Fam::R300 },
    Chip { name: "R200", fam: Fam::R100 },
    Chip { name: "Mach64 e 3D Rage", fam: Fam::Mach64 },
    Chip { name: "RV250", fam: Fam::R100 },
    Chip { name: "R420", fam: Fam::R300 },
    Chip { name: "Rage 128", fam: Fam::Rage128 },
    Chip { name: "RV200", fam: Fam::R100 },
    Chip { name: "RV100", fam: Fam::R100 },
    Chip { name: "R100", fam: Fam::R100 },
    Chip { name: "R423", fam: Fam::R300 },
    Chip { name: "RV410", fam: Fam::R300 },
    Chip { name: "RS300", fam: Fam::R100 },
    Chip { name: "RS480", fam: Fam::R300 },
    Chip { name: "RV280", fam: Fam::R100 },
    Chip { name: "RS400", fam: Fam::R300 },
    Chip { name: "Oland", fam: Fam::Gfx6 },
    Chip { name: "Bonaire", fam: Fam::Gfx7 },
    Chip { name: "Hainan", fam: Fam::Gfx6 },
    Chip { name: "Vega 20", fam: Fam::Gfx9 },
    Chip { name: "Cayman", fam: Fam::Evergreen },
    Chip { name: "Barts", fam: Fam::Evergreen },
    Chip { name: "Turks", fam: Fam::Evergreen },
    Chip { name: "Caicos", fam: Fam::Evergreen },
    Chip { name: "Tahiti", fam: Fam::Gfx6 },
    Chip { name: "Hawaii", fam: Fam::Gfx7 },
    Chip { name: "Polaris 10", fam: Fam::Gfx8 },
    Chip { name: "Polaris 11", fam: Fam::Gfx8 },
    Chip { name: "Pitcairn", fam: Fam::Gfx6 },
    Chip { name: "Verde", fam: Fam::Gfx6 },
    Chip { name: "Vega 10", fam: Fam::Gfx9 },
    Chip { name: "Cypress", fam: Fam::Evergreen },
    Chip { name: "Hemlock", fam: Fam::Evergreen },
    Chip { name: "Juniper", fam: Fam::Evergreen },
    Chip { name: "Redwood", fam: Fam::Evergreen },
    Chip { name: "Cedar", fam: Fam::Evergreen },
    Chip { name: "Topaz", fam: Fam::Gfx8 },
    Chip { name: "Tonga", fam: Fam::Gfx8 },
    Chip { name: "Vegam", fam: Fam::Gfx8 },
    Chip { name: "Polaris 12", fam: Fam::Gfx8 },
    Chip { name: "Vega 12", fam: Fam::Gfx9 },
    Chip { name: "R520", fam: Fam::R300 },
    Chip { name: "RV515", fam: Fam::R300 },
    Chip { name: "RV530", fam: Fam::R300 },
    Chip { name: "R580", fam: Fam::R300 },
    Chip { name: "RV570", fam: Fam::R300 },
    Chip { name: "RV560", fam: Fam::R300 },
    Chip { name: "Fiji", fam: Fam::Gfx8 },
    Chip { name: "Navi 10", fam: Fam::Gfx10 },
    Chip { name: "Navi 14", fam: Fam::Gfx10 },
    Chip { name: "Navi 12", fam: Fam::Gfx10 },
    Chip { name: "Arcturus", fam: Fam::Cdna },
    Chip { name: "Navi 21", fam: Fam::Gfx103 },
    Chip { name: "Navi 22", fam: Fam::Gfx103 },
    Chip { name: "Navi 23", fam: Fam::Gfx103 },
    Chip { name: "Navi 33", fam: Fam::Gfx11 },
    Chip { name: "Aldebaran", fam: Fam::Cdna },
    Chip { name: "Navi 24", fam: Fam::Gfx103 },
    Chip { name: "Navi 31", fam: Fam::Gfx11 },
    Chip { name: "Navi 32", fam: Fam::Gfx11 },
    Chip { name: "Aqua Vanjaram", fam: Fam::Cdna },
    Chip { name: "Navi 48", fam: Fam::Gfx12 },
    Chip { name: "Navi 44", fam: Fam::Gfx12 },
    Chip { name: "RS690", fam: Fam::R300 },
    Chip { name: "RS600", fam: Fam::R300 },
    Chip { name: "RS740", fam: Fam::R300 },
    Chip { name: "R600", fam: Fam::R600 },
    Chip { name: "RV770", fam: Fam::R600 },
    Chip { name: "RV730", fam: Fam::R600 },
    Chip { name: "RV740", fam: Fam::R600 },
    Chip { name: "RV610", fam: Fam::R600 },
    Chip { name: "RV670", fam: Fam::R600 },
    Chip { name: "RV710", fam: Fam::R600 },
    Chip { name: "RV630", fam: Fam::R600 },
    Chip { name: "RV635", fam: Fam::R600 },
    Chip { name: "RV620", fam: Fam::R600 },
    Chip { name: "RS780", fam: Fam::R600 },
    Chip { name: "Sumo", fam: Fam::Evergreen },
    Chip { name: "Sumo 2", fam: Fam::Evergreen },
    Chip { name: "RS880", fam: Fam::R600 },
    Chip { name: "Palm", fam: Fam::Evergreen },
    Chip { name: "Kabini", fam: Fam::Gfx7 },
    Chip { name: "Mullins", fam: Fam::Gfx7 },
    Chip { name: "Carrizo", fam: Fam::Gfx8 },
    Chip { name: "Stoney", fam: Fam::Gfx8 },
    Chip { name: "Aruba", fam: Fam::Evergreen },
    Chip { name: "Liverpool", fam: Fam::Gfx7 },
    Chip { name: "Liverpool+", fam: Fam::Gfx7 },
    Chip { name: "Gladius", fam: Fam::Gfx7 },
    Chip { name: "altre schede PCI degli anni 90", fam: Fam::Vecchie },
    Chip { name: "Blade e CyberBlade", fam: Fam::Trident },
    Chip { name: "Millennium-G550", fam: Fam::Matrox },
    Chip { name: "schede dei server (BMC)", fam: Fam::Bmc },
    Chip { name: "SiS 300-660 e XGI", fam: Fam::Sis },
    Chip { name: "UniChrome e Chrome9", fam: Fam::Via },
    Chip { name: "Voodoo", fam: Fam::Voodoo },
    Chip { name: "Bochs e VGA standard", fam: Fam::Bochs },
    Chip { name: "SM750-SM770", fam: Fam::Sm750 },
    Chip { name: "Riva 128", fam: Fam::Riva },
    Chip { name: "Hyper-V", fam: Fam::Hyperv },
    Chip { name: "SVGA II e 3", fam: Fam::Vmware },
    Chip { name: "virtio-gpu", fam: Fam::Virtio },
    Chip { name: "QXL", fam: Fam::Qxl },
    Chip { name: "Arise e Zhaoxin", fam: Fam::Arise },
    Chip { name: "X100 e E2000", fam: Fam::Phytium },
    Chip { name: "Trio, ViRGE e Savage", fam: Fam::S3 },
    Chip { name: "Ironlake", fam: Fam::IntelGen5 },
    Chip { name: "i740, i810 e i815", fam: Fam::I810 },
    Chip { name: "Sandy Bridge GT1", fam: Fam::IntelGen6 },
    Chip { name: "Sandy Bridge GT2", fam: Fam::IntelGen6 },
    Chip { name: "Atom con PowerVR SGX", fam: Fam::IntelSgx },
    Chip { name: "Ivy Bridge GT1", fam: Fam::IntelGen7 },
    Chip { name: "Ivy Bridge GT2", fam: Fam::IntelGen7 },
    Chip { name: "Haswell GT1", fam: Fam::IntelGen7 },
    Chip { name: "Haswell GT2", fam: Fam::IntelGen7 },
    Chip { name: "Haswell GT3", fam: Fam::IntelGen7 },
    Chip { name: "Apollo Lake", fam: Fam::IntelGen9 },
    Chip { name: "Ponte Vecchio", fam: Fam::IntelXeHpg },
    Chip { name: "Bay Trail", fam: Fam::IntelGen7 },
    Chip { name: "i810", fam: Fam::I810 },
    Chip { name: "Broadwell GT1", fam: Fam::IntelGen8 },
    Chip { name: "Broadwell GT2", fam: Fam::IntelGen8 },
    Chip { name: "Broadwell GT3", fam: Fam::IntelGen8 },
    Chip { name: "Broadwell", fam: Fam::IntelGen8 },
    Chip { name: "Skylake GT1", fam: Fam::IntelGen9 },
    Chip { name: "Skylake GT2", fam: Fam::IntelGen9 },
    Chip { name: "Skylake GT3", fam: Fam::IntelGen9 },
    Chip { name: "Skylake GT4", fam: Fam::IntelGen9 },
    Chip { name: "Cherry Trail", fam: Fam::IntelGen8 },
    Chip { name: "i830-i865", fam: Fam::IntelGen2 },
    Chip { name: "i915-G33", fam: Fam::IntelGen3 },
    Chip { name: "i965-GM45", fam: Fam::IntelGen4 },
    Chip { name: "Gemini Lake", fam: Fam::IntelGen9 },
    Chip { name: "Coffee Lake GT1", fam: Fam::IntelGen9 },
    Chip { name: "Coffee Lake GT2", fam: Fam::IntelGen9 },
    Chip { name: "Coffee Lake GT3", fam: Fam::IntelGen9 },
    Chip { name: "Elkhart Lake", fam: Fam::IntelGen11 },
    Chip { name: "Alder Lake", fam: Fam::IntelXe },
    Chip { name: "Iris Xe MAX", fam: Fam::IntelXe },
    Chip { name: "Rocket Lake", fam: Fam::IntelXe },
    Chip { name: "Arc A", fam: Fam::IntelXeHpg },
    Chip { name: "Kaby Lake GT1", fam: Fam::IntelGen9 },
    Chip { name: "Kaby Lake GT2", fam: Fam::IntelGen9 },
    Chip { name: "Kaby Lake GT3", fam: Fam::IntelGen9 },
    Chip { name: "Kaby Lake GT4", fam: Fam::IntelGen9 },
    Chip { name: "Cannon Lake", fam: Fam::IntelGen11 },
    Chip { name: "Lunar Lake", fam: Fam::IntelXe2 },
    Chip { name: "Crescent Island", fam: Fam::IntelXe2 },
    Chip { name: "Meteor Lake", fam: Fam::IntelXeHpg },
    Chip { name: "Arrow Lake", fam: Fam::IntelXeHpg },
    Chip { name: "Ice Lake", fam: Fam::IntelGen11 },
    Chip { name: "Tiger Lake GT2", fam: Fam::IntelXe },
    Chip { name: "Tiger Lake GT1", fam: Fam::IntelXe },
    Chip { name: "Comet Lake GT1", fam: Fam::IntelGen9 },
    Chip { name: "Comet Lake GT2", fam: Fam::IntelGen9 },
    Chip { name: "Pineview", fam: Fam::IntelGen3 },
    Chip { name: "Raptor Lake", fam: Fam::IntelXe },
    Chip { name: "Panther Lake", fam: Fam::IntelXe2 },
    Chip { name: "Nova Lake", fam: Fam::IntelXe2 },
    Chip { name: "Arc B", fam: Fam::IntelXe2 },
    Chip { name: "VirtualBox VBoxVGA", fam: Fam::Vbox },
    Chip { name: "NV04", fam: Fam::Riva },
    Chip { name: "NV05", fam: Fam::Riva },
    Chip { name: "NV10", fam: Fam::Celsius },
    Chip { name: "NV11", fam: Fam::Celsius },
    Chip { name: "NV15", fam: Fam::Celsius },
    Chip { name: "NV17", fam: Fam::Celsius },
    Chip { name: "NV18", fam: Fam::Celsius },
    Chip { name: "nForce", fam: Fam::Celsius },
    Chip { name: "nForce2", fam: Fam::Celsius },
    Chip { name: "NV20", fam: Fam::Celsius },
    Chip { name: "NV25", fam: Fam::Celsius },
    Chip { name: "NV28", fam: Fam::Celsius },
    Chip { name: "NV2A", fam: Fam::Celsius },
    Chip { name: "NV30", fam: Fam::Rankine },
    Chip { name: "NV31", fam: Fam::Rankine },
    Chip { name: "NV34", fam: Fam::Rankine },
    Chip { name: "NV35", fam: Fam::Rankine },
    Chip { name: "NV36", fam: Fam::Rankine },
    Chip { name: "NV40", fam: Fam::Curie },
    Chip { name: "NV41", fam: Fam::Curie },
    Chip { name: "NV42", fam: Fam::Curie },
    Chip { name: "NV43", fam: Fam::Curie },
    Chip { name: "NV44", fam: Fam::Curie },
    Chip { name: "NV45", fam: Fam::Curie },
    Chip { name: "G72", fam: Fam::Curie },
    Chip { name: "G70", fam: Fam::Curie },
    Chip { name: "G71", fam: Fam::Curie },
    Chip { name: "NV44A", fam: Fam::Curie },
    Chip { name: "G73", fam: Fam::Curie },
    Chip { name: "C61", fam: Fam::Curie },
    Chip { name: "C51", fam: Fam::Curie },
    Chip { name: "G80", fam: Fam::Tesla },
    Chip { name: "C73", fam: Fam::Curie },
    Chip { name: "C67", fam: Fam::Curie },
    Chip { name: "C68", fam: Fam::Curie },
    Chip { name: "G84", fam: Fam::Tesla },
    Chip { name: "G86", fam: Fam::Tesla },
    Chip { name: "G92", fam: Fam::Tesla },
    Chip { name: "G94", fam: Fam::Tesla },
    Chip { name: "G96", fam: Fam::Tesla },
    Chip { name: "G98", fam: Fam::Tesla },
    Chip { name: "GT200", fam: Fam::Tesla },
    Chip { name: "GT215", fam: Fam::Tesla },
    Chip { name: "GT216", fam: Fam::Tesla },
    Chip { name: "GT218", fam: Fam::Tesla },
    Chip { name: "MCP77/MCP78", fam: Fam::Tesla },
    Chip { name: "MCP79/MCP7A", fam: Fam::Tesla },
    Chip { name: "MCP89", fam: Fam::Tesla },
    Chip { name: "GF100", fam: Fam::Fermi },
    Chip { name: "GF108", fam: Fam::Fermi },
    Chip { name: "GF106", fam: Fam::Fermi },
    Chip { name: "GF104", fam: Fam::Fermi },
    Chip { name: "GF110", fam: Fam::Fermi },
    Chip { name: "GF114", fam: Fam::Fermi },
    Chip { name: "GF116", fam: Fam::Fermi },
    Chip { name: "GF117", fam: Fam::Fermi },
    Chip { name: "GF119", fam: Fam::Fermi },
    Chip { name: "GK104", fam: Fam::Kepler },
    Chip { name: "GK106", fam: Fam::Kepler },
    Chip { name: "GK107", fam: Fam::Kepler },
    Chip { name: "GK20A", fam: Fam::Kepler },
    Chip { name: "GK110", fam: Fam::Kepler },
    Chip { name: "GK110B", fam: Fam::Kepler },
    Chip { name: "GK208B", fam: Fam::Kepler },
    Chip { name: "GK208", fam: Fam::Kepler },
    Chip { name: "GM107", fam: Fam::Maxwell1 },
    Chip { name: "GM108", fam: Fam::Maxwell1 },
    Chip { name: "GM200", fam: Fam::Maxwell },
    Chip { name: "GM204", fam: Fam::Maxwell },
    Chip { name: "GM206", fam: Fam::Maxwell },
    Chip { name: "GM20B", fam: Fam::Maxwell },
    Chip { name: "GP100", fam: Fam::Pascal },
    Chip { name: "GP102", fam: Fam::Pascal },
    Chip { name: "GP104", fam: Fam::Pascal },
    Chip { name: "GP106", fam: Fam::Pascal },
    Chip { name: "GP107", fam: Fam::Pascal },
    Chip { name: "GP108", fam: Fam::Pascal },
    Chip { name: "GP10B", fam: Fam::Pascal },
    Chip { name: "GV100", fam: Fam::Volta },
    Chip { name: "TU102", fam: Fam::Turing },
    Chip { name: "TU104", fam: Fam::Turing },
    Chip { name: "TU106", fam: Fam::Turing },
    Chip { name: "TU117", fam: Fam::Turing },
    Chip { name: "TU116", fam: Fam::Turing },
    Chip { name: "GA100", fam: Fam::Ampere },
    Chip { name: "GA102", fam: Fam::Ampere },
    Chip { name: "GA103", fam: Fam::Ampere },
    Chip { name: "GA104", fam: Fam::Ampere },
    Chip { name: "GA106", fam: Fam::Ampere },
    Chip { name: "GA107", fam: Fam::Ampere },
    Chip { name: "GH100", fam: Fam::Blackwell },
    Chip { name: "AD102", fam: Fam::Ampere },
    Chip { name: "AD103", fam: Fam::Ampere },
    Chip { name: "AD104", fam: Fam::Ampere },
    Chip { name: "AD106", fam: Fam::Ampere },
    Chip { name: "AD107", fam: Fam::Ampere },
    Chip { name: "GB100", fam: Fam::Blackwell },
    Chip { name: "GB102", fam: Fam::Blackwell },
    Chip { name: "GB202", fam: Fam::Blackwell },
    Chip { name: "GB203", fam: Fam::Blackwell },
    Chip { name: "GB205", fam: Fam::Blackwell },
    Chip { name: "GB206", fam: Fam::Blackwell },
    Chip { name: "GB207", fam: Fam::Blackwell },
    Chip { name: "Mali T600", fam: Fam::Midgard },
    Chip { name: "Mali T620", fam: Fam::Midgard },
    Chip { name: "Mali T720", fam: Fam::Midgard },
    Chip { name: "Mali T760", fam: Fam::Midgard },
    Chip { name: "Mali T820", fam: Fam::Midgard },
    Chip { name: "Mali T830", fam: Fam::Midgard },
    Chip { name: "Mali T860", fam: Fam::Midgard },
    Chip { name: "Mali T880", fam: Fam::Midgard },
    Chip { name: "Mali G71", fam: Fam::Bifrost },
    Chip { name: "Mali G72", fam: Fam::Bifrost },
    Chip { name: "Mali G51", fam: Fam::Bifrost },
    Chip { name: "Mali G31", fam: Fam::Bifrost },
    Chip { name: "Mali G76", fam: Fam::Bifrost },
    Chip { name: "Mali G52", fam: Fam::Bifrost },
    Chip { name: "Mali G52 r1", fam: Fam::Bifrost },
    Chip { name: "Mali G57", fam: Fam::Valhall },
    Chip { name: "Mali G68", fam: Fam::Valhall },
    Chip { name: "Mali G710", fam: Fam::ValhallCsf },
    Chip { name: "Mali G610", fam: Fam::ValhallCsf },
    Chip { name: "Mali G310", fam: Fam::ValhallCsf },
    Chip { name: "Mali G715", fam: Fam::ValhallCsf },
    Chip { name: "Mali G720", fam: Fam::ValhallCsf },
    Chip { name: "Mali G925", fam: Fam::ValhallCsf },
    Chip { name: "Mali G1-Ultra", fam: Fam::ValhallCsf },
    Chip { name: "Mali G1-Premium", fam: Fam::ValhallCsf },
    Chip { name: "Mali G1-Pro", fam: Fam::ValhallCsf },
];

#[rustfmt::skip]
pub static PCI_0014: [(u16, u16); 2] = [
    (0x7a06, 0), (0x7a36, 0),
];

#[rustfmt::skip]
pub static PCI_0731: [(u16, u16); 2] = [
    (0x7200, 1), (0x9100, 2),
];

#[rustfmt::skip]
pub static PCI_1002: [(u16, u16); 996] = [
    (0x1114, 3), (0x1304, 4), (0x1305, 4), (0x1306, 4), (0x1307, 4), (0x1309, 4), (0x130a, 4), (0x130b, 4), (0x130c, 4), (0x130d, 4), (0x130e, 4),
    (0x130f, 4), (0x1310, 4), (0x1311, 4), (0x1312, 4), (0x1313, 4), (0x1315, 4), (0x1316, 4), (0x1317, 4), (0x1318, 4), (0x131b, 4), (0x131c, 4),
    (0x131d, 4), (0x13c0, 5), (0x13db, 6), (0x13f9, 6), (0x13fa, 6), (0x13fb, 6), (0x13fc, 6), (0x13fe, 6), (0x143f, 6), (0x1506, 7), (0x150e, 8),
    (0x1586, 9), (0x15bf, 10), (0x15c8, 10), (0x15d8, 11), (0x15dd, 11), (0x15e7, 12), (0x1636, 12), (0x1638, 12), (0x163f, 13), (0x164c, 12),
    (0x164d, 14), (0x164e, 15), (0x164f, 10), (0x1681, 14), (0x1900, 16), (0x1901, 16), (0x1902, 3), (0x190b, 17), (0x3150, 18), (0x3151, 18),
    (0x3152, 18), (0x3154, 18), (0x3155, 18), (0x3e50, 18), (0x3e54, 18), (0x4136, 19), (0x4137, 20), (0x4144, 21), (0x4145, 21), (0x4146, 21),
    (0x4147, 21), (0x4148, 22), (0x4149, 22), (0x414a, 22), (0x414b, 22), (0x4150, 23), (0x4151, 23), (0x4152, 23), (0x4153, 23), (0x4154, 23),
    (0x4155, 23), (0x4156, 23), (0x4237, 20), (0x4242, 24), (0x4336, 19), (0x4337, 20), (0x4354, 25), (0x4358, 25), (0x4437, 20), (0x4554, 25),
    (0x4742, 25), (0x4744, 25), (0x4749, 25), (0x474c, 25), (0x474d, 25), (0x474e, 25), (0x474f, 25), (0x4750, 25), (0x4751, 25), (0x4752, 25),
    (0x4753, 25), (0x4754, 25), (0x4755, 25), (0x4756, 25), (0x4757, 25), (0x4758, 25), (0x4759, 25), (0x475a, 25), (0x4966, 26), (0x4967, 26),
    (0x4a48, 27), (0x4a49, 27), (0x4a4a, 27), (0x4a4b, 27), (0x4a4c, 27), (0x4a4d, 27), (0x4a4e, 27), (0x4a4f, 27), (0x4a50, 27), (0x4a54, 27),
    (0x4b48, 27), (0x4b49, 27), (0x4b4a, 27), (0x4b4b, 27), (0x4b4c, 27), (0x4c42, 25), (0x4c44, 25), (0x4c45, 28), (0x4c46, 28), (0x4c47, 25),
    (0x4c49, 25), (0x4c4d, 25), (0x4c4e, 25), (0x4c50, 25), (0x4c51, 25), (0x4c52, 25), (0x4c53, 25), (0x4c54, 25), (0x4c57, 29), (0x4c58, 29),
    (0x4c59, 30), (0x4c5a, 30), (0x4c64, 26), (0x4c66, 26), (0x4c67, 26), (0x4d46, 28), (0x4d4c, 28), (0x4e44, 21), (0x4e45, 21), (0x4e46, 21),
    (0x4e47, 21), (0x4e48, 22), (0x4e49, 22), (0x4e4a, 22), (0x4e4b, 22), (0x4e50, 23), (0x4e51, 23), (0x4e52, 23), (0x4e53, 23), (0x4e54, 23),
    (0x4e56, 23), (0x5041, 28), (0x5042, 28), (0x5043, 28), (0x5044, 28), (0x5045, 28), (0x5046, 28), (0x5047, 28), (0x5048, 28), (0x5049, 28),
    (0x504a, 28), (0x504b, 28), (0x504c, 28), (0x504d, 28), (0x504e, 28), (0x504f, 28), (0x5050, 28), (0x5051, 28), (0x5052, 28), (0x5053, 28),
    (0x5054, 28), (0x5055, 28), (0x5056, 28), (0x5057, 28), (0x5058, 28), (0x5144, 31), (0x5145, 31), (0x5146, 31), (0x5147, 31), (0x5148, 24),
    (0x514c, 24), (0x514d, 24), (0x5157, 29), (0x5158, 29), (0x5159, 30), (0x515a, 30), (0x515e, 30), (0x5245, 28), (0x5246, 28), (0x5247, 28),
    (0x524b, 28), (0x524c, 28), (0x5345, 28), (0x5346, 28), (0x5347, 28), (0x5348, 28), (0x534b, 28), (0x534c, 28), (0x534d, 28), (0x534e, 28),
    (0x5446, 28), (0x544c, 28), (0x5452, 28), (0x5453, 28), (0x5454, 28), (0x5455, 28), (0x5460, 18), (0x5462, 18), (0x5464, 18), (0x5548, 32),
    (0x5549, 32), (0x554a, 32), (0x554b, 32), (0x554c, 32), (0x554d, 32), (0x554e, 32), (0x554f, 32), (0x5550, 32), (0x5551, 32), (0x5552, 32),
    (0x5554, 32), (0x564a, 33), (0x564b, 33), (0x564f, 33), (0x5652, 33), (0x5653, 33), (0x5654, 25), (0x5655, 25), (0x5656, 25), (0x5657, 33),
    (0x5834, 34), (0x5835, 34), (0x5954, 35), (0x5955, 35), (0x5960, 36), (0x5961, 36), (0x5962, 36), (0x5964, 36), (0x5965, 36), (0x5969, 30),
    (0x5974, 35), (0x5975, 35), (0x5a41, 37), (0x5a42, 37), (0x5a61, 37), (0x5a62, 37), (0x5b60, 18), (0x5b62, 18), (0x5b63, 18), (0x5b64, 18),
    (0x5b65, 18), (0x5c61, 36), (0x5c63, 36), (0x5d48, 32), (0x5d49, 32), (0x5d4a, 32), (0x5d4c, 32), (0x5d4d, 32), (0x5d4e, 32), (0x5d4f, 32),
    (0x5d50, 32), (0x5d52, 32), (0x5d57, 32), (0x5e48, 33), (0x5e4a, 33), (0x5e4b, 33), (0x5e4c, 33), (0x5e4d, 33), (0x5e4f, 33), (0x6600, 38),
    (0x6601, 38), (0x6602, 38), (0x6603, 38), (0x6604, 38), (0x6605, 38), (0x6606, 38), (0x6607, 38), (0x6608, 38), (0x6610, 38), (0x6611, 38),
    (0x6613, 38), (0x6617, 38), (0x6620, 38), (0x6621, 38), (0x6623, 38), (0x6631, 38), (0x6640, 39), (0x6641, 39), (0x6646, 39), (0x6647, 39),
    (0x6649, 39), (0x664d, 39), (0x6650, 39), (0x6651, 39), (0x6658, 39), (0x665c, 39), (0x665d, 39), (0x665f, 39), (0x6660, 40), (0x6663, 40),
    (0x6664, 40), (0x6665, 40), (0x6667, 40), (0x666f, 40), (0x66a0, 41), (0x66a1, 41), (0x66a2, 41), (0x66a3, 41), (0x66a4, 41), (0x66a7, 41),
    (0x66af, 41), (0x6700, 42), (0x6701, 42), (0x6702, 42), (0x6703, 42), (0x6704, 42), (0x6705, 42), (0x6706, 42), (0x6707, 42), (0x6708, 42),
    (0x6709, 42), (0x6718, 42), (0x6719, 42), (0x671c, 42), (0x671d, 42), (0x671f, 42), (0x6720, 43), (0x6721, 43), (0x6722, 43), (0x6723, 43),
    (0x6724, 43), (0x6725, 43), (0x6726, 43), (0x6727, 43), (0x6728, 43), (0x6729, 43), (0x6738, 43), (0x6739, 43), (0x673e, 43), (0x6740, 44),
    (0x6741, 44), (0x6742, 44), (0x6743, 44), (0x6744, 44), (0x6745, 44), (0x6746, 44), (0x6747, 44), (0x6748, 44), (0x6749, 44), (0x674a, 44),
    (0x6750, 44), (0x6751, 44), (0x6758, 44), (0x6759, 44), (0x675b, 44), (0x675d, 44), (0x675f, 44), (0x6760, 45), (0x6761, 45), (0x6762, 45),
    (0x6763, 45), (0x6764, 45), (0x6765, 45), (0x6766, 45), (0x6767, 45), (0x6768, 45), (0x6770, 45), (0x6771, 45), (0x6772, 45), (0x6778, 45),
    (0x6779, 45), (0x677b, 45), (0x6780, 46), (0x6784, 46), (0x6788, 46), (0x678a, 46), (0x6790, 46), (0x6791, 46), (0x6792, 46), (0x6798, 46),
    (0x6799, 46), (0x679a, 46), (0x679b, 46), (0x679e, 46), (0x679f, 46), (0x67a0, 47), (0x67a1, 47), (0x67a2, 47), (0x67a8, 47), (0x67a9, 47),
    (0x67aa, 47), (0x67b0, 47), (0x67b1, 47), (0x67b8, 47), (0x67b9, 47), (0x67ba, 47), (0x67be, 47), (0x67c0, 48), (0x67c1, 48), (0x67c2, 48),
    (0x67c4, 48), (0x67c7, 48), (0x67c8, 48), (0x67c9, 48), (0x67ca, 48), (0x67cc, 48), (0x67cf, 48), (0x67d0, 48), (0x67d4, 48), (0x67df, 48),
    (0x67e0, 49), (0x67e1, 49), (0x67e3, 49), (0x67e7, 49), (0x67e8, 49), (0x67e9, 49), (0x67eb, 49), (0x67ef, 49), (0x67ff, 49), (0x6800, 50),
    (0x6801, 50), (0x6802, 50), (0x6806, 50), (0x6808, 50), (0x6809, 50), (0x6810, 50), (0x6811, 50), (0x6816, 50), (0x6817, 50), (0x6818, 50),
    (0x6819, 50), (0x6820, 51), (0x6821, 51), (0x6822, 51), (0x6823, 51), (0x6824, 51), (0x6825, 51), (0x6826, 51), (0x6827, 51), (0x6828, 51),
    (0x6829, 51), (0x682a, 51), (0x682b, 51), (0x682c, 51), (0x682d, 51), (0x682f, 51), (0x6830, 51), (0x6831, 51), (0x6835, 51), (0x6837, 51),
    (0x6838, 51), (0x6839, 51), (0x683b, 51), (0x683d, 51), (0x683f, 51), (0x6840, 44), (0x6841, 44), (0x6842, 44), (0x6843, 44), (0x6849, 44),
    (0x684c, 50), (0x6850, 44), (0x6858, 44), (0x6859, 44), (0x6860, 52), (0x6861, 52), (0x6862, 52), (0x6863, 52), (0x6864, 52), (0x6867, 52),
    (0x6868, 52), (0x6869, 52), (0x686a, 52), (0x686b, 52), (0x686c, 52), (0x686d, 52), (0x686e, 52), (0x686f, 52), (0x687f, 52), (0x6880, 53),
    (0x6888, 53), (0x6889, 53), (0x688a, 53), (0x688c, 53), (0x688d, 53), (0x6898, 53), (0x6899, 53), (0x689b, 53), (0x689c, 54), (0x689d, 54),
    (0x689e, 53), (0x68a0, 55), (0x68a1, 55), (0x68a8, 55), (0x68a9, 55), (0x68b0, 55), (0x68b8, 55), (0x68b9, 55), (0x68ba, 55), (0x68be, 55),
    (0x68bf, 55), (0x68c0, 56), (0x68c1, 56), (0x68c7, 56), (0x68c8, 56), (0x68c9, 56), (0x68d8, 56), (0x68d9, 56), (0x68da, 56), (0x68de, 56),
    (0x68e0, 57), (0x68e1, 57), (0x68e4, 57), (0x68e5, 57), (0x68e8, 57), (0x68e9, 57), (0x68f1, 57), (0x68f2, 57), (0x68f8, 57), (0x68f9, 57),
    (0x68fa, 57), (0x68fe, 57), (0x6900, 58), (0x6901, 58), (0x6902, 58), (0x6903, 58), (0x6907, 58), (0x6920, 59), (0x6921, 59), (0x6928, 59),
    (0x6929, 59), (0x692b, 59), (0x692f, 59), (0x6930, 59), (0x6938, 59), (0x6939, 59), (0x693b, 59), (0x694c, 60), (0x694e, 60), (0x694f, 60),
    (0x6980, 61), (0x6981, 61), (0x6985, 61), (0x6986, 61), (0x6987, 61), (0x698f, 61), (0x6995, 61), (0x6997, 61), (0x699f, 61), (0x69a0, 62),
    (0x69a1, 62), (0x69a2, 62), (0x69a3, 62), (0x69af, 62), (0x6fdf, 48), (0x7100, 63), (0x7101, 63), (0x7102, 63), (0x7103, 63), (0x7104, 63),
    (0x7105, 63), (0x7106, 63), (0x7108, 63), (0x7109, 63), (0x710a, 63), (0x710b, 63), (0x710c, 63), (0x710e, 63), (0x710f, 63), (0x7140, 64),
    (0x7141, 64), (0x7142, 64), (0x7143, 64), (0x7144, 64), (0x7145, 64), (0x7146, 64), (0x7147, 64), (0x7149, 64), (0x714a, 64), (0x714b, 64),
    (0x714c, 64), (0x714d, 64), (0x714e, 64), (0x714f, 64), (0x7151, 64), (0x7152, 64), (0x7153, 64), (0x715e, 64), (0x715f, 64), (0x7180, 64),
    (0x7181, 64), (0x7183, 64), (0x7186, 64), (0x7187, 64), (0x7188, 64), (0x718a, 64), (0x718b, 64), (0x718c, 64), (0x718d, 64), (0x718f, 64),
    (0x7193, 64), (0x7196, 64), (0x719b, 64), (0x719f, 64), (0x71c0, 65), (0x71c1, 65), (0x71c2, 65), (0x71c3, 65), (0x71c4, 65), (0x71c5, 65),
    (0x71c6, 65), (0x71c7, 65), (0x71cd, 65), (0x71ce, 65), (0x71d2, 65), (0x71d4, 65), (0x71d5, 65), (0x71d6, 65), (0x71da, 65), (0x71de, 65),
    (0x7200, 64), (0x7210, 64), (0x7211, 64), (0x7240, 66), (0x7243, 66), (0x7244, 66), (0x7245, 66), (0x7246, 66), (0x7247, 66), (0x7248, 66),
    (0x7249, 66), (0x724a, 66), (0x724b, 66), (0x724c, 66), (0x724d, 66), (0x724e, 66), (0x724f, 66), (0x7280, 67), (0x7281, 68), (0x7283, 68),
    (0x7284, 66), (0x7287, 68), (0x7288, 67), (0x7289, 67), (0x728b, 67), (0x728c, 67), (0x7290, 68), (0x7291, 68), (0x7293, 68), (0x7297, 68),
    (0x7300, 69), (0x730f, 69), (0x7310, 70), (0x7312, 70), (0x7318, 70), (0x7319, 70), (0x731a, 70), (0x731b, 70), (0x731e, 70), (0x731f, 70),
    (0x7340, 71), (0x7341, 71), (0x7347, 71), (0x734f, 71), (0x7360, 72), (0x7362, 72), (0x7388, 73), (0x738c, 73), (0x738e, 73), (0x7390, 73),
    (0x73a0, 74), (0x73a1, 74), (0x73a2, 74), (0x73a3, 74), (0x73a5, 74), (0x73a8, 74), (0x73a9, 74), (0x73ab, 74), (0x73ac, 74), (0x73ad, 74),
    (0x73ae, 74), (0x73af, 74), (0x73bf, 74), (0x73c0, 75), (0x73c1, 75), (0x73c3, 75), (0x73ce, 75), (0x73da, 75), (0x73db, 75), (0x73dc, 75),
    (0x73dd, 75), (0x73de, 75), (0x73df, 75), (0x73e0, 76), (0x73e1, 76), (0x73e2, 76), (0x73e3, 76), (0x73e8, 76), (0x73e9, 76), (0x73ea, 76),
    (0x73eb, 76), (0x73ec, 76), (0x73ed, 76), (0x73ef, 76), (0x73f0, 77), (0x73ff, 76), (0x7408, 78), (0x740c, 78), (0x740f, 78), (0x7410, 78),
    (0x7420, 79), (0x7421, 79), (0x7422, 79), (0x7423, 79), (0x7424, 79), (0x743f, 79), (0x7448, 80), (0x7449, 80), (0x744a, 80), (0x744b, 80),
    (0x744c, 80), (0x745e, 80), (0x7460, 81), (0x7461, 81), (0x7470, 81), (0x747e, 81), (0x7480, 77), (0x7481, 77), (0x7483, 77), (0x7487, 77),
    (0x7489, 77), (0x748b, 77), (0x7499, 77), (0x749f, 77), (0x74a0, 82), (0x74a1, 82), (0x74a2, 82), (0x74a5, 82), (0x74a9, 82), (0x74b5, 82),
    (0x74b9, 82), (0x74bd, 82), (0x7550, 83), (0x7551, 83), (0x7590, 84), (0x75a0, 82), (0x75a3, 82), (0x75a8, 82), (0x7834, 34), (0x7835, 34),
    (0x791e, 85), (0x791f, 85), (0x793f, 86), (0x7941, 86), (0x7942, 86), (0x796c, 87), (0x796d, 87), (0x796e, 87), (0x796f, 87), (0x9400, 88),
    (0x9401, 88), (0x9402, 88), (0x9403, 88), (0x9405, 88), (0x940a, 88), (0x940b, 88), (0x940f, 88), (0x9440, 89), (0x9441, 89), (0x9442, 89),
    (0x9443, 89), (0x9444, 89), (0x9446, 89), (0x944a, 89), (0x944b, 89), (0x944c, 89), (0x944e, 89), (0x9450, 89), (0x9452, 89), (0x9456, 89),
    (0x945a, 89), (0x945b, 89), (0x945e, 89), (0x9460, 89), (0x9462, 89), (0x946a, 89), (0x946b, 89), (0x947a, 89), (0x947b, 89), (0x9480, 90),
    (0x9487, 90), (0x9488, 90), (0x9489, 90), (0x948a, 90), (0x948f, 90), (0x9490, 90), (0x9491, 90), (0x9495, 90), (0x9498, 90), (0x949c, 90),
    (0x949e, 90), (0x949f, 90), (0x94a0, 91), (0x94a1, 91), (0x94a3, 91), (0x94b1, 91), (0x94b3, 91), (0x94b4, 91), (0x94b5, 91), (0x94b9, 91),
    (0x94c0, 92), (0x94c1, 92), (0x94c3, 92), (0x94c4, 92), (0x94c5, 92), (0x94c6, 92), (0x94c7, 92), (0x94c8, 92), (0x94c9, 92), (0x94cb, 92),
    (0x94cc, 92), (0x94cd, 92), (0x9500, 93), (0x9501, 93), (0x9504, 93), (0x9505, 93), (0x9506, 93), (0x9507, 93), (0x9508, 93), (0x9509, 93),
    (0x950f, 93), (0x9511, 93), (0x9515, 93), (0x9517, 93), (0x9519, 93), (0x9540, 94), (0x9541, 94), (0x9542, 94), (0x954e, 94), (0x954f, 94),
    (0x9552, 94), (0x9553, 94), (0x9555, 94), (0x9557, 94), (0x955f, 94), (0x9580, 95), (0x9581, 95), (0x9583, 95), (0x9586, 95), (0x9587, 95),
    (0x9588, 95), (0x9589, 95), (0x958a, 95), (0x958b, 95), (0x958c, 95), (0x958d, 95), (0x958e, 95), (0x958f, 95), (0x9590, 96), (0x9591, 96),
    (0x9593, 96), (0x9595, 96), (0x9596, 96), (0x9597, 96), (0x9598, 96), (0x9599, 96), (0x959b, 96), (0x95c0, 97), (0x95c2, 97), (0x95c4, 97),
    (0x95c5, 97), (0x95c6, 97), (0x95c7, 97), (0x95c9, 97), (0x95cc, 97), (0x95cd, 97), (0x95ce, 97), (0x95cf, 97), (0x9610, 98), (0x9611, 98),
    (0x9612, 98), (0x9613, 98), (0x9614, 98), (0x9615, 98), (0x9616, 98), (0x9640, 99), (0x9641, 99), (0x9642, 100), (0x9643, 100), (0x9644, 100),
    (0x9645, 100), (0x9647, 99), (0x9648, 99), (0x9649, 100), (0x964a, 99), (0x964b, 99), (0x964c, 99), (0x964e, 99), (0x964f, 99), (0x9710, 101),
    (0x9711, 101), (0x9712, 101), (0x9713, 101), (0x9714, 101), (0x9715, 101), (0x9802, 102), (0x9803, 102), (0x9804, 102), (0x9805, 102),
    (0x9806, 102), (0x9807, 102), (0x9808, 102), (0x9809, 102), (0x980a, 102), (0x9830, 103), (0x9831, 103), (0x9832, 103), (0x9833, 103),
    (0x9834, 103), (0x9835, 103), (0x9836, 103), (0x9837, 103), (0x9838, 103), (0x9839, 103), (0x983a, 103), (0x983b, 103), (0x983c, 103),
    (0x983d, 103), (0x983e, 103), (0x983f, 103), (0x9850, 104), (0x9851, 104), (0x9852, 104), (0x9853, 104), (0x9854, 104), (0x9855, 104),
    (0x9856, 104), (0x9857, 104), (0x9858, 104), (0x9859, 104), (0x985a, 104), (0x985b, 104), (0x985c, 104), (0x985d, 104), (0x985e, 104),
    (0x985f, 104), (0x9870, 105), (0x9874, 105), (0x9875, 105), (0x9876, 105), (0x9877, 105), (0x98e4, 106), (0x9900, 107), (0x9901, 107),
    (0x9903, 107), (0x9904, 107), (0x9905, 107), (0x9906, 107), (0x9907, 107), (0x9908, 107), (0x9909, 107), (0x990a, 107), (0x990b, 107),
    (0x990c, 107), (0x990d, 107), (0x990e, 107), (0x990f, 107), (0x9910, 107), (0x9913, 107), (0x9917, 107), (0x9918, 107), (0x9919, 107),
    (0x9920, 108), (0x9922, 109), (0x9923, 108), (0x9924, 110), (0x9990, 107), (0x9991, 107), (0x9992, 107), (0x9993, 107), (0x9994, 107),
    (0x9995, 107), (0x9996, 107), (0x9997, 107), (0x9998, 107), (0x9999, 107), (0x999a, 107), (0x999b, 107), (0x999c, 107), (0x999d, 107),
    (0x99a0, 107), (0x99a2, 107), (0x99a4, 107),
];

#[rustfmt::skip]
pub static PCI_100B: [(u16, u16); 1] = [
    (0x0030, 111),
];

#[rustfmt::skip]
pub static PCI_1013: [(u16, u16); 11] = [
    (0x0038, 111), (0x00a0, 111), (0x00a4, 111), (0x00a8, 111), (0x00ac, 111), (0x00b8, 111), (0x00bc, 111), (0x00d0, 111), (0x00d4, 111),
    (0x00d6, 111), (0x1202, 111),
];

#[rustfmt::skip]
pub static PCI_1014: [(u16, u16); 4] = [
    (0x016e, 111), (0x0170, 111), (0x021b, 111), (0x021c, 111),
];

#[rustfmt::skip]
pub static PCI_1022: [(u16, u16); 1] = [
    (0x2081, 111),
];

#[rustfmt::skip]
pub static PCI_1023: [(u16, u16); 21] = [
    (0x8400, 112), (0x8420, 112), (0x8500, 112), (0x8520, 112), (0x8600, 112), (0x8620, 112), (0x8820, 112), (0x9320, 112), (0x9388, 112),
    (0x9397, 112), (0x939a, 112), (0x9440, 112), (0x9520, 112), (0x9525, 112), (0x9540, 112), (0x9660, 112), (0x9750, 112), (0x9850, 112),
    (0x9880, 112), (0x9910, 112), (0x9930, 112),
];

#[rustfmt::skip]
pub static PCI_102B: [(u16, u16); 19] = [
    (0x0519, 113), (0x051a, 113), (0x051b, 113), (0x051f, 113), (0x0520, 114), (0x0521, 114), (0x0522, 114), (0x0524, 114), (0x0525, 113),
    (0x0530, 114), (0x0532, 114), (0x0533, 114), (0x0534, 114), (0x0536, 114), (0x0538, 114), (0x053a, 114), (0x1000, 113), (0x1001, 113),
    (0x2527, 113),
];

#[rustfmt::skip]
pub static PCI_102C: [(u16, u16); 2] = [
    (0x00c0, 111), (0x00e0, 111),
];

#[rustfmt::skip]
pub static PCI_1039: [(u16, u16); 10] = [
    (0x0300, 115), (0x0310, 115), (0x0315, 115), (0x0325, 115), (0x0330, 115), (0x5300, 115), (0x5315, 115), (0x6300, 115), (0x6325, 115),
    (0x6330, 115),
];

#[rustfmt::skip]
pub static PCI_104A: [(u16, u16); 1] = [
    (0x0010, 111),
];

#[rustfmt::skip]
pub static PCI_104C: [(u16, u16); 1] = [
    (0x3d07, 111),
];

#[rustfmt::skip]
pub static PCI_1078: [(u16, u16); 1] = [
    (0x0104, 111),
];

#[rustfmt::skip]
pub static PCI_10C8: [(u16, u16); 9] = [
    (0x0001, 111), (0x0002, 111), (0x0003, 111), (0x0004, 111), (0x0005, 111), (0x0006, 111), (0x0016, 111), (0x0025, 111), (0x0083, 111),
];

#[rustfmt::skip]
pub static PCI_10E0: [(u16, u16); 2] = [
    (0x9128, 111), (0x9135, 111),
];

#[rustfmt::skip]
pub static PCI_10EA: [(u16, u16); 4] = [
    (0x1682, 111), (0x2000, 111), (0x2010, 111), (0x5000, 111),
];

#[rustfmt::skip]
pub static PCI_1106: [(u16, u16); 13] = [
    (0x1122, 116), (0x3108, 116), (0x3118, 116), (0x3122, 116), (0x3157, 116), (0x3225, 116), (0x3230, 116), (0x3343, 116), (0x3344, 116),
    (0x3371, 116), (0x5122, 116), (0x7122, 116), (0x7205, 116),
];

#[rustfmt::skip]
pub static PCI_121A: [(u16, u16); 5] = [
    (0x0001, 117), (0x0002, 117), (0x0003, 117), (0x0005, 117), (0x0009, 117),
];

#[rustfmt::skip]
pub static PCI_1234: [(u16, u16); 1] = [
    (0x1111, 118),
];

#[rustfmt::skip]
pub static PCI_126F: [(u16, u16); 6] = [
    (0x0710, 111), (0x0712, 111), (0x0720, 111), (0x0750, 119), (0x0768, 119), (0x0770, 119),
];

#[rustfmt::skip]
pub static PCI_12D2: [(u16, u16); 2] = [
    (0x0018, 120), (0x0019, 120),
];

#[rustfmt::skip]
pub static PCI_1414: [(u16, u16); 1] = [
    (0x5353, 121),
];

#[rustfmt::skip]
pub static PCI_15AD: [(u16, u16); 2] = [
    (0x0405, 122), (0x0406, 122),
];

#[rustfmt::skip]
pub static PCI_19E5: [(u16, u16); 1] = [
    (0x1711, 114),
];

#[rustfmt::skip]
pub static PCI_1A03: [(u16, u16); 2] = [
    (0x2000, 114), (0x2010, 114),
];

#[rustfmt::skip]
pub static PCI_1AF4: [(u16, u16); 1] = [
    (0x1050, 123),
];

#[rustfmt::skip]
pub static PCI_1B36: [(u16, u16); 1] = [
    (0x0100, 124),
];

#[rustfmt::skip]
pub static PCI_1BD4: [(u16, u16); 1] = [
    (0x0750, 114),
];

#[rustfmt::skip]
pub static PCI_1D17: [(u16, u16); 1] = [
    (0x3d00, 125),
];

#[rustfmt::skip]
pub static PCI_1DB7: [(u16, u16); 2] = [
    (0xdc22, 126), (0xdc3e, 126),
];

#[rustfmt::skip]
pub static PCI_3D3D: [(u16, u16); 3] = [
    (0x0007, 111), (0x0009, 111), (0x000a, 111),
];

#[rustfmt::skip]
pub static PCI_5333: [(u16, u16); 38] = [
    (0x5631, 127), (0x8810, 127), (0x8811, 127), (0x8812, 127), (0x8814, 127), (0x883d, 127), (0x8901, 127), (0x8902, 127), (0x8904, 127),
    (0x8a01, 127), (0x8a10, 127), (0x8a11, 127), (0x8a12, 127), (0x8a13, 127), (0x8a20, 127), (0x8a21, 127), (0x8a22, 127), (0x8a25, 127),
    (0x8a26, 127), (0x8c01, 127), (0x8c10, 127), (0x8c11, 127), (0x8c12, 127), (0x8c13, 127), (0x8c22, 127), (0x8c24, 127), (0x8c26, 127),
    (0x8c2a, 127), (0x8c2b, 127), (0x8c2c, 127), (0x8c2d, 127), (0x8c2e, 127), (0x8c2f, 127), (0x8d01, 127), (0x8d02, 127), (0x8d03, 127),
    (0x8d04, 127), (0x9102, 127),
];

#[rustfmt::skip]
pub static PCI_6766: [(u16, u16); 8] = [
    (0x3d00, 125), (0x3d02, 125), (0x3d03, 125), (0x3d04, 125), (0x3d06, 125), (0x3d07, 125), (0x3d08, 125), (0x3d0e, 125),
];

#[rustfmt::skip]
pub static PCI_8086: [(u16, u16); 481] = [
    (0x0042, 128), (0x0046, 128), (0x00d1, 129), (0x0102, 130), (0x0106, 130), (0x010a, 130), (0x0112, 131), (0x0116, 131), (0x0122, 131),
    (0x0126, 131), (0x0130, 132), (0x0131, 132), (0x0132, 132), (0x0133, 132), (0x0134, 132), (0x0135, 132), (0x0136, 132), (0x0137, 132),
    (0x0152, 133), (0x0156, 133), (0x015a, 133), (0x0162, 134), (0x0166, 134), (0x016a, 134), (0x0402, 135), (0x0406, 135), (0x040a, 135),
    (0x040b, 135), (0x040e, 135), (0x0412, 136), (0x0416, 136), (0x041a, 136), (0x041b, 136), (0x041e, 136), (0x0422, 137), (0x0426, 137),
    (0x042a, 137), (0x042b, 137), (0x042e, 137), (0x0a02, 135), (0x0a06, 135), (0x0a0a, 135), (0x0a0b, 135), (0x0a0e, 135), (0x0a12, 136),
    (0x0a16, 136), (0x0a1a, 136), (0x0a1b, 136), (0x0a1e, 136), (0x0a22, 137), (0x0a26, 137), (0x0a2a, 137), (0x0a2b, 137), (0x0a2e, 137),
    (0x0a84, 138), (0x0b69, 139), (0x0b6e, 139), (0x0bd4, 139), (0x0bd5, 139), (0x0bd6, 139), (0x0bd7, 139), (0x0bd8, 139), (0x0bd9, 139),
    (0x0bda, 139), (0x0bdb, 139), (0x0be0, 139), (0x0be1, 139), (0x0be2, 132), (0x0be3, 132), (0x0be4, 132), (0x0be5, 139), (0x0be6, 132),
    (0x0be7, 132), (0x0be8, 132), (0x0be9, 132), (0x0bea, 132), (0x0beb, 132), (0x0bec, 132), (0x0bed, 132), (0x0bee, 132), (0x0bef, 132),
    (0x0c02, 135), (0x0c06, 135), (0x0c0a, 135), (0x0c0b, 135), (0x0c0e, 135), (0x0c12, 136), (0x0c16, 136), (0x0c1a, 136), (0x0c1b, 136),
    (0x0c1e, 136), (0x0c22, 137), (0x0c26, 137), (0x0c2a, 137), (0x0c2b, 137), (0x0c2e, 137), (0x0d02, 135), (0x0d06, 135), (0x0d0a, 135),
    (0x0d0b, 135), (0x0d0e, 135), (0x0d12, 136), (0x0d16, 136), (0x0d1a, 136), (0x0d1b, 136), (0x0d1e, 136), (0x0d22, 137), (0x0d26, 137),
    (0x0d2a, 137), (0x0d2b, 137), (0x0d2e, 137), (0x0f30, 140), (0x0f31, 140), (0x0f32, 140), (0x0f33, 140), (0x1102, 129), (0x1112, 129),
    (0x1132, 141), (0x122d, 113), (0x1602, 142), (0x1606, 142), (0x160a, 142), (0x160b, 142), (0x160d, 142), (0x160e, 142), (0x1612, 143),
    (0x1616, 143), (0x161a, 143), (0x161b, 143), (0x161d, 143), (0x161e, 143), (0x1622, 144), (0x1626, 144), (0x162a, 144), (0x162b, 144),
    (0x162d, 144), (0x162e, 144), (0x1632, 145), (0x1636, 145), (0x163a, 145), (0x163b, 145), (0x163d, 145), (0x163e, 145), (0x1902, 146),
    (0x1906, 146), (0x190a, 146), (0x190b, 146), (0x190e, 146), (0x1912, 147), (0x1913, 146), (0x1915, 146), (0x1916, 147), (0x1917, 146),
    (0x191a, 147), (0x191b, 147), (0x191d, 147), (0x191e, 147), (0x1921, 147), (0x1923, 148), (0x1926, 148), (0x1927, 148), (0x192a, 148),
    (0x192b, 148), (0x192d, 148), (0x1932, 149), (0x193a, 149), (0x193b, 149), (0x193d, 149), (0x1a84, 138), (0x1a85, 138), (0x22b0, 150),
    (0x22b1, 150), (0x22b2, 150), (0x22b3, 150), (0x2562, 151), (0x2572, 151), (0x2582, 152), (0x258a, 152), (0x2592, 152), (0x2772, 152),
    (0x27a2, 152), (0x27ae, 152), (0x2972, 153), (0x2982, 153), (0x2992, 153), (0x29a2, 153), (0x29b2, 152), (0x29c2, 152), (0x29d2, 152),
    (0x2a02, 153), (0x2a12, 153), (0x2a42, 153), (0x2e02, 153), (0x2e12, 153), (0x2e22, 153), (0x2e32, 153), (0x2e42, 153), (0x2e92, 153),
    (0x3184, 154), (0x3185, 154), (0x3577, 151), (0x3582, 151), (0x358e, 151), (0x3e90, 155), (0x3e91, 156), (0x3e92, 156), (0x3e93, 155),
    (0x3e94, 156), (0x3e96, 156), (0x3e98, 156), (0x3e99, 155), (0x3e9a, 156), (0x3e9b, 156), (0x3e9c, 155), (0x3ea0, 156), (0x3ea1, 155),
    (0x3ea2, 157), (0x3ea3, 156), (0x3ea4, 155), (0x3ea5, 157), (0x3ea6, 157), (0x3ea7, 157), (0x3ea8, 157), (0x3ea9, 156), (0x4100, 132),
    (0x4101, 132), (0x4102, 132), (0x4103, 132), (0x4104, 132), (0x4105, 132), (0x4106, 132), (0x4107, 132), (0x4108, 132), (0x4500, 158),
    (0x4541, 158), (0x4551, 158), (0x4555, 158), (0x4557, 158), (0x4570, 158), (0x4571, 158), (0x4626, 159), (0x4628, 159), (0x462a, 159),
    (0x4680, 159), (0x4682, 159), (0x4688, 159), (0x468a, 159), (0x468b, 159), (0x4690, 159), (0x4692, 159), (0x4693, 159), (0x46a0, 159),
    (0x46a1, 159), (0x46a2, 159), (0x46a3, 159), (0x46a6, 159), (0x46a8, 159), (0x46aa, 159), (0x46b0, 159), (0x46b1, 159), (0x46b2, 159),
    (0x46b3, 159), (0x46c0, 159), (0x46c1, 159), (0x46c2, 159), (0x46c3, 159), (0x46d0, 159), (0x46d1, 159), (0x46d2, 159), (0x46d3, 159),
    (0x46d4, 159), (0x4905, 160), (0x4906, 160), (0x4907, 160), (0x4908, 160), (0x4909, 160), (0x4c80, 161), (0x4c8a, 161), (0x4c8b, 161),
    (0x4c8c, 161), (0x4c90, 161), (0x4c9a, 161), (0x4e51, 158), (0x4e55, 158), (0x4e57, 158), (0x4e61, 158), (0x4e71, 158), (0x5690, 162),
    (0x5691, 162), (0x5692, 162), (0x5693, 162), (0x5694, 162), (0x5695, 162), (0x5696, 162), (0x5697, 162), (0x56a0, 162), (0x56a1, 162),
    (0x56a2, 162), (0x56a3, 162), (0x56a4, 162), (0x56a5, 162), (0x56a6, 162), (0x56b0, 162), (0x56b1, 162), (0x56b2, 162), (0x56b3, 162),
    (0x56ba, 162), (0x56bb, 162), (0x56bc, 162), (0x56bd, 162), (0x56be, 162), (0x56bf, 162), (0x56c0, 162), (0x56c1, 162), (0x56c2, 162),
    (0x5902, 163), (0x5906, 163), (0x5908, 163), (0x590a, 163), (0x590b, 163), (0x590e, 163), (0x5912, 164), (0x5913, 163), (0x5915, 163),
    (0x5916, 164), (0x5917, 164), (0x591a, 164), (0x591b, 164), (0x591c, 164), (0x591d, 164), (0x591e, 164), (0x5921, 164), (0x5923, 165),
    (0x5926, 165), (0x5927, 165), (0x593b, 166), (0x5a40, 167), (0x5a41, 167), (0x5a42, 167), (0x5a44, 167), (0x5a49, 167), (0x5a4a, 167),
    (0x5a4c, 167), (0x5a50, 167), (0x5a51, 167), (0x5a52, 167), (0x5a54, 167), (0x5a59, 167), (0x5a5a, 167), (0x5a5c, 167), (0x5a84, 138),
    (0x5a85, 138), (0x6420, 168), (0x64a0, 168), (0x64b0, 168), (0x674c, 169), (0x674d, 169), (0x674e, 169), (0x674f, 169), (0x6750, 169),
    (0x7121, 141), (0x7123, 141), (0x7125, 141), (0x7800, 129), (0x7d40, 170), (0x7d41, 171), (0x7d45, 170), (0x7d51, 171), (0x7d55, 170),
    (0x7d60, 170), (0x7d67, 171), (0x7dd1, 171), (0x7dd5, 170), (0x8108, 132), (0x8109, 132), (0x87c0, 164), (0x87ca, 156), (0x8a50, 172),
    (0x8a51, 172), (0x8a52, 172), (0x8a53, 172), (0x8a54, 172), (0x8a56, 172), (0x8a57, 172), (0x8a58, 172), (0x8a59, 172), (0x8a5a, 172),
    (0x8a5b, 172), (0x8a5c, 172), (0x8a5d, 172), (0x8a70, 172), (0x8a71, 172), (0x9a40, 173), (0x9a49, 173), (0x9a59, 173), (0x9a60, 174),
    (0x9a68, 174), (0x9a70, 174), (0x9a78, 173), (0x9ac0, 173), (0x9ac9, 173), (0x9ad9, 173), (0x9af8, 173), (0x9b21, 175), (0x9b41, 176),
    (0x9ba2, 175), (0x9ba4, 175), (0x9ba5, 175), (0x9ba8, 175), (0x9baa, 175), (0x9bac, 175), (0x9bc2, 176), (0x9bc4, 176), (0x9bc5, 176),
    (0x9bc6, 176), (0x9bc8, 176), (0x9bca, 176), (0x9bcc, 176), (0x9be6, 176), (0x9bf6, 176), (0xa001, 177), (0xa011, 177), (0xa720, 178),
    (0xa721, 178), (0xa780, 178), (0xa781, 178), (0xa782, 178), (0xa783, 178), (0xa788, 178), (0xa789, 178), (0xa78a, 178), (0xa78b, 178),
    (0xa7a0, 178), (0xa7a1, 178), (0xa7a8, 178), (0xa7a9, 178), (0xa7aa, 178), (0xa7ab, 178), (0xa7ac, 178), (0xa7ad, 178), (0xb080, 179),
    (0xb081, 179), (0xb082, 179), (0xb083, 179), (0xb084, 179), (0xb085, 179), (0xb086, 179), (0xb087, 179), (0xb08f, 179), (0xb090, 179),
    (0xb0a0, 179), (0xb0a1, 179), (0xb0b0, 179), (0xb640, 171), (0xd740, 180), (0xd741, 180), (0xd742, 180), (0xd743, 180), (0xd745, 180),
    (0xd74a, 180), (0xd74b, 180), (0xd750, 180), (0xd751, 180), (0xd752, 180), (0xd753, 180), (0xd75f, 180), (0xe202, 181), (0xe209, 181),
    (0xe20b, 181), (0xe20c, 181), (0xe20d, 181), (0xe210, 181), (0xe211, 181), (0xe212, 181), (0xe216, 181), (0xe220, 181), (0xe221, 181),
    (0xe222, 181), (0xe223, 181), (0xfd80, 179), (0xfd81, 179),
];

#[rustfmt::skip]
pub static PCI_80EE: [(u16, u16); 1] = [
    (0xbeef, 182),
];

#[rustfmt::skip]
pub static PCI_EDD8: [(u16, u16); 1] = [
    (0xa099, 111),
];

/// (produttore, modelli in ordine: modello e indice in `CHIPS`)
pub static PCI: [(u16, &[(u16, u16)]); 37] = [
    (0x0014, &PCI_0014),
    (0x0731, &PCI_0731),
    (0x1002, &PCI_1002),
    (0x100b, &PCI_100B),
    (0x1013, &PCI_1013),
    (0x1014, &PCI_1014),
    (0x1022, &PCI_1022),
    (0x1023, &PCI_1023),
    (0x102b, &PCI_102B),
    (0x102c, &PCI_102C),
    (0x1039, &PCI_1039),
    (0x104a, &PCI_104A),
    (0x104c, &PCI_104C),
    (0x1078, &PCI_1078),
    (0x10c8, &PCI_10C8),
    (0x10e0, &PCI_10E0),
    (0x10ea, &PCI_10EA),
    (0x1106, &PCI_1106),
    (0x121a, &PCI_121A),
    (0x1234, &PCI_1234),
    (0x126f, &PCI_126F),
    (0x12d2, &PCI_12D2),
    (0x1414, &PCI_1414),
    (0x15ad, &PCI_15AD),
    (0x19e5, &PCI_19E5),
    (0x1a03, &PCI_1A03),
    (0x1af4, &PCI_1AF4),
    (0x1b36, &PCI_1B36),
    (0x1bd4, &PCI_1BD4),
    (0x1d17, &PCI_1D17),
    (0x1db7, &PCI_1DB7),
    (0x3d3d, &PCI_3D3D),
    (0x5333, &PCI_5333),
    (0x6766, &PCI_6766),
    (0x8086, &PCI_8086),
    (0x80ee, &PCI_80EE),
    (0xedd8, &PCI_EDD8),
];

/// Marche note anche senza il modello: la famiglia è la più recente.

#[rustfmt::skip]
pub static VENDORS: [(u16, Fam); 11] = [
    (0x1002, Fam::Gfx12), (0x10de, Fam::Blackwell), (0x8086, Fam::IntelXe2), (0x1ed5, Fam::Moore), (0x0731, Fam::Jingjia), (0x6766, Fam::Arise),
    (0x1d17, Fam::Arise), (0x1a03, Fam::Bmc), (0x4c54, Fam::Cinesi), (0x8510, Fam::Cinesi), (0x1ec8, Fam::Cinesi),
];

#[rustfmt::skip]
pub static NVIDIA: [(u16, u16); 103] = [
    (0x004, 183), (0x005, 184), (0x010, 185), (0x011, 186), (0x015, 187), (0x017, 188), (0x018, 189), (0x01a, 190), (0x01f, 191), (0x020, 192),
    (0x025, 193), (0x028, 194), (0x02a, 195), (0x030, 196), (0x031, 197), (0x034, 198), (0x035, 199), (0x036, 200), (0x040, 201), (0x041, 202),
    (0x042, 203), (0x043, 204), (0x044, 205), (0x045, 206), (0x046, 207), (0x047, 208), (0x049, 209), (0x04a, 210), (0x04b, 211), (0x04c, 212),
    (0x04e, 213), (0x050, 214), (0x063, 215), (0x067, 216), (0x068, 217), (0x084, 218), (0x086, 219), (0x092, 220), (0x094, 221), (0x096, 222),
    (0x098, 223), (0x0a0, 224), (0x0a3, 225), (0x0a5, 226), (0x0a8, 227), (0x0aa, 228), (0x0ac, 229), (0x0af, 230), (0x0c0, 231), (0x0c1, 232),
    (0x0c3, 233), (0x0c4, 234), (0x0c8, 235), (0x0ce, 236), (0x0cf, 237), (0x0d7, 238), (0x0d9, 239), (0x0e4, 240), (0x0e6, 241), (0x0e7, 242),
    (0x0ea, 243), (0x0f0, 244), (0x0f1, 245), (0x106, 246), (0x108, 247), (0x117, 248), (0x118, 249), (0x120, 250), (0x124, 251), (0x126, 252),
    (0x12b, 253), (0x130, 254), (0x132, 255), (0x134, 256), (0x136, 257), (0x137, 258), (0x138, 259), (0x13b, 260), (0x140, 261), (0x162, 262),
    (0x164, 263), (0x166, 264), (0x167, 265), (0x168, 266), (0x170, 267), (0x172, 268), (0x173, 269), (0x174, 270), (0x176, 271), (0x177, 272),
    (0x180, 273), (0x192, 274), (0x193, 275), (0x194, 276), (0x196, 277), (0x197, 278), (0x1a0, 279), (0x1a2, 280), (0x1b2, 281), (0x1b3, 282),
    (0x1b5, 283), (0x1b6, 284), (0x1b7, 285),
];

#[rustfmt::skip]
pub static MALI: [(u32, u16); 27] = [
    (0x600, 286), (0x620, 287), (0x720, 288), (0x750, 289), (0x820, 290), (0x830, 291), (0x860, 292), (0x880, 293), (0x6000, 294), (0x6201, 295),
    (0x7000, 296), (0x7003, 297), (0x7201, 298), (0x7202, 299), (0x7402, 300), (0x9001, 301), (0x9003, 301), (0x9204, 302), (0xa802, 303),
    (0xa807, 304), (0xac04, 305), (0xb802, 306), (0xc800, 307), (0xd800, 308), (0xe800, 309), (0xe801, 310), (0xe803, 311),
];

#[rustfmt::skip]
pub static OF: [(&str, Fam); 35] = [
    ("apple,agx-t6000", Fam::Agx), ("apple,agx-t6001", Fam::Agx), ("apple,agx-t6002", Fam::Agx), ("apple,agx-t6020", Fam::Agx),
    ("apple,agx-t6021", Fam::Agx), ("apple,agx-t6022", Fam::Agx), ("apple,agx-t8103", Fam::Agx), ("apple,agx-t8112", Fam::Agx),
    ("arm,mali-400", Fam::Utgard), ("arm,mali-450", Fam::Utgard), ("arm,mali-bifrost", Fam::Bifrost), ("arm,mali-t604", Fam::Midgard),
    ("arm,mali-t624", Fam::Midgard), ("arm,mali-t628", Fam::Midgard), ("arm,mali-t720", Fam::Midgard), ("arm,mali-t760", Fam::Midgard),
    ("arm,mali-t820", Fam::Midgard), ("arm,mali-t830", Fam::Midgard), ("arm,mali-t860", Fam::Midgard), ("arm,mali-t880", Fam::Midgard),
    ("arm,mali-valhall-csf", Fam::ValhallCsf), ("arm,mali-valhall-jm", Fam::Valhall), ("brcm,2711-v3d", Fam::V3d), ("brcm,2712-v3d", Fam::V3d),
    ("brcm,7268-v3d", Fam::V3d), ("brcm,7278-v3d", Fam::V3d), ("brcm,bcm2835-v3d", Fam::Vc4), ("brcm,cygnus-v3d", Fam::Vc4),
    ("brcm,vc4-v3d", Fam::Vc4), ("img,img-axe", Fam::Rogue), ("img,img-rogue", Fam::Rogue), ("nvidia,tegra114-gr3d", Fam::TegraUlp),
    ("nvidia,tegra20-gr3d", Fam::TegraUlp), ("nvidia,tegra30-gr3d", Fam::TegraUlp), ("vivante,gc", Fam::Vivante),
];
