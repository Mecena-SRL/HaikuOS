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
    Family { fam: Fam::IntelXe, maker: "Intel", name: "Xe LP, Iris Xe", years: "2020-2024", fw: W::None, reuse: U::Free, goal: G::Full },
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
pub static CHIPS: [Chip; 313] = [
    Chip { name: "7A1000 e 7A2000", fam: Fam::Loongson },
    Chip { name: "JM7200", fam: Fam::Jingjia },
    Chip { name: "JM7200 e JM9", fam: Fam::Jingjia },
    Chip { name: "Krackan", fam: Fam::Gfx11 },
    Chip { name: "Kaveri", fam: Fam::Gfx7 },
    Chip { name: "Granite Ridge", fam: Fam::Gfx103 },
    Chip { name: "Cyan Skillfish", fam: Fam::Gfx10 },
    Chip { name: "Sephiroth", fam: Fam::Gfx103 },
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
pub static PCI_1002: [(u16, u16); 997] = [
    (0x1114, 3), (0x1304, 4), (0x1305, 4), (0x1306, 4), (0x1307, 4), (0x1309, 4), (0x130a, 4), (0x130b, 4), (0x130c, 4), (0x130d, 4), (0x130e, 4),
    (0x130f, 4), (0x1310, 4), (0x1311, 4), (0x1312, 4), (0x1313, 4), (0x1315, 4), (0x1316, 4), (0x1317, 4), (0x1318, 4), (0x131b, 4), (0x131c, 4),
    (0x131d, 4), (0x13c0, 5), (0x13db, 6), (0x13f9, 6), (0x13fa, 6), (0x13fb, 6), (0x13fc, 6), (0x13fe, 6), (0x1435, 7), (0x143f, 6), (0x1506, 8),
    (0x150e, 9), (0x1586, 10), (0x15bf, 11), (0x15c8, 11), (0x15d8, 12), (0x15dd, 12), (0x15e7, 13), (0x1636, 13), (0x1638, 13), (0x163f, 14),
    (0x164c, 13), (0x164d, 15), (0x164e, 16), (0x164f, 11), (0x1681, 15), (0x1900, 17), (0x1901, 17), (0x1902, 3), (0x190b, 18), (0x3150, 19),
    (0x3151, 19), (0x3152, 19), (0x3154, 19), (0x3155, 19), (0x3e50, 19), (0x3e54, 19), (0x4136, 20), (0x4137, 21), (0x4144, 22), (0x4145, 22),
    (0x4146, 22), (0x4147, 22), (0x4148, 23), (0x4149, 23), (0x414a, 23), (0x414b, 23), (0x4150, 24), (0x4151, 24), (0x4152, 24), (0x4153, 24),
    (0x4154, 24), (0x4155, 24), (0x4156, 24), (0x4237, 21), (0x4242, 25), (0x4336, 20), (0x4337, 21), (0x4354, 26), (0x4358, 26), (0x4437, 21),
    (0x4554, 26), (0x4742, 26), (0x4744, 26), (0x4749, 26), (0x474c, 26), (0x474d, 26), (0x474e, 26), (0x474f, 26), (0x4750, 26), (0x4751, 26),
    (0x4752, 26), (0x4753, 26), (0x4754, 26), (0x4755, 26), (0x4756, 26), (0x4757, 26), (0x4758, 26), (0x4759, 26), (0x475a, 26), (0x4966, 27),
    (0x4967, 27), (0x4a48, 28), (0x4a49, 28), (0x4a4a, 28), (0x4a4b, 28), (0x4a4c, 28), (0x4a4d, 28), (0x4a4e, 28), (0x4a4f, 28), (0x4a50, 28),
    (0x4a54, 28), (0x4b48, 28), (0x4b49, 28), (0x4b4a, 28), (0x4b4b, 28), (0x4b4c, 28), (0x4c42, 26), (0x4c44, 26), (0x4c45, 29), (0x4c46, 29),
    (0x4c47, 26), (0x4c49, 26), (0x4c4d, 26), (0x4c4e, 26), (0x4c50, 26), (0x4c51, 26), (0x4c52, 26), (0x4c53, 26), (0x4c54, 26), (0x4c57, 30),
    (0x4c58, 30), (0x4c59, 31), (0x4c5a, 31), (0x4c64, 27), (0x4c66, 27), (0x4c67, 27), (0x4d46, 29), (0x4d4c, 29), (0x4e44, 22), (0x4e45, 22),
    (0x4e46, 22), (0x4e47, 22), (0x4e48, 23), (0x4e49, 23), (0x4e4a, 23), (0x4e4b, 23), (0x4e50, 24), (0x4e51, 24), (0x4e52, 24), (0x4e53, 24),
    (0x4e54, 24), (0x4e56, 24), (0x5041, 29), (0x5042, 29), (0x5043, 29), (0x5044, 29), (0x5045, 29), (0x5046, 29), (0x5047, 29), (0x5048, 29),
    (0x5049, 29), (0x504a, 29), (0x504b, 29), (0x504c, 29), (0x504d, 29), (0x504e, 29), (0x504f, 29), (0x5050, 29), (0x5051, 29), (0x5052, 29),
    (0x5053, 29), (0x5054, 29), (0x5055, 29), (0x5056, 29), (0x5057, 29), (0x5058, 29), (0x5144, 32), (0x5145, 32), (0x5146, 32), (0x5147, 32),
    (0x5148, 25), (0x514c, 25), (0x514d, 25), (0x5157, 30), (0x5158, 30), (0x5159, 31), (0x515a, 31), (0x515e, 31), (0x5245, 29), (0x5246, 29),
    (0x5247, 29), (0x524b, 29), (0x524c, 29), (0x5345, 29), (0x5346, 29), (0x5347, 29), (0x5348, 29), (0x534b, 29), (0x534c, 29), (0x534d, 29),
    (0x534e, 29), (0x5446, 29), (0x544c, 29), (0x5452, 29), (0x5453, 29), (0x5454, 29), (0x5455, 29), (0x5460, 19), (0x5462, 19), (0x5464, 19),
    (0x5548, 33), (0x5549, 33), (0x554a, 33), (0x554b, 33), (0x554c, 33), (0x554d, 33), (0x554e, 33), (0x554f, 33), (0x5550, 33), (0x5551, 33),
    (0x5552, 33), (0x5554, 33), (0x564a, 34), (0x564b, 34), (0x564f, 34), (0x5652, 34), (0x5653, 34), (0x5654, 26), (0x5655, 26), (0x5656, 26),
    (0x5657, 34), (0x5834, 35), (0x5835, 35), (0x5954, 36), (0x5955, 36), (0x5960, 37), (0x5961, 37), (0x5962, 37), (0x5964, 37), (0x5965, 37),
    (0x5969, 31), (0x5974, 36), (0x5975, 36), (0x5a41, 38), (0x5a42, 38), (0x5a61, 38), (0x5a62, 38), (0x5b60, 19), (0x5b62, 19), (0x5b63, 19),
    (0x5b64, 19), (0x5b65, 19), (0x5c61, 37), (0x5c63, 37), (0x5d48, 33), (0x5d49, 33), (0x5d4a, 33), (0x5d4c, 33), (0x5d4d, 33), (0x5d4e, 33),
    (0x5d4f, 33), (0x5d50, 33), (0x5d52, 33), (0x5d57, 33), (0x5e48, 34), (0x5e4a, 34), (0x5e4b, 34), (0x5e4c, 34), (0x5e4d, 34), (0x5e4f, 34),
    (0x6600, 39), (0x6601, 39), (0x6602, 39), (0x6603, 39), (0x6604, 39), (0x6605, 39), (0x6606, 39), (0x6607, 39), (0x6608, 39), (0x6610, 39),
    (0x6611, 39), (0x6613, 39), (0x6617, 39), (0x6620, 39), (0x6621, 39), (0x6623, 39), (0x6631, 39), (0x6640, 40), (0x6641, 40), (0x6646, 40),
    (0x6647, 40), (0x6649, 40), (0x664d, 40), (0x6650, 40), (0x6651, 40), (0x6658, 40), (0x665c, 40), (0x665d, 40), (0x665f, 40), (0x6660, 41),
    (0x6663, 41), (0x6664, 41), (0x6665, 41), (0x6667, 41), (0x666f, 41), (0x66a0, 42), (0x66a1, 42), (0x66a2, 42), (0x66a3, 42), (0x66a4, 42),
    (0x66a7, 42), (0x66af, 42), (0x6700, 43), (0x6701, 43), (0x6702, 43), (0x6703, 43), (0x6704, 43), (0x6705, 43), (0x6706, 43), (0x6707, 43),
    (0x6708, 43), (0x6709, 43), (0x6718, 43), (0x6719, 43), (0x671c, 43), (0x671d, 43), (0x671f, 43), (0x6720, 44), (0x6721, 44), (0x6722, 44),
    (0x6723, 44), (0x6724, 44), (0x6725, 44), (0x6726, 44), (0x6727, 44), (0x6728, 44), (0x6729, 44), (0x6738, 44), (0x6739, 44), (0x673e, 44),
    (0x6740, 45), (0x6741, 45), (0x6742, 45), (0x6743, 45), (0x6744, 45), (0x6745, 45), (0x6746, 45), (0x6747, 45), (0x6748, 45), (0x6749, 45),
    (0x674a, 45), (0x6750, 45), (0x6751, 45), (0x6758, 45), (0x6759, 45), (0x675b, 45), (0x675d, 45), (0x675f, 45), (0x6760, 46), (0x6761, 46),
    (0x6762, 46), (0x6763, 46), (0x6764, 46), (0x6765, 46), (0x6766, 46), (0x6767, 46), (0x6768, 46), (0x6770, 46), (0x6771, 46), (0x6772, 46),
    (0x6778, 46), (0x6779, 46), (0x677b, 46), (0x6780, 47), (0x6784, 47), (0x6788, 47), (0x678a, 47), (0x6790, 47), (0x6791, 47), (0x6792, 47),
    (0x6798, 47), (0x6799, 47), (0x679a, 47), (0x679b, 47), (0x679e, 47), (0x679f, 47), (0x67a0, 48), (0x67a1, 48), (0x67a2, 48), (0x67a8, 48),
    (0x67a9, 48), (0x67aa, 48), (0x67b0, 48), (0x67b1, 48), (0x67b8, 48), (0x67b9, 48), (0x67ba, 48), (0x67be, 48), (0x67c0, 49), (0x67c1, 49),
    (0x67c2, 49), (0x67c4, 49), (0x67c7, 49), (0x67c8, 49), (0x67c9, 49), (0x67ca, 49), (0x67cc, 49), (0x67cf, 49), (0x67d0, 49), (0x67d4, 49),
    (0x67df, 49), (0x67e0, 50), (0x67e1, 50), (0x67e3, 50), (0x67e7, 50), (0x67e8, 50), (0x67e9, 50), (0x67eb, 50), (0x67ef, 50), (0x67ff, 50),
    (0x6800, 51), (0x6801, 51), (0x6802, 51), (0x6806, 51), (0x6808, 51), (0x6809, 51), (0x6810, 51), (0x6811, 51), (0x6816, 51), (0x6817, 51),
    (0x6818, 51), (0x6819, 51), (0x6820, 52), (0x6821, 52), (0x6822, 52), (0x6823, 52), (0x6824, 52), (0x6825, 52), (0x6826, 52), (0x6827, 52),
    (0x6828, 52), (0x6829, 52), (0x682a, 52), (0x682b, 52), (0x682c, 52), (0x682d, 52), (0x682f, 52), (0x6830, 52), (0x6831, 52), (0x6835, 52),
    (0x6837, 52), (0x6838, 52), (0x6839, 52), (0x683b, 52), (0x683d, 52), (0x683f, 52), (0x6840, 45), (0x6841, 45), (0x6842, 45), (0x6843, 45),
    (0x6849, 45), (0x684c, 51), (0x6850, 45), (0x6858, 45), (0x6859, 45), (0x6860, 53), (0x6861, 53), (0x6862, 53), (0x6863, 53), (0x6864, 53),
    (0x6867, 53), (0x6868, 53), (0x6869, 53), (0x686a, 53), (0x686b, 53), (0x686c, 53), (0x686d, 53), (0x686e, 53), (0x686f, 53), (0x687f, 53),
    (0x6880, 54), (0x6888, 54), (0x6889, 54), (0x688a, 54), (0x688c, 54), (0x688d, 54), (0x6898, 54), (0x6899, 54), (0x689b, 54), (0x689c, 55),
    (0x689d, 55), (0x689e, 54), (0x68a0, 56), (0x68a1, 56), (0x68a8, 56), (0x68a9, 56), (0x68b0, 56), (0x68b8, 56), (0x68b9, 56), (0x68ba, 56),
    (0x68be, 56), (0x68bf, 56), (0x68c0, 57), (0x68c1, 57), (0x68c7, 57), (0x68c8, 57), (0x68c9, 57), (0x68d8, 57), (0x68d9, 57), (0x68da, 57),
    (0x68de, 57), (0x68e0, 58), (0x68e1, 58), (0x68e4, 58), (0x68e5, 58), (0x68e8, 58), (0x68e9, 58), (0x68f1, 58), (0x68f2, 58), (0x68f8, 58),
    (0x68f9, 58), (0x68fa, 58), (0x68fe, 58), (0x6900, 59), (0x6901, 59), (0x6902, 59), (0x6903, 59), (0x6907, 59), (0x6920, 60), (0x6921, 60),
    (0x6928, 60), (0x6929, 60), (0x692b, 60), (0x692f, 60), (0x6930, 60), (0x6938, 60), (0x6939, 60), (0x693b, 60), (0x694c, 61), (0x694e, 61),
    (0x694f, 61), (0x6980, 62), (0x6981, 62), (0x6985, 62), (0x6986, 62), (0x6987, 62), (0x698f, 62), (0x6995, 62), (0x6997, 62), (0x699f, 62),
    (0x69a0, 63), (0x69a1, 63), (0x69a2, 63), (0x69a3, 63), (0x69af, 63), (0x6fdf, 49), (0x7100, 64), (0x7101, 64), (0x7102, 64), (0x7103, 64),
    (0x7104, 64), (0x7105, 64), (0x7106, 64), (0x7108, 64), (0x7109, 64), (0x710a, 64), (0x710b, 64), (0x710c, 64), (0x710e, 64), (0x710f, 64),
    (0x7140, 65), (0x7141, 65), (0x7142, 65), (0x7143, 65), (0x7144, 65), (0x7145, 65), (0x7146, 65), (0x7147, 65), (0x7149, 65), (0x714a, 65),
    (0x714b, 65), (0x714c, 65), (0x714d, 65), (0x714e, 65), (0x714f, 65), (0x7151, 65), (0x7152, 65), (0x7153, 65), (0x715e, 65), (0x715f, 65),
    (0x7180, 65), (0x7181, 65), (0x7183, 65), (0x7186, 65), (0x7187, 65), (0x7188, 65), (0x718a, 65), (0x718b, 65), (0x718c, 65), (0x718d, 65),
    (0x718f, 65), (0x7193, 65), (0x7196, 65), (0x719b, 65), (0x719f, 65), (0x71c0, 66), (0x71c1, 66), (0x71c2, 66), (0x71c3, 66), (0x71c4, 66),
    (0x71c5, 66), (0x71c6, 66), (0x71c7, 66), (0x71cd, 66), (0x71ce, 66), (0x71d2, 66), (0x71d4, 66), (0x71d5, 66), (0x71d6, 66), (0x71da, 66),
    (0x71de, 66), (0x7200, 65), (0x7210, 65), (0x7211, 65), (0x7240, 67), (0x7243, 67), (0x7244, 67), (0x7245, 67), (0x7246, 67), (0x7247, 67),
    (0x7248, 67), (0x7249, 67), (0x724a, 67), (0x724b, 67), (0x724c, 67), (0x724d, 67), (0x724e, 67), (0x724f, 67), (0x7280, 68), (0x7281, 69),
    (0x7283, 69), (0x7284, 67), (0x7287, 69), (0x7288, 68), (0x7289, 68), (0x728b, 68), (0x728c, 68), (0x7290, 69), (0x7291, 69), (0x7293, 69),
    (0x7297, 69), (0x7300, 70), (0x730f, 70), (0x7310, 71), (0x7312, 71), (0x7318, 71), (0x7319, 71), (0x731a, 71), (0x731b, 71), (0x731e, 71),
    (0x731f, 71), (0x7340, 72), (0x7341, 72), (0x7347, 72), (0x734f, 72), (0x7360, 73), (0x7362, 73), (0x7388, 74), (0x738c, 74), (0x738e, 74),
    (0x7390, 74), (0x73a0, 75), (0x73a1, 75), (0x73a2, 75), (0x73a3, 75), (0x73a5, 75), (0x73a8, 75), (0x73a9, 75), (0x73ab, 75), (0x73ac, 75),
    (0x73ad, 75), (0x73ae, 75), (0x73af, 75), (0x73bf, 75), (0x73c0, 76), (0x73c1, 76), (0x73c3, 76), (0x73ce, 76), (0x73da, 76), (0x73db, 76),
    (0x73dc, 76), (0x73dd, 76), (0x73de, 76), (0x73df, 76), (0x73e0, 77), (0x73e1, 77), (0x73e2, 77), (0x73e3, 77), (0x73e8, 77), (0x73e9, 77),
    (0x73ea, 77), (0x73eb, 77), (0x73ec, 77), (0x73ed, 77), (0x73ef, 77), (0x73f0, 78), (0x73ff, 77), (0x7408, 79), (0x740c, 79), (0x740f, 79),
    (0x7410, 79), (0x7420, 80), (0x7421, 80), (0x7422, 80), (0x7423, 80), (0x7424, 80), (0x743f, 80), (0x7448, 81), (0x7449, 81), (0x744a, 81),
    (0x744b, 81), (0x744c, 81), (0x745e, 81), (0x7460, 82), (0x7461, 82), (0x7470, 82), (0x747e, 82), (0x7480, 78), (0x7481, 78), (0x7483, 78),
    (0x7487, 78), (0x7489, 78), (0x748b, 78), (0x7499, 78), (0x749f, 78), (0x74a0, 83), (0x74a1, 83), (0x74a2, 83), (0x74a5, 83), (0x74a9, 83),
    (0x74b5, 83), (0x74b9, 83), (0x74bd, 83), (0x7550, 84), (0x7551, 84), (0x7590, 85), (0x75a0, 83), (0x75a3, 83), (0x75a8, 83), (0x7834, 35),
    (0x7835, 35), (0x791e, 86), (0x791f, 86), (0x793f, 87), (0x7941, 87), (0x7942, 87), (0x796c, 88), (0x796d, 88), (0x796e, 88), (0x796f, 88),
    (0x9400, 89), (0x9401, 89), (0x9402, 89), (0x9403, 89), (0x9405, 89), (0x940a, 89), (0x940b, 89), (0x940f, 89), (0x9440, 90), (0x9441, 90),
    (0x9442, 90), (0x9443, 90), (0x9444, 90), (0x9446, 90), (0x944a, 90), (0x944b, 90), (0x944c, 90), (0x944e, 90), (0x9450, 90), (0x9452, 90),
    (0x9456, 90), (0x945a, 90), (0x945b, 90), (0x945e, 90), (0x9460, 90), (0x9462, 90), (0x946a, 90), (0x946b, 90), (0x947a, 90), (0x947b, 90),
    (0x9480, 91), (0x9487, 91), (0x9488, 91), (0x9489, 91), (0x948a, 91), (0x948f, 91), (0x9490, 91), (0x9491, 91), (0x9495, 91), (0x9498, 91),
    (0x949c, 91), (0x949e, 91), (0x949f, 91), (0x94a0, 92), (0x94a1, 92), (0x94a3, 92), (0x94b1, 92), (0x94b3, 92), (0x94b4, 92), (0x94b5, 92),
    (0x94b9, 92), (0x94c0, 93), (0x94c1, 93), (0x94c3, 93), (0x94c4, 93), (0x94c5, 93), (0x94c6, 93), (0x94c7, 93), (0x94c8, 93), (0x94c9, 93),
    (0x94cb, 93), (0x94cc, 93), (0x94cd, 93), (0x9500, 94), (0x9501, 94), (0x9504, 94), (0x9505, 94), (0x9506, 94), (0x9507, 94), (0x9508, 94),
    (0x9509, 94), (0x950f, 94), (0x9511, 94), (0x9515, 94), (0x9517, 94), (0x9519, 94), (0x9540, 95), (0x9541, 95), (0x9542, 95), (0x954e, 95),
    (0x954f, 95), (0x9552, 95), (0x9553, 95), (0x9555, 95), (0x9557, 95), (0x955f, 95), (0x9580, 96), (0x9581, 96), (0x9583, 96), (0x9586, 96),
    (0x9587, 96), (0x9588, 96), (0x9589, 96), (0x958a, 96), (0x958b, 96), (0x958c, 96), (0x958d, 96), (0x958e, 96), (0x958f, 96), (0x9590, 97),
    (0x9591, 97), (0x9593, 97), (0x9595, 97), (0x9596, 97), (0x9597, 97), (0x9598, 97), (0x9599, 97), (0x959b, 97), (0x95c0, 98), (0x95c2, 98),
    (0x95c4, 98), (0x95c5, 98), (0x95c6, 98), (0x95c7, 98), (0x95c9, 98), (0x95cc, 98), (0x95cd, 98), (0x95ce, 98), (0x95cf, 98), (0x9610, 99),
    (0x9611, 99), (0x9612, 99), (0x9613, 99), (0x9614, 99), (0x9615, 99), (0x9616, 99), (0x9640, 100), (0x9641, 100), (0x9642, 101), (0x9643, 101),
    (0x9644, 101), (0x9645, 101), (0x9647, 100), (0x9648, 100), (0x9649, 101), (0x964a, 100), (0x964b, 100), (0x964c, 100), (0x964e, 100),
    (0x964f, 100), (0x9710, 102), (0x9711, 102), (0x9712, 102), (0x9713, 102), (0x9714, 102), (0x9715, 102), (0x9802, 103), (0x9803, 103),
    (0x9804, 103), (0x9805, 103), (0x9806, 103), (0x9807, 103), (0x9808, 103), (0x9809, 103), (0x980a, 103), (0x9830, 104), (0x9831, 104),
    (0x9832, 104), (0x9833, 104), (0x9834, 104), (0x9835, 104), (0x9836, 104), (0x9837, 104), (0x9838, 104), (0x9839, 104), (0x983a, 104),
    (0x983b, 104), (0x983c, 104), (0x983d, 104), (0x983e, 104), (0x983f, 104), (0x9850, 105), (0x9851, 105), (0x9852, 105), (0x9853, 105),
    (0x9854, 105), (0x9855, 105), (0x9856, 105), (0x9857, 105), (0x9858, 105), (0x9859, 105), (0x985a, 105), (0x985b, 105), (0x985c, 105),
    (0x985d, 105), (0x985e, 105), (0x985f, 105), (0x9870, 106), (0x9874, 106), (0x9875, 106), (0x9876, 106), (0x9877, 106), (0x98e4, 107),
    (0x9900, 108), (0x9901, 108), (0x9903, 108), (0x9904, 108), (0x9905, 108), (0x9906, 108), (0x9907, 108), (0x9908, 108), (0x9909, 108),
    (0x990a, 108), (0x990b, 108), (0x990c, 108), (0x990d, 108), (0x990e, 108), (0x990f, 108), (0x9910, 108), (0x9913, 108), (0x9917, 108),
    (0x9918, 108), (0x9919, 108), (0x9920, 109), (0x9922, 110), (0x9923, 109), (0x9924, 111), (0x9990, 108), (0x9991, 108), (0x9992, 108),
    (0x9993, 108), (0x9994, 108), (0x9995, 108), (0x9996, 108), (0x9997, 108), (0x9998, 108), (0x9999, 108), (0x999a, 108), (0x999b, 108),
    (0x999c, 108), (0x999d, 108), (0x99a0, 108), (0x99a2, 108), (0x99a4, 108),
];

#[rustfmt::skip]
pub static PCI_100B: [(u16, u16); 1] = [
    (0x0030, 112),
];

#[rustfmt::skip]
pub static PCI_1013: [(u16, u16); 11] = [
    (0x0038, 112), (0x00a0, 112), (0x00a4, 112), (0x00a8, 112), (0x00ac, 112), (0x00b8, 112), (0x00bc, 112), (0x00d0, 112), (0x00d4, 112),
    (0x00d6, 112), (0x1202, 112),
];

#[rustfmt::skip]
pub static PCI_1014: [(u16, u16); 4] = [
    (0x016e, 112), (0x0170, 112), (0x021b, 112), (0x021c, 112),
];

#[rustfmt::skip]
pub static PCI_1022: [(u16, u16); 1] = [
    (0x2081, 112),
];

#[rustfmt::skip]
pub static PCI_1023: [(u16, u16); 21] = [
    (0x8400, 113), (0x8420, 113), (0x8500, 113), (0x8520, 113), (0x8600, 113), (0x8620, 113), (0x8820, 113), (0x9320, 113), (0x9388, 113),
    (0x9397, 113), (0x939a, 113), (0x9440, 113), (0x9520, 113), (0x9525, 113), (0x9540, 113), (0x9660, 113), (0x9750, 113), (0x9850, 113),
    (0x9880, 113), (0x9910, 113), (0x9930, 113),
];

#[rustfmt::skip]
pub static PCI_102B: [(u16, u16); 19] = [
    (0x0519, 114), (0x051a, 114), (0x051b, 114), (0x051f, 114), (0x0520, 115), (0x0521, 115), (0x0522, 115), (0x0524, 115), (0x0525, 114),
    (0x0530, 115), (0x0532, 115), (0x0533, 115), (0x0534, 115), (0x0536, 115), (0x0538, 115), (0x053a, 115), (0x1000, 114), (0x1001, 114),
    (0x2527, 114),
];

#[rustfmt::skip]
pub static PCI_102C: [(u16, u16); 2] = [
    (0x00c0, 112), (0x00e0, 112),
];

#[rustfmt::skip]
pub static PCI_1039: [(u16, u16); 10] = [
    (0x0300, 116), (0x0310, 116), (0x0315, 116), (0x0325, 116), (0x0330, 116), (0x5300, 116), (0x5315, 116), (0x6300, 116), (0x6325, 116),
    (0x6330, 116),
];

#[rustfmt::skip]
pub static PCI_104A: [(u16, u16); 1] = [
    (0x0010, 112),
];

#[rustfmt::skip]
pub static PCI_104C: [(u16, u16); 1] = [
    (0x3d07, 112),
];

#[rustfmt::skip]
pub static PCI_1078: [(u16, u16); 1] = [
    (0x0104, 112),
];

#[rustfmt::skip]
pub static PCI_10C8: [(u16, u16); 9] = [
    (0x0001, 112), (0x0002, 112), (0x0003, 112), (0x0004, 112), (0x0005, 112), (0x0006, 112), (0x0016, 112), (0x0025, 112), (0x0083, 112),
];

#[rustfmt::skip]
pub static PCI_10E0: [(u16, u16); 2] = [
    (0x9128, 112), (0x9135, 112),
];

#[rustfmt::skip]
pub static PCI_10EA: [(u16, u16); 4] = [
    (0x1682, 112), (0x2000, 112), (0x2010, 112), (0x5000, 112),
];

#[rustfmt::skip]
pub static PCI_1106: [(u16, u16); 13] = [
    (0x1122, 117), (0x3108, 117), (0x3118, 117), (0x3122, 117), (0x3157, 117), (0x3225, 117), (0x3230, 117), (0x3343, 117), (0x3344, 117),
    (0x3371, 117), (0x5122, 117), (0x7122, 117), (0x7205, 117),
];

#[rustfmt::skip]
pub static PCI_121A: [(u16, u16); 5] = [
    (0x0001, 118), (0x0002, 118), (0x0003, 118), (0x0005, 118), (0x0009, 118),
];

#[rustfmt::skip]
pub static PCI_1234: [(u16, u16); 1] = [
    (0x1111, 119),
];

#[rustfmt::skip]
pub static PCI_126F: [(u16, u16); 6] = [
    (0x0710, 112), (0x0712, 112), (0x0720, 112), (0x0750, 120), (0x0768, 120), (0x0770, 120),
];

#[rustfmt::skip]
pub static PCI_12D2: [(u16, u16); 2] = [
    (0x0018, 121), (0x0019, 121),
];

#[rustfmt::skip]
pub static PCI_1414: [(u16, u16); 1] = [
    (0x5353, 122),
];

#[rustfmt::skip]
pub static PCI_15AD: [(u16, u16); 2] = [
    (0x0405, 123), (0x0406, 123),
];

#[rustfmt::skip]
pub static PCI_19E5: [(u16, u16); 1] = [
    (0x1711, 115),
];

#[rustfmt::skip]
pub static PCI_1A03: [(u16, u16); 2] = [
    (0x2000, 115), (0x2010, 115),
];

#[rustfmt::skip]
pub static PCI_1AF4: [(u16, u16); 1] = [
    (0x1050, 124),
];

#[rustfmt::skip]
pub static PCI_1B36: [(u16, u16); 1] = [
    (0x0100, 125),
];

#[rustfmt::skip]
pub static PCI_1BD4: [(u16, u16); 1] = [
    (0x0750, 115),
];

#[rustfmt::skip]
pub static PCI_1D17: [(u16, u16); 1] = [
    (0x3d00, 126),
];

#[rustfmt::skip]
pub static PCI_1DB7: [(u16, u16); 2] = [
    (0xdc22, 127), (0xdc3e, 127),
];

#[rustfmt::skip]
pub static PCI_3D3D: [(u16, u16); 3] = [
    (0x0007, 112), (0x0009, 112), (0x000a, 112),
];

#[rustfmt::skip]
pub static PCI_5333: [(u16, u16); 38] = [
    (0x5631, 128), (0x8810, 128), (0x8811, 128), (0x8812, 128), (0x8814, 128), (0x883d, 128), (0x8901, 128), (0x8902, 128), (0x8904, 128),
    (0x8a01, 128), (0x8a10, 128), (0x8a11, 128), (0x8a12, 128), (0x8a13, 128), (0x8a20, 128), (0x8a21, 128), (0x8a22, 128), (0x8a25, 128),
    (0x8a26, 128), (0x8c01, 128), (0x8c10, 128), (0x8c11, 128), (0x8c12, 128), (0x8c13, 128), (0x8c22, 128), (0x8c24, 128), (0x8c26, 128),
    (0x8c2a, 128), (0x8c2b, 128), (0x8c2c, 128), (0x8c2d, 128), (0x8c2e, 128), (0x8c2f, 128), (0x8d01, 128), (0x8d02, 128), (0x8d03, 128),
    (0x8d04, 128), (0x9102, 128),
];

#[rustfmt::skip]
pub static PCI_6766: [(u16, u16); 8] = [
    (0x3d00, 126), (0x3d02, 126), (0x3d03, 126), (0x3d04, 126), (0x3d06, 126), (0x3d07, 126), (0x3d08, 126), (0x3d0e, 126),
];

#[rustfmt::skip]
pub static PCI_8086: [(u16, u16); 481] = [
    (0x0042, 129), (0x0046, 129), (0x00d1, 130), (0x0102, 131), (0x0106, 131), (0x010a, 131), (0x0112, 132), (0x0116, 132), (0x0122, 132),
    (0x0126, 132), (0x0130, 133), (0x0131, 133), (0x0132, 133), (0x0133, 133), (0x0134, 133), (0x0135, 133), (0x0136, 133), (0x0137, 133),
    (0x0152, 134), (0x0156, 134), (0x015a, 134), (0x0162, 135), (0x0166, 135), (0x016a, 135), (0x0402, 136), (0x0406, 136), (0x040a, 136),
    (0x040b, 136), (0x040e, 136), (0x0412, 137), (0x0416, 137), (0x041a, 137), (0x041b, 137), (0x041e, 137), (0x0422, 138), (0x0426, 138),
    (0x042a, 138), (0x042b, 138), (0x042e, 138), (0x0a02, 136), (0x0a06, 136), (0x0a0a, 136), (0x0a0b, 136), (0x0a0e, 136), (0x0a12, 137),
    (0x0a16, 137), (0x0a1a, 137), (0x0a1b, 137), (0x0a1e, 137), (0x0a22, 138), (0x0a26, 138), (0x0a2a, 138), (0x0a2b, 138), (0x0a2e, 138),
    (0x0a84, 139), (0x0b69, 140), (0x0b6e, 140), (0x0bd4, 140), (0x0bd5, 140), (0x0bd6, 140), (0x0bd7, 140), (0x0bd8, 140), (0x0bd9, 140),
    (0x0bda, 140), (0x0bdb, 140), (0x0be0, 140), (0x0be1, 140), (0x0be2, 133), (0x0be3, 133), (0x0be4, 133), (0x0be5, 140), (0x0be6, 133),
    (0x0be7, 133), (0x0be8, 133), (0x0be9, 133), (0x0bea, 133), (0x0beb, 133), (0x0bec, 133), (0x0bed, 133), (0x0bee, 133), (0x0bef, 133),
    (0x0c02, 136), (0x0c06, 136), (0x0c0a, 136), (0x0c0b, 136), (0x0c0e, 136), (0x0c12, 137), (0x0c16, 137), (0x0c1a, 137), (0x0c1b, 137),
    (0x0c1e, 137), (0x0c22, 138), (0x0c26, 138), (0x0c2a, 138), (0x0c2b, 138), (0x0c2e, 138), (0x0d02, 136), (0x0d06, 136), (0x0d0a, 136),
    (0x0d0b, 136), (0x0d0e, 136), (0x0d12, 137), (0x0d16, 137), (0x0d1a, 137), (0x0d1b, 137), (0x0d1e, 137), (0x0d22, 138), (0x0d26, 138),
    (0x0d2a, 138), (0x0d2b, 138), (0x0d2e, 138), (0x0f30, 141), (0x0f31, 141), (0x0f32, 141), (0x0f33, 141), (0x1102, 130), (0x1112, 130),
    (0x1132, 142), (0x122d, 114), (0x1602, 143), (0x1606, 143), (0x160a, 143), (0x160b, 143), (0x160d, 143), (0x160e, 143), (0x1612, 144),
    (0x1616, 144), (0x161a, 144), (0x161b, 144), (0x161d, 144), (0x161e, 144), (0x1622, 145), (0x1626, 145), (0x162a, 145), (0x162b, 145),
    (0x162d, 145), (0x162e, 145), (0x1632, 146), (0x1636, 146), (0x163a, 146), (0x163b, 146), (0x163d, 146), (0x163e, 146), (0x1902, 147),
    (0x1906, 147), (0x190a, 147), (0x190b, 147), (0x190e, 147), (0x1912, 148), (0x1913, 147), (0x1915, 147), (0x1916, 148), (0x1917, 147),
    (0x191a, 148), (0x191b, 148), (0x191d, 148), (0x191e, 148), (0x1921, 148), (0x1923, 149), (0x1926, 149), (0x1927, 149), (0x192a, 149),
    (0x192b, 149), (0x192d, 149), (0x1932, 150), (0x193a, 150), (0x193b, 150), (0x193d, 150), (0x1a84, 139), (0x1a85, 139), (0x22b0, 151),
    (0x22b1, 151), (0x22b2, 151), (0x22b3, 151), (0x2562, 152), (0x2572, 152), (0x2582, 153), (0x258a, 153), (0x2592, 153), (0x2772, 153),
    (0x27a2, 153), (0x27ae, 153), (0x2972, 154), (0x2982, 154), (0x2992, 154), (0x29a2, 154), (0x29b2, 153), (0x29c2, 153), (0x29d2, 153),
    (0x2a02, 154), (0x2a12, 154), (0x2a42, 154), (0x2e02, 154), (0x2e12, 154), (0x2e22, 154), (0x2e32, 154), (0x2e42, 154), (0x2e92, 154),
    (0x3184, 155), (0x3185, 155), (0x3577, 152), (0x3582, 152), (0x358e, 152), (0x3e90, 156), (0x3e91, 157), (0x3e92, 157), (0x3e93, 156),
    (0x3e94, 157), (0x3e96, 157), (0x3e98, 157), (0x3e99, 156), (0x3e9a, 157), (0x3e9b, 157), (0x3e9c, 156), (0x3ea0, 157), (0x3ea1, 156),
    (0x3ea2, 158), (0x3ea3, 157), (0x3ea4, 156), (0x3ea5, 158), (0x3ea6, 158), (0x3ea7, 158), (0x3ea8, 158), (0x3ea9, 157), (0x4100, 133),
    (0x4101, 133), (0x4102, 133), (0x4103, 133), (0x4104, 133), (0x4105, 133), (0x4106, 133), (0x4107, 133), (0x4108, 133), (0x4500, 159),
    (0x4541, 159), (0x4551, 159), (0x4555, 159), (0x4557, 159), (0x4570, 159), (0x4571, 159), (0x4626, 160), (0x4628, 160), (0x462a, 160),
    (0x4680, 160), (0x4682, 160), (0x4688, 160), (0x468a, 160), (0x468b, 160), (0x4690, 160), (0x4692, 160), (0x4693, 160), (0x46a0, 160),
    (0x46a1, 160), (0x46a2, 160), (0x46a3, 160), (0x46a6, 160), (0x46a8, 160), (0x46aa, 160), (0x46b0, 160), (0x46b1, 160), (0x46b2, 160),
    (0x46b3, 160), (0x46c0, 160), (0x46c1, 160), (0x46c2, 160), (0x46c3, 160), (0x46d0, 160), (0x46d1, 160), (0x46d2, 160), (0x46d3, 160),
    (0x46d4, 160), (0x4905, 161), (0x4906, 161), (0x4907, 161), (0x4908, 161), (0x4909, 161), (0x4c80, 162), (0x4c8a, 162), (0x4c8b, 162),
    (0x4c8c, 162), (0x4c90, 162), (0x4c9a, 162), (0x4e51, 159), (0x4e55, 159), (0x4e57, 159), (0x4e61, 159), (0x4e71, 159), (0x5690, 163),
    (0x5691, 163), (0x5692, 163), (0x5693, 163), (0x5694, 163), (0x5695, 163), (0x5696, 163), (0x5697, 163), (0x56a0, 163), (0x56a1, 163),
    (0x56a2, 163), (0x56a3, 163), (0x56a4, 163), (0x56a5, 163), (0x56a6, 163), (0x56b0, 163), (0x56b1, 163), (0x56b2, 163), (0x56b3, 163),
    (0x56ba, 163), (0x56bb, 163), (0x56bc, 163), (0x56bd, 163), (0x56be, 163), (0x56bf, 163), (0x56c0, 163), (0x56c1, 163), (0x56c2, 163),
    (0x5902, 164), (0x5906, 164), (0x5908, 164), (0x590a, 164), (0x590b, 164), (0x590e, 164), (0x5912, 165), (0x5913, 164), (0x5915, 164),
    (0x5916, 165), (0x5917, 165), (0x591a, 165), (0x591b, 165), (0x591c, 165), (0x591d, 165), (0x591e, 165), (0x5921, 165), (0x5923, 166),
    (0x5926, 166), (0x5927, 166), (0x593b, 167), (0x5a40, 168), (0x5a41, 168), (0x5a42, 168), (0x5a44, 168), (0x5a49, 168), (0x5a4a, 168),
    (0x5a4c, 168), (0x5a50, 168), (0x5a51, 168), (0x5a52, 168), (0x5a54, 168), (0x5a59, 168), (0x5a5a, 168), (0x5a5c, 168), (0x5a84, 139),
    (0x5a85, 139), (0x6420, 169), (0x64a0, 169), (0x64b0, 169), (0x674c, 170), (0x674d, 170), (0x674e, 170), (0x674f, 170), (0x6750, 170),
    (0x7121, 142), (0x7123, 142), (0x7125, 142), (0x7800, 130), (0x7d40, 171), (0x7d41, 172), (0x7d45, 171), (0x7d51, 172), (0x7d55, 171),
    (0x7d60, 171), (0x7d67, 172), (0x7dd1, 172), (0x7dd5, 171), (0x8108, 133), (0x8109, 133), (0x87c0, 165), (0x87ca, 157), (0x8a50, 173),
    (0x8a51, 173), (0x8a52, 173), (0x8a53, 173), (0x8a54, 173), (0x8a56, 173), (0x8a57, 173), (0x8a58, 173), (0x8a59, 173), (0x8a5a, 173),
    (0x8a5b, 173), (0x8a5c, 173), (0x8a5d, 173), (0x8a70, 173), (0x8a71, 173), (0x9a40, 174), (0x9a49, 174), (0x9a59, 174), (0x9a60, 175),
    (0x9a68, 175), (0x9a70, 175), (0x9a78, 174), (0x9ac0, 174), (0x9ac9, 174), (0x9ad9, 174), (0x9af8, 174), (0x9b21, 176), (0x9b41, 177),
    (0x9ba2, 176), (0x9ba4, 176), (0x9ba5, 176), (0x9ba8, 176), (0x9baa, 176), (0x9bac, 176), (0x9bc2, 177), (0x9bc4, 177), (0x9bc5, 177),
    (0x9bc6, 177), (0x9bc8, 177), (0x9bca, 177), (0x9bcc, 177), (0x9be6, 177), (0x9bf6, 177), (0xa001, 178), (0xa011, 178), (0xa720, 179),
    (0xa721, 179), (0xa780, 179), (0xa781, 179), (0xa782, 179), (0xa783, 179), (0xa788, 179), (0xa789, 179), (0xa78a, 179), (0xa78b, 179),
    (0xa7a0, 179), (0xa7a1, 179), (0xa7a8, 179), (0xa7a9, 179), (0xa7aa, 179), (0xa7ab, 179), (0xa7ac, 179), (0xa7ad, 179), (0xb080, 180),
    (0xb081, 180), (0xb082, 180), (0xb083, 180), (0xb084, 180), (0xb085, 180), (0xb086, 180), (0xb087, 180), (0xb08f, 180), (0xb090, 180),
    (0xb0a0, 180), (0xb0a1, 180), (0xb0b0, 180), (0xb640, 172), (0xd740, 181), (0xd741, 181), (0xd742, 181), (0xd743, 181), (0xd745, 181),
    (0xd74a, 181), (0xd74b, 181), (0xd750, 181), (0xd751, 181), (0xd752, 181), (0xd753, 181), (0xd75f, 181), (0xe202, 182), (0xe209, 182),
    (0xe20b, 182), (0xe20c, 182), (0xe20d, 182), (0xe210, 182), (0xe211, 182), (0xe212, 182), (0xe216, 182), (0xe220, 182), (0xe221, 182),
    (0xe222, 182), (0xe223, 182), (0xfd80, 180), (0xfd81, 180),
];

#[rustfmt::skip]
pub static PCI_80EE: [(u16, u16); 1] = [
    (0xbeef, 183),
];

#[rustfmt::skip]
pub static PCI_EDD8: [(u16, u16); 1] = [
    (0xa099, 112),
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
    (0x004, 184), (0x005, 185), (0x010, 186), (0x011, 187), (0x015, 188), (0x017, 189), (0x018, 190), (0x01a, 191), (0x01f, 192), (0x020, 193),
    (0x025, 194), (0x028, 195), (0x02a, 196), (0x030, 197), (0x031, 198), (0x034, 199), (0x035, 200), (0x036, 201), (0x040, 202), (0x041, 203),
    (0x042, 204), (0x043, 205), (0x044, 206), (0x045, 207), (0x046, 208), (0x047, 209), (0x049, 210), (0x04a, 211), (0x04b, 212), (0x04c, 213),
    (0x04e, 214), (0x050, 215), (0x063, 216), (0x067, 217), (0x068, 218), (0x084, 219), (0x086, 220), (0x092, 221), (0x094, 222), (0x096, 223),
    (0x098, 224), (0x0a0, 225), (0x0a3, 226), (0x0a5, 227), (0x0a8, 228), (0x0aa, 229), (0x0ac, 230), (0x0af, 231), (0x0c0, 232), (0x0c1, 233),
    (0x0c3, 234), (0x0c4, 235), (0x0c8, 236), (0x0ce, 237), (0x0cf, 238), (0x0d7, 239), (0x0d9, 240), (0x0e4, 241), (0x0e6, 242), (0x0e7, 243),
    (0x0ea, 244), (0x0f0, 245), (0x0f1, 246), (0x106, 247), (0x108, 248), (0x117, 249), (0x118, 250), (0x120, 251), (0x124, 252), (0x126, 253),
    (0x12b, 254), (0x130, 255), (0x132, 256), (0x134, 257), (0x136, 258), (0x137, 259), (0x138, 260), (0x13b, 261), (0x140, 262), (0x162, 263),
    (0x164, 264), (0x166, 265), (0x167, 266), (0x168, 267), (0x170, 268), (0x172, 269), (0x173, 270), (0x174, 271), (0x176, 272), (0x177, 273),
    (0x180, 274), (0x192, 275), (0x193, 276), (0x194, 277), (0x196, 278), (0x197, 279), (0x1a0, 280), (0x1a2, 281), (0x1b2, 282), (0x1b3, 283),
    (0x1b5, 284), (0x1b6, 285), (0x1b7, 286),
];

#[rustfmt::skip]
pub static MALI: [(u32, u16); 27] = [
    (0x600, 287), (0x620, 288), (0x720, 289), (0x750, 290), (0x820, 291), (0x830, 292), (0x860, 293), (0x880, 294), (0x6000, 295), (0x6201, 296),
    (0x7000, 297), (0x7003, 298), (0x7201, 299), (0x7202, 300), (0x7402, 301), (0x9001, 302), (0x9003, 302), (0x9204, 303), (0xa802, 304),
    (0xa807, 305), (0xac04, 306), (0xb802, 307), (0xc800, 308), (0xd800, 309), (0xe800, 310), (0xe801, 311), (0xe803, 312),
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
