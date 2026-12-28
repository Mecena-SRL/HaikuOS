//! Ciò che cambia da una scheda all'altra, e come si accende e si spegne il motore di calcolo. Registri, valori e
//! ordine sono quelli di amdgpu (Linux, `drivers/gpu/drm/amd/amdgpu`: `gfx_v{6,7,8,9,10}_0.c`, `gfxhub_v1_0.c`,
//! `gfxhub_v2_0.c`, `gfxhub_v2_1.c`, `mmhub_v1_0.c`, `mmhub_v2_0.c`, `mmhub_v2_3.c`, `gmc_v{6,7,8,9,10}_0.c`,
//! `hdp_v4_0.c`, `hdp_v5_0.c`, `nbio_v2_3.c`, `nbio_v7_0.c`, `nbio_v7_2.c`, `si.c`, `cik.c`, `vi.c`, `soc15.c`,
//! `smu10_smumgr.c`, `amdgpu_amdkfd_gfx_v10.c`; Copyright © Advanced Micro Devices, Inc., licenza MIT).
//!
//! I registri si contano a parole, dal primo del BAR 5 (nella prima GCN del BAR 2). Per ora la frequenza resta quella
//! che dà il firmware della scheda: chiederne un'altra arriva con le prove su quella vera.

use alloc::vec::Vec;

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;
use haiku_gpu::rdna::Gen;

use super::first;
use super::pages::TOP;
use super::Regs;

/// Famiglie, un bit l'una.
const NV10: u64 = 1; // Radeon RX 5600 e 5700
const NV12: u64 = 2; // Radeon Pro 5600M
const NV14: u64 = 4; // Radeon RX 5500, Radeon Pro 5300M e 5500M
const NV21: u64 = 8; // Radeon RX 6800 e 6900
const NV22: u64 = 0x10; // Radeon RX 6700
const NV23: u64 = 0x20; // Radeon RX 6600
const NV24: u64 = 0x40; // Radeon RX 6400 e 6500
const VGH: u64 = 0x80; // Steam Deck
pub const RMB: u64 = 0x100; // Ryzen 6000
pub const RPL: u64 = 0x200; // Ryzen 7000 e 9000 da scrivania
pub const MDN: u64 = 0x400; // Ryzen 7020
pub const VG10: u64 = 0x800; // Radeon RX Vega 56 e 64
pub const VG12: u64 = 0x1000; // Radeon Pro Vega 16 e 20, MacBook Pro 15" del 2018
pub const VG20: u64 = 0x2000; // Radeon VII
const RV: u64 = 0x4000; // Ryzen 2000
const PCO: u64 = 0x8000; // Ryzen 3000
const RV2: u64 = 0x1_0000; // gli stessi, più piccoli: Athlon 200 e 3000, Ryzen 3 3200U
pub const RN: u64 = 0x2_0000; // Ryzen 4000 e 5000
pub const TPZ: u64 = 0x4_0000; // Radeon R5 e R7 dei portatili, dalla serie M200 alla 500
pub const TNG: u64 = 0x8_0000; // Radeon R9 285, 380 e 380X
pub const FIJ: u64 = 0x10_0000; // Radeon R9 Fury e Nano
pub const P10: u64 = 0x20_0000; // Radeon RX 470, 480, 570, 580 e 590
pub const P11: u64 = 0x40_0000; // Radeon RX 460 e 560; Radeon Pro 450-560, MacBook Pro 15" del 2016 e del 2017
pub const P12: u64 = 0x80_0000; // Radeon RX 550 e 540
const VGM: u64 = 0x100_0000; // Radeon RX Vega M, accanto ai Core i5 e i7 dell'8ª generazione
pub const BON: u64 = 0x200_0000; // Radeon HD 7790, R7 260 e 360
const HWI: u64 = 0x400_0000; // Radeon R9 290 e 390
pub const KAV: u64 = 0x800_0000; // processori A8 e A10 dal 2014
const KAB: u64 = 0x1000_0000; // Athlon 5350 e i piccoli A4, A6 ed E del 2013
const MUL: u64 = 0x2000_0000; // gli stessi, dal 2014
pub const THT: u64 = 0x4000_0000; // Radeon HD 7900, R9 280; FirePro D500 e D700, Mac Pro del 2013
pub const PIT: u64 = 0x8000_0000; // Radeon HD 7800, R9 270; FirePro D300
const VRD: u64 = 0x1_0000_0000; // Radeon HD 7700, R7 250X; Radeon R9 M370X, MacBook Pro 15" del 2015
const OLN: u64 = 0x2_0000_0000; // Radeon HD 8500 e 8600, R7 240 e 250
pub const HNN: u64 = 0x4_0000_0000; // Radeon R5 e R7 dei portatili, le più piccole
/// Le schede delle due generazioni RDNA, le GPU dentro un processore, e tutta la seconda.
pub const RDNA1: u64 = NV10 | NV12 | NV14;
pub const CARDS: u64 = NV21 | NV22 | NV23 | NV24;
pub const INSIDE: u64 = VGH | RMB | RPL | MDN;
const RDNA2: u64 = CARDS | INSIDE;
/// Prima delle RDNA: le schede e i processori dell'ultima GCN.
pub const VEGA: u64 = VG10 | VG12 | VG20;
const RAVEN: u64 = RV | PCO;
const RYZEN: u64 = RAVEN | RV2 | RN;
pub const GCN5: u64 = VEGA | RYZEN;
/// Prima delle Vega: la terza GCN e la quarta.
const ISLANDS: u64 = TPZ | TNG | FIJ;
const POLARIS: u64 = P10 | P11 | P12 | VGM;
pub const EARLY: u64 = ISLANDS | POLARIS;
/// La seconda, e chi condivide con lei come risparmiano le unità ferme.
const BEEMA: u64 = KAV | KAB | MUL;
pub const GCN2: u64 = BON | HWI | BEEMA;
const AGED: u64 = ISLANDS | GCN2;
/// La prima.
pub const GCN1: u64 = THT | PIT | VRD | OLN | HNN;
/// Qui un blocco con più di 256 fili ferma la scheda, se un altro lancio gli gira accanto (Mesa, `ac_gpu_info.c`).
const LONELY: u64 = GCN1 | BON | KAB | MUL;

/// Le regolazioni di fabbrica: famiglie, registro, bit che cambiano, valore.
const GOLDEN: [(u64, u32, u32, u32); 457] = [
    (NV10 | NV14, 0x2264, 0x7ff, 0x1fe), (NV12, 0x2264, 0x7fff, 0x1fe), (NV12, 0x22cc, !0, 0x842a_4c02),
    (RDNA1, 0x22d0, !0, 0x800), (NV10 | NV14, 0x22dc, 0x800, 0x800), (NV12, 0x22dc, 0x820, 0x820),
    (RDNA1, 0x22fc, 0x3fff_ffff, 0x800_0009), (NV10 | NV14, 0x22fd, 0x40_0000, 0x40_0000), (NV12, 0x22fd, !0, 0x444_0000),
    (NV10, 0x230c, 0x100, 0x100), (NV12 | NV14, 0x230c, 0x133, 0x130), (RDNA1, 0x244f, 0x1f_0000, 0x7_0000),
    (RDNA1, 0x2542, 0xfff7_ffff, 0x103_0000), (NV10, 0x260c, 0x2000_0000, 0x2000_0000), (NV12 | NV14, 0x260c, !0, 0x2000_0000),
    (RDNA1, 0x260d, !0, 0x420), (NV10 | NV14, 0x260e, 0x200, 0x200), (NV12, 0x260e, !0, 0x200),
    (NV10, 0x260f, 0x790_0000, 0x490_0000), (NV12 | NV14, 0x260f, !0, 0x490_0000), (RDNA1, 0x261a, !0, 0x386_0204),
    (RDNA1, 0x2632, 0xffff, 0x3f), (NV12, 0x263e, 0xc18_00ff, 0x44), (NV12, 0x2682, 0x3e_001f, 0x3c_0014),
    (NV14, 0x2682, !0, 0x3c_0014), (NV10, 0x2682, !0, 0x40_0014), (RDNA1, 0x279f, !0, 0xffff_3101),
    (RDNA1, 0x27e3, 0x1ff0_ffff, 0x500), (NV10 | NV14, 0x27e8, 0xc0_0000, 0xc0_0000), (NV12, 0x27e8, !0, 0xc0_0000),
    (NV10 | NV14, 0x2b02, 0x6000_0010, 0x4000_0010), (NV12, 0x2b02, 0xffdf_80ff, 0x479c_0010), (NV10, 0x31b7, 0x7ff, 0x5ff),
    (NV12 | NV14, 0x31b7, 0x8000_07ff, 0x5ff), (RDNA1, 0xc281, 0xff0f, 0), (RDNA1, 0xcd10, !0, 0xe4e4_e4e4),
    (RDNA1, 0xcd90, !0, 0xe4e4_e4e4), (NV10 | NV14, 0xcd94, 2, 0), (NV12, 0xcd94, 3, 0),
    (RDNA1, 0xce01, !0, 0x1402_002f), (NV10 | NV12, 0xce03, !0, 0xffff_ffcf), (NV14, 0xce03, !0, 0xffff_ffe7),
    (NV10, 0xce0c, 0xffff_9fff, 0x1188), (NV12 | NV14, 0xce0c, 0xffff_bfff, 0x188), (NV10 | NV12, 0xce21, !0, 0xffff_ffcf),
    (NV14, 0xce21, !0, 0xffff_ffe7), (NV10 | NV12, 0xce25, 0x7777_7777, 0x1032_1032), (NV10 | NV12, 0xce26, 0x7777_7777, 0x231_0231),
    (NV10 | NV14, 0xf080, 0xcd00_0000, 0xd00_0000), (NV12, 0xf080, 0xff7f_0fff, 0xd00_0100), (RDNA1, 0xf084, 0xffff_8fff, 0xffff_8100),
    (NV12 | NV14, 0xf085, 0xffff_0fff, 0xffff_0100), (NV10, 0xf086, 0xfeff_8fff, 0xfeff_8100), (NV12 | NV14, 0xf086, 0xffff_8fff, 0xffff_8100),
    (NV12 | NV14, 0xf087, 0xffff_8fff, 0xffff_8100), (NV10, 0xf08c, 0x6000_0ff0, 0x6000_0100), (NV14, 0xf08c, 0xf8ff_0fff, 0x6000_0100),
    (NV12, 0xf08c, 0xffff_cfff, 0x6000_0100), (NV10, 0xf08d, 0x4000_0000, 0x4000_0000), (NV14, 0xf08d, 0x4000_0ff0, 0x4000_0100),
    (NV12, 0xf08d, 0xffff_0fff, 0x4000_0100), (RDNA1, 0xf08e, !0, !0), (RDNA1, 0xf090, !0, !0),
    (NV10, 0xf0ac, 0x1000_0000, 0x1000_0000), (NV12 | NV14, 0xf0ac, 0xffff_0fff, 0x1000_0100), (NV10, 0xf0b1, 0xfcff_8fff, 0xf800_0100),
    (NV10, 0xf0c3, 0xfeff_0fff, 0x4000_0100),
    (NV23, 0x2245, 0x3c_0000, 0x28_0000), (NV21 | NV22, 0x2245, 0x3f_ffff, 0x28_0400), (VGH, 0x2269, 0xfff, 0xff),
    (NV22, 0x2269, 0xfff, 0x3ff), (NV23, 0x2285, 0x100_0000, 0x100_0000), (MDN, 0x2285, 0xf000_003f, 7),
    (RDNA2 & !(NV23 | MDN), 0x2285, 0xf17f_ffff, 0x120_0007), (RDNA2 & !NV24, 0x22d0, !0, 0x800), (NV23, 0x22dc, 0x800, 0x800),
    (VGH, 0x22dc, 0xffff_ffbf, 0x20), (RDNA2 & !(NV23 | NV24 | VGH), 0x22dc, 0xffff_ffbf, 0x820), (NV23, 0x2300, 0x1f, 0x10),
    (NV21 | NV22 | NV24, 0x2300, 0xe07d_f47f, 0x18_0070), (NV21 | NV22 | NV23 | VGH, 0x2302, 0x20, 0x20),
    (NV24 | RMB | RPL | MDN, 0x2302, 0x1ff, 0x20), (VGH | RPL | MDN, 0x231a, 0x17ff, 0x1000),
    (NV21 | NV23 | VGH, 0x2418, 0x1_0000, 0x1_0000), (RPL | MDN, 0x2418, 0xffff_ff7f, 0x1_0020), (NV22, 0x243b, 0xff, 4),
    (NV21 | NV22, 0x244f, !0, 0x7_0104), (NV23, 0x2542, 0x103_0000, 0x103_0000),
    (RDNA2 & !NV23, 0x2542, 0xfff7_ffff, 0x103_0000), (NV23, 0x260e, 0x280, 0x280), (VGH, 0x260e, !0, 0x200),
    (RDNA2 & !(NV23 | VGH), 0x260e, !0, 0x280), (NV23, 0x260f, 0x780_0000, 0x80_0000), (RDNA2 & !NV23, 0x260f, !0, 0x80_0000),
    (NV21 | NV22 | VGH, 0x261f, 0x7fff_0f1f, 0xb8_0000), (MDN, 0x263e, 0xc18_07ff, 0x41), (RPL, 0x263e, 0xc18_07ff, 0x42),
    (VGH, 0x263e, 0xc18_07ff, 0x142), (RMB, 0x263e, 0xc18_07ff, 0x242), (NV23, 0x27e0, 0x1d00, 0x500),
    (RDNA2 & !NV23, 0x27e0, 0x1ff1_ffff, 0x500), (NV23, 0x27e8, 0x3a0_0000, 0xa0_0000),
    (NV21 | NV22 | NV24, 0x27e8, 0xffbf_ffff, 0xa0_0000), (RMB | RPL | MDN, 0x27e8, !0, 0x10_0000),
    (VGH, 0x27e8, !0, 0x40_0000), (NV21, 0x283b, 0xff00_0000, 0xff00_0000), (NV22, 0x283b, 0xffff_8fff, 0xff00_8080),
    (NV21, 0x2953, 0xff00_0000, 0xff00_0000), (NV22, 0x2953, !0, 0xff00_8080), (NV21, 0x2afb, !0, 0x1010_0100),
    (NV21, 0x2afc, !0, 0x1700_0088), (CARDS, 0x31b3, 0x7_ffff, 0xc000), (RMB | RPL | MDN, 0x31b3, 0x7_ffff, 0xc200),
    (VGH, 0xc441, !0, 0x7_0103), (RPL, 0xcd10, 0xff, 0x44), (VGH | RMB | MDN, 0xcd10, 0xff, 0xe4), (RPL, 0xcd90, 0xff, 0x44),
    (VGH | RMB | MDN, 0xcd90, 0xff, 0xe4), (CARDS, 0xce03, !0, 0xffff_ffcf), (VGH | RMB | RPL, 0xce03, !0, 0xffff_fff3),
    (MDN, 0xce03, !0, !0), (NV23, 0xce08, 0x4000_0000, 0x4000_0000), (RDNA2 & !NV23, 0xce08, 0xff8f_ff0f, 0x580f_1008),
    (NV23, 0xce0c, 0x4_0000, 0), (INSIDE | NV22 | NV24, 0xce0c, 0xf7ff_ffff, 0xf8_0988),
    (NV21, 0xce0c, 0xf7ff_ffff, 0x10f8_0988), (CARDS, 0xce21, !0, 0xffff_ffcf), (VGH | RMB | RPL, 0xce21, !0, 0xffff_fff3),
    (MDN, 0xce21, !0, !0), (INSIDE, 0xce25, 0x7777_7777, 0x3210_3210), (INSIDE, 0xce26, 0x7777_7777, 0x3210_3210),
    (NV23, 0xf07a, 0x3000_0000, 0x3000_0000), (NV24, 0xf07a, 0xb000_0ff0, 0x3000_0100),
    (NV21 | NV22 | VGH, 0xf07a, 0xff7f_0fff, 0x3000_0100), (NV23, 0xf07b, 0x7e00_0000, 0x7e00_0000),
    (NV24, 0xf07b, 0xff00_0000, 0x7e00_0000), (NV21 | NV22 | VGH, 0xf07b, 0xff7f_0fff, 0x7e00_0100),
    (NV21 | NV23 | NV24, 0xf07c, 0x7800_0000, 0x7800_0000), (NV22 | RMB | RPL | MDN, 0xf07c, 0xff7f_0fff, 0x7800_0100),
    (NV21 | NV22, 0xf07d, 0xff7f_0fff, 0x7800_0100),
    // Chi frena quando lo chiede l'alimentatore: due registri si scelgono per numero e si scrivono accanto.
    (RDNA2, 0x329c, !0, 1), (RDNA2, 0x329d, !0, 0xf9_c801), (RDNA2, 0x3290, !0, 0xa024), (RDNA2, 0x3280, !0, 0x1a), (RDNA2, 0x3281, !0, 4),
    (GCN5 & !(VG12 | RN), 0xcf2, 0xff00, 0x800), (GCN5 & !(VG12 | RN), 0xcf3, 0xff_00ff, 0x8_0008),
    (GCN5 & !RN, 0x2231, 0x3fff_3af3, 0x1920_0000), (RAVEN | VG10, 0x2243, 0x800_0000, 0x800_0000),
    (RV2, 0x2243, 0x3f8f_ffff, 0x800_0080), (RAVEN | VG10, 0x2246, 0x800_0000, 0x800_0000),
    (RV2, 0x2246, 0x3f8f_ffff, 0x800_0080), (RAVEN | RV2, 0x2269, 0xfff, 0xff), (VEGA, 0x2269, 0xfff, 0x3ff),
    (GCN5 & !RN, 0x22cf, 3, 0), (GCN5, 0x22fc, 0x3fff_ffff, 1), (VG10, 0x22fd, 0x8000, 0x8000),
    (VG20, 0x22fd, 0xff84_0000, 0x404_0000), (VG12 | RV2 | RN, 0x22fd, !0, 0x404_0000), (RAVEN, 0x22fd, !0, 0x404_8000),
    (VEGA, 0x2301, 0x300_0000, 0x200_0000), (VEGA, 0x230d, 0x1000, 0x1000), (VG10, 0x2525, 0x1800, 0x800),
    (VG20, 0x2525, 0x100_0000, 0x100_0000), (RAVEN, 0x2525, 0x1bd_9f33, 0x800), (VG12 | RV2, 0x2525, 0x1bd_9f33, 0x100_0000),
    (GCN5, 0x2542, 0xffff_feef, 0x10b_0000), (VG10 | VG20 | RN, 0x260d, 0xf00f_ffff, 0x400),
    (RAVEN | VG12 | RV2, 0x260d, 0xf00f_ffff, 0x420), (VG10 | VG20, 0x260e, 0x8000_0000, 0x8000_0000),
    (RN, 0x263e, 0xf3e7_77ff, 0x2000_0042), (VG20, 0x263e, 0xf3e7_77ff, 0x2201_4042), (RAVEN, 0x263e, 0xffff_77ff, 0x2400_0042),
    (VG12, 0x263e, 0xffff_77ff, 0x2410_4041), (RV2, 0x263e, 0xffff_77ff, 0x2601_3041), (VG10, 0x263e, 0xffff_77ff, 0x2a11_4042),
    (GCN5 & !RN, 0x2640, 0xf, 0), (RN, 0x2642, 0xf3e7_77ff, 0x2000_0042), (VG20, 0x2642, 0xf3e7_77ff, 0x2201_4042),
    (RAVEN, 0x2642, 0xffff_77ff, 0x2400_0042), (VG12, 0x2642, 0xffff_77ff, 0x2410_4041),
    (RV2, 0x2642, 0xffff_77ff, 0x2601_3041), (VG10, 0x2642, 0xffff_77ff, 0x2a11_4042), (VG10, 0x2680, 0xf000, 0x2000),
    (RYZEN | VG12, 0x2680, 0xfffd_f3cf, 0x1_4104), (VG12 | VG20, 0x2682, 0xf00_0000, 0xa00_0000),
    (RV2 | RN, 0x2682, 0xff7f_ffff, 0xa00_0000), (RAVEN | VG10 | VG20, 0x2683, 0x3000_0000, 0x1000_0000),
    (VG12, 0x2688, 0x80, 0x80), (VG20, 0x2688, 0xf00_0080, 0x400_0080), (RV2, 0x2688, 0xff7f_ffff, 0x400_0000),
    (RN, 0x270c, !0, 0xcccc), (RAVEN | VG10, 0x278c, 0x3_0000, 0x2_0000), (VG20, 0x278c, 0x3_0000, 0x3_0000),
    (RV2, 0x2b03, !0, 0x10), (RAVEN | RN, 0x2b03, !0, 0x3120), (VG12, 0x2b03, !0, 0x7632_5410),
    (VG10 | VG20, 0x2b03, !0, 0xb5d3_f197), (RYZEN | VG12, 0x2b04, !0, 0), (VG10 | VG20, 0x2b04, !0, 0x4a2c_0e68),
    (RAVEN | VG10, 0x303c, 0x800_0000, 0x800_0000), (RV2, 0x303c, 0x7f8f_ffff, 0x800_0080),
    (RAVEN | VG10, 0x303d, 0x800_0000, 0x800_0000), (RV2, 0x303d, 0x7f0f_ffff, 0x800_0080),
    (RAVEN | VG10, 0x303e, 0x800_0000, 0x800_0000), (RV2, 0x303e, 0xff8f_ffff, 0x800_0080),
    (GCN5 & !RN, 0x307f, 0x8000, 0x8000), (GCN5 & !RN, 0x30bd, 0x800, 0x800), (GCN5 & !RN, 0x30be, 0x800, 0x800),
    (GCN5 & !RN, 0x31b7, !0, 0x1ff), (VEGA, 0x31dc, 0x7_ffff, 0x800), (VEGA, 0x31dd, 0x7_ffff, 0x800),
    (VG12, 0x31e6, 0x1ff_ffff, 0xff87), (VG10 | VG20, 0x31e6, 0x1ff_ffff, 0xff_ff87), (VG12, 0x31e7, 0x1ff_ffff, 0xff8f),
    (VG10 | VG20, 0x31e7, 0x1ff_ffff, 0xff_ff8f), (RAVEN, 0xa293, 0x600_0000, 0x600_0000), (GCN5, 0xc281, 0xff0f, 0),
    (VG10, 0xc441, 0xf, 7), (VG20, 0xc441, 0xffff_010f, 0x100_0107), (VG12, 0xc441, 0xffff_03ff, 0x100_0107),
    (RAVEN | VG10, 0xecb2, 0x800_0000, 0x800_0000), (RV2, 0xecb2, 0xff0f_ffff, 0x800_0080),
    (RAVEN | VG10, 0xecb3, 0x800_0000, 0x800_0000), (RV2, 0xecb3, 0xff0f_ffff, 0x800_0080),
    (RAVEN | VG10, 0xecb4, 0x800_0000, 0x800_0000), (RV2, 0xecb4, 0xff0f_ffff, 0x800_0080),
    (RAVEN | VG10, 0xecb5, 0x800_0000, 0x800_0000), (RV2, 0xecb5, 0xff0f_ffff, 0x800_0080),
    (RAVEN | VG10, 0xeccd, 0x800_0000, 0x800_0000), (RV2, 0xeccd, 0xff0f_ffff, 0x800_0080), (GCN5 & !RN, 0xfa04, !0, 0),
    (GCN5 & !RN, 0xfa05, !0, 0x2544_c382), (VG10 | VG20, 0x1_a0ae, 7, 2), (VG10 | VG20, 0x1_a242, 0x30, 0x20),
    (BON | KAB | MUL, 0x136, 0xfff, 0x100), (GCN1 | BON | HWI, 0x31e, 0x80, 0), (BON | HWI, 0x390, 0x1fff, 0x1fff),
    (BON | HWI | KAV, 0x3e4, !0, 0x100), (BON | HWI | KAV, 0x3e6, 0x101, 0), (GCN1, 0x409, !0, 0x100),
    (GCN1 & !HNN, 0x40b, 0x101, 0), (EARLY & !TPZ, 0x52c, 0xfff_ffff, 0xfff_ffff), (GCN1, 0x52c, 0xfff_ffff, !0),
    (EARLY & !TPZ | GCN1, 0x52d, 0xfff_ffff, 0xfff_ffff), (EARLY & !TPZ | GCN1, 0x52e, 0xfff_ffff, 0xfff_ffff),
    (EARLY & !TPZ | GCN1, 0x52f, 0xfff_ffff, 0xfff_ffff), (GCN1, 0x570, 0xc_0fc0, 0xc_0400), (HWI, 0x570, !0, 0x400),
    (GCN1, 0x583, !0, 0x100), (AGED & !TPZ | GCN1, 0x82a, !0, 0x104), (HWI, 0x848, 0x7f, 0x1b), (TNG, 0x848, 0x7f, 0x28),
    (BON, 0x860, 0x7fb6, 0x2191), (TNG, 0x875, 0x7fb6, 0x991), (BON | HWI, 0x877, 0x7fb6, 0x2191), (BON, 0x878, 0x7fb6, 0x2191),
    (BON, 0x883, 0x7fb6, 0x21_a1b1), (BON, 0x884, 0x7fb6, 0x20_21b1), (BON, 0x886, 0x7fb6, 0x21_21b1),
    (BON, 0x887, 0x7fb6, 0x20_21b1), (KAB | MUL, 0x902, 0xf_ffff, 0xc_007f), (GCN1 | BON | HWI, 0x903, 0x7ff, 0),
    (GCN1 & !PIT, 0x992, 0xc_0000, 0xc_0000), (GCN1 & !PIT, 0x993, 0xc_0000, 0xc_0000), (THT, 0x9df, 3, 0x7ff),
    (TNG | P10, 0x9e1, 3, 0), (GCN1 & !THT | BON | HWI, 0xab9, 0x7_3ffe, 0x22a2), (GCN2, 0xbd2, 0x7377_3777, 0x1201_0001),
    (GCN1, 0xbd4, 1, 1), (HWI, 0xbd4, !0, 0x902), (AGED | GCN1, 0xc33, 0xc000_0fff, 0x104), (BON, 0xcd4, 0xc_0fc0, 0x4_0200),
    (P10, 0xcd4, 0xc_0fc0, 0xc_0200), (HWI, 0xcd4, !0, 0x200), (BON | HWI, 0xcd5, 0x333, 0x333),
    (BON | HWI, 0xd43, 0x81_0000, 0x408a_f000), (BON | HWI, 0xd8a, 0x3f, 0xa), (BON | HWI, 0xd8b, 0x3f, 0xa),
    (GCN2, 0xf9e, 1, 2), (GCN1 & !HNN, 0x1579, 0xff00_0fff, 0x100), (HWI, 0x1579, !0, 0x20_0100),
    (TNG | FIJ | BON | KAV, 0x1579, !0, 0x60_0100), (KAB | MUL, 0x1579, !0, 0xfc00_0100), (KAB | MUL, 0x200c, 0x1f0f, 0x100a),
    (AGED | GCN1, 0x21c2, !0, 0x90_0100), (GCN1, 0x21d8, !0, 0x2b16), (GCN1, 0x21d9, !0, 0x6030), (GCN1, 0x21ff, !0, 0),
    (EARLY & !TPZ, 0x2232, 4, 4), (GCN1, 0x225f, !0, 0x600_0100), (GCN1, 0x2261, !0, 0x600_0100), (GCN1, 0x2286, !0, 0x100),
    (TNG, 0x2295, 0x3ff, 0xfc), (GCN1, 0x22ca, !0, 0x100), (EARLY, 0x22fc, !0, 0x2000_0001),
    (POLARIS & !P10, 0x2300, 0x7f8_0000, 0x118_0000), (P10, 0x2300, 0x7f8_0000, 0x718_0000), (GCN2 | GCN1, 0x2300, !0, 0),
    (ISLANDS, 0x2303, 0x1f_ffff, 0x6fd), (GCN1, 0x2362, !0, 0x100), (GCN1, 0x2363, !0, 0x100),
    (THT | VRD, 0x23a1, 0x1ff_1f3f, 0), (THT | VRD, 0x23a2, 0x1ff_1f3f, 0), (GCN1, 0x240c, !0, 0x100),
    (GCN1, 0x240d, !0, 0x100), (GCN1, 0x240e, !0, 0x100), (GCN1, 0x240f, !0, 0x100),
    (GCN2 & !BON, 0x2440, 0x300_0000, 0x300_0000), (BON, 0x2440, 0x300_0000, 0x362_c688), (HNN, 0x2440, 0x3e0_0000, 0x360_0000),
    (GCN1 & !HNN, 0x2440, 0x7ff_ffff, 0x300_0000), (FIJ, 0x244f, 0xf, 9), (GCN1, 0x2451, !0, 0x100),
    (GCN1, 0x2454, !0, 0x9694_0200), (GCN1, 0x24a8, !0, 0x100), (GCN1, 0x24a9, !0, 0x100), (GCN1, 0x2527, !0, 0x100),
    (GCN1, 0x2542, 0x1_0000, 0x1_0000), (EARLY, 0x2542, 0xf_000f, 0xb_0000), (GCN2, 0x2542, !0, 0x1_0000),
    (GCN1, 0x2544, !0, 0x100), (GCN1, 0x25dd, !0, 0x100), (EARLY, 0x260d, 0xf00f_ffff, 0x400),
    (TPZ, 0x260e, 0xc000_0000, 0xc000_0000), (GCN1, 0x261a, !0, 0x100), (GCN2 & !HWI, 0x263e, 0x7377_3777, 0x1201_0001),
    (HNN, 0x263e, !0, 0x201_0001), (VRD | OLN, 0x263e, !0, 0x1201_0002), (HWI | THT | PIT, 0x263e, !0, 0x1201_1003),
    (TPZ, 0x263e, !0, 0x2201_0001), (P11 | P12, 0x263e, !0, 0x2201_1002), (TNG | FIJ | P10 | VGM, 0x263e, !0, 0x2201_1003),
    (TPZ | TNG, 0x2640, 0xf, 0), (TPZ | TNG, 0x2683, 0x40, 0x40), (POLARIS | FIJ, 0x2683, 0x1ff, 0x40),
    (P11 | P12, 0x2684, 0xf3cf, 0x7208), (P10 | VGM, 0x2684, 0x1_f3cf, 0x7208), (TNG, 0x2684, 0xfffd_f3cf, 0x7208),
    (VGM, 0x2686, 0xf00_0000, 0xd00_0000), (POLARIS & !VGM, 0x2686, 0xf00_0000, 0xf00_0000), (GCN1, 0x2698, !0, 0x100),
    (HWI, 0x2b02, 0x2000_0000, 0xf9c_0000), (TPZ, 0x2b03, !0, 0x10), (BON | VRD, 0x2b03, !0, 0x1032),
    (P11 | P12 | OLN | HNN, 0x2b03, !0, 0x3210), (HWI, 0x2b03, !0, 0x3120_b9a8), (VGM | PIT, 0x2b03, !0, 0x3276_1054),
    (KAV, 0x2b03, !0, 0x5476_3210), (TNG | THT, 0x2b03, !0, 0xa921_0876), (POLARIS | GCN1 & !THT | TPZ, 0x2b04, !0, 0),
    (TNG | THT, 0x2b04, !0, 0x543b), (HWI, 0x2b04, !0, 0x7564_fdec), (THT, 0x2b05, 0x200, 0x2fb), (VRD, 0x2b05, 0x3ff, 3),
    (HWI, 0x2b05, 0x3ff, 0xf), (TPZ | HNN, 0x2b05, 0x3ff, 0xf1), (P11 | P12 | BON | OLN, 0x2b05, 0x3ff, 0xf3),
    (P10 | VGM | PIT, 0x2b05, 0x3ff, 0xf7), (FIJ, 0x2b05, 0x3ff, 0xff), (TNG, 0x2b05, 0x3ff, 0x2fb), (GCN1, 0x2b15, !0, 0x100),
    (GCN1, 0x2b60, !0, 0x100), (HWI, 0x2b80, 0x10_0000, 0xf_f07c), (EARLY, 0x2b80, 0x10_0000, 0xf31f_ff7f),
    (GCN1, 0x2b81, !0, 0x100), (ISLANDS, 0x2b84, 2, 2), (GCN1, 0x2bc1, !0, 0x100), (GCN1, 0x3059, !0, 0x100),
    (AGED & !TPZ | GCN1, 0x3079, 1, 1), (GCN2, 0x3080, 0x80_0000, 0x80_0000), (HWI, 0x30c6, !0, 0x2_0200),
    (GCN1, 0x30e0, !0, 0x100), (GCN1, 0x3100, !0, 0xffff_fffc), (GCN1, 0x3101, !0, 0x20_003c),
    (GCN2 & !HWI, 0x3108, !0, 0xffff_fffc), (HWI, 0x3108, !0, 0xffff_fffd), (GCN2, 0x3109, !0, 0x20_003c),
    (GCN1, 0x311e, !0, 0x80), (AGED | EARLY, 0x31c0, 0xfff, 0x492), (GCN2 & !BON, 0x31da, 8, 8), (HWI, 0x31dc, 0xf00, 0x800),
    (AGED & !HWI | EARLY, 0x31dc, !0, 0x800), (HWI, 0x31dd, 0xf00, 0x800), (AGED & !HWI | EARLY, 0x31dd, !0, 0x800),
    (HWI, 0x31e6, 0xff_ffff, 0xff_7fbf), (GCN2 & !HWI, 0x31e6, !0, 0x7fbf), (EARLY, 0x31e6, !0, 0xff_7fbf),
    (HWI, 0x31e7, 0xff_ffff, 0xff_7faf), (GCN2 & !HWI, 0x31e7, !0, 0x7faf), (EARLY, 0x31e7, !0, 0xff_7faf),
    (P11 | P12, 0xa0d4, 0x3f3f_ffff, 0x1600_0012), (VGM, 0xa0d4, 0x3f3f_ffff, 0x3a00_161a), (TPZ, 0xa0d4, !0, 2),
    (TNG | P10, 0xa0d4, !0, 0x1600_0012), (FIJ, 0xa0d4, !0, 0x3a00_161a), (P11 | P12, 0xa0d5, 0x3f, 0),
    (VGM, 0xa0d5, 0x3f, 0x2e), (TPZ, 0xa0d5, !0, 0), (TNG | P10, 0xa0d5, !0, 0x2a), (FIJ, 0xa0d5, !0, 0x2e),
    (EARLY, 0xc281, 0xff0f, 0), (ISLANDS, 0xec48, !0, !0), (POLARIS, 0xec49, 3, 0x1_003c), (TPZ | TNG, 0xec49, !0, 0x20_003c),
    (FIJ, 0xec49, !0, 0x21_003c), (POLARIS, 0xec9d, !0, 0x1_003c), (BON, 0xf000, !0, 0x14_0000), (KAB, 0xf000, !0, 0x6e94_4040),
    (HWI | KAV, 0xf000, !0, 0x9694_0200), (ISLANDS | MUL, 0xf000, !0, 0x96e0_0200), (KAV, 0xf003, 0xffff_0001, 0xff00_0000),
    (AGED, 0xf080, !0, 0x100), (AGED, 0xf081, !0, 0x100), (AGED, 0xf082, !0, 0x100), (AGED, 0xf084, !0, 0x600_0100),
    (AGED, 0xf085, !0, 0x600_0100), (AGED, 0xf086, !0, 0x600_0100), (AGED, 0xf088, !0, 0x100), (AGED, 0xf089, !0, 0x100),
    (AGED, 0xf08c, !0, 0x100), (AGED & !BON, 0xf08d, !0, 0x100), (BON, 0xf08d, !0, 0x4000_0300), (AGED, 0xf094, !0, 0x100),
    (AGED, 0xf095, !0, 0x100), (AGED, 0xf096, !0, 0x100), (AGED, 0xf097, !0, 0x100), (AGED, 0xf098, !0, 0x100),
    (AGED, 0xf09c, !0, 0x100), (AGED, 0xf09d, !0, 0x100), (AGED, 0xf09e, !0, 0x100), (AGED & !TPZ, 0xf09f, !0, 0x100),
    (TPZ, 0xf09f, !0, 0xff00_0100), (AGED, 0xf0a0, !0, 0x100), (AGED, 0xf0a4, !0, 0x100), (AGED, 0xf0a8, !0, 0x100),
    (AGED, 0xf0ac, !0, 0x100), (AGED, 0xf0ad, !0, 0x100), (AGED & !(TPZ | BON), 0xf0b0, !0, 0x100),
    (TPZ | BON, 0xf0b0, !0, 0xc000_0100), (GCN2 & !BON, 0xf0b1, !0, 0x100), (TNG | FIJ, 0xf0b1, !0, 0x4000_0100),
    (TPZ | BON, 0xf0b1, !0, 0xc000_0100), (AGED & !(TPZ | BON), 0xf0b2, !0, 0x100), (TPZ | BON, 0xf0b2, !0, 0xc000_0100),
    (AGED, 0xf0b8, !0, 0x100), (AGED, 0xe, !0, 0x140_001c), (ISLANDS, 0xf, 0xf_0000, 0), (GCN2, 0xf, 0xf_0000, 0xf_0000),
    (AGED, 0x88, !0, 0xc060_000c), (AGED, 0x89, 0xc000_0fff, 0x100), (P10, 0x1ac, !0, 0xc050_00dc), (P10, 0x1ad, 0x7f, 0x18),
    (GCN1, 0xc, !0, 0x40), (GCN1, 0xd, 0x40, 0x4040), (GCN1, 0xc, !0, 0x1c), (GCN1, 0xd, 0xf_0000, 0xf_0000),
];

/// Grandezza della memoria, in MB.
const MEMSIZE: u32 = 0xde3;
/// I registri che seguono parlano a tutte le unità.
const EVERYONE: u32 = 7 << 29;
/// Due registri della coda, contati dal primo.
const ACTIVE: u32 = 2;
const LEAVE: u32 = 0x18;

/// Un blocco che traduce gli indirizzi: dove cominciano i suoi registri, e quelli che dicono dov'è la
/// memoria; dove sta la sua quinta regolazione, se c'è; se tiene vicino ciò che riguarda uno stesso spazio.
#[derive(Clone, Copy)]
struct Hub {
    vm: u32,
    mc: u32,
    fifth: u32,
    close: bool,
}

impl Hub {
    /// Da dove si contano i registri degli errori: senza la quinta regolazione, un posto prima.
    fn late(&self) -> u32 {
        self.vm - (self.fifth == 0) as u32
    }

    /// Di uno spazio: la tabella più alta, il primo indirizzo, l'ultimo.
    fn space(&self, id: u32) -> [u32; 3] {
        if self.close { [0x240, 0x242, 0x244].map(|r| self.vm + r + 8 * id) } else { [0xab, 0xcb, 0xeb].map(|r| self.vm + r + 2 * id) }
    }

    /// Di uno di quelli che dimenticano: il turno, la richiesta, la risposta, fin dove arriva.
    fn broom(&self, k: u32) -> [u32; 4] {
        if self.close { [0x300, 0x301, 0x302, 0x303].map(|r| self.vm + r + 8 * k) } else { [0x51 + k, 0x63 + k, 0x75 + k, 0x87 + 2 * k].map(|r| self.vm + r) }
    }
}

/// Dove stanno i registri che cambiano posto: i due blocchi che traducono gli indirizzi, uno per il calcolo
/// e uno per il resto della scheda; a quale gruppo di unità, e di quale coda (motore 1 = bit 2) o di quale spazio (dal
/// bit 4), parlano i registri che seguono; il processore dei comandi di calcolo, e ciò che lo ferma; chi dà i turni
/// alle code (0 = nessuno); la coda; chi bada al motore.
struct Places {
    hubs: [Hub; 2],
    steer: u32,
    select: u32,
    engine: u32,
    still: u32,
    turns: u32,
    queue: u32,
    keeper: u32,
}

const FIRST: Places = Places {
    hubs: [Hub { vm: 0x2840, mc: 0x296b, fifth: 0x21, close: false }, Hub { vm: 0x1a680, mc: 0x1a857, fifth: 0x21, close: false }],
    steer: 0xc200,
    select: 0x2022,
    engine: 0x208d,
    still: 1 << 30 | 1 << 28,
    turns: 0xecaa,
    queue: 0x3209,
    keeper: 0xec00,
};
const SECOND: Places = Places { hubs: [Hub { vm: 0x281c, mc: 0x2947, fifth: 0x20, close: false }, FIRST.hubs[1]], engine: 0x21b5, turns: 0xeca1, ..FIRST };
const WITHIN: Places = Places { hubs: [SECOND.hubs[0], Hub { vm: 0x1a700, mc: 0x1a8d7, fifth: 0x20, close: true }], ..SECOND };
/// Prima delle RDNA.
const BEFORE: Places = Places { hubs: [Hub { fifth: 0, ..FIRST.hubs[0] }, Hub { mc: 0x1a817, fifth: 0, ..FIRST.hubs[1] }], queue: 0x3245, ..FIRST };
/// Prima delle Vega: chi traduce gli indirizzi è uno solo, e sta in `early.rs`.
const LONG_BEFORE: Places = Places { select: 0x391, ..BEFORE };
/// Prima della terza GCN.
const FAR_BEFORE: Places = Places { turns: 0, keeper: 0x30c0, ..LONG_BEFORE };
/// La prima: i comandi passano dal processore della grafica.
const DAWN: Places = Places { steer: 0x200b, engine: first::ENGINE, still: first::STILL, ..FAR_BEFORE };

#[derive(Clone, Copy)]
pub struct Model {
    pub fam: u64,
    pub gen: Gen,
    /// L'archivio dei suoi firmware, e come cominciano i loro nomi.
    pub files: &'static str,
    /// Le file di unità, due per ogni parte della scheda, e le coppie di unità di ogni fila. Prima delle RDNA una fila
    /// per parte, e unità da sole.
    rows: u32,
    pairs: u32,
    at: &'static Places,
}

impl Model {
    /// Dal nome nel catalogo e dal numero PCI.
    pub fn find(name: &str, device: u16) -> Option<Model> {
        let (fam, files, rows, pairs) = match name {
            "Navi 10" => (NV10, "rdna1/navi10", 4, 5),
            "Navi 12" => (NV12, "rdna1/navi12", 4, 5),
            "Navi 14" => (NV14, "rdna1/navi14", 2, 6),
            "Navi 21" => (NV21, "rdna2/navi21", 8, 5),
            "Navi 22" => (NV22, "rdna2/navi22", 4, 5),
            "Navi 23" => (NV23, "rdna2/navi23", 4, 4),
            "Navi 24" => (NV24, "rdna2/navi24", 2, 4),
            "VanGogh" | "Sephiroth" => (VGH, "rdna2/vangogh", 1, 4),
            "Rembrandt" => (RMB, "rdna2/rembrandt", 2, 3),
            "Raphael" | "Granite Ridge" => (RPL, "rdna2/raphael", 1, 1),
            "Mendocino" => (MDN, "rdna2/mendocino", 1, 1),
            "Vega 10" => (VG10, "vega/vega10", 4, 16),
            "Vega 12" => (VG12, "vega/vega12", 4, 5),
            "Vega 20" => (VG20, "vega/vega20", 4, 16),
            "Raven" if device == 0x15d8 => (PCO, "vega/picasso", 1, 11),
            "Raven" => (RV, "vega/raven", 1, 11),
            "Raven 2" => (RV2, "vega/raven2", 1, 3),
            "Renoir" => (RN, "vega/renoir", 1, 8),
            "Topaz" => (TPZ, "gcn3/topaz", 1, 6),
            "Tonga" => (TNG, "gcn3/tonga", 4, 8),
            "Fiji" => (FIJ, "gcn3/fiji", 4, 16),
            "Polaris 10" => (P10, "gcn3/polaris10", 4, 9),
            "Polaris 11" => (P11, "gcn3/polaris11", 2, 8),
            "Polaris 12" => (P12, "gcn3/polaris12", 2, 5),
            "Vegam" => (VGM, "gcn3/vegam", 4, 6),
            "Bonaire" => (BON, "gcn2/bonaire", 2, 7),
            "Hawaii" => (HWI, "gcn2/hawaii", 4, 11),
            "Kaveri" => (KAV, "gcn2/kaveri", 1, 8),
            "Kabini" => (KAB, "gcn2/kabini", 1, 2),
            "Mullins" => (MUL, "gcn2/mullins", 1, 2),
            "Tahiti" => (THT, "gcn1/tahiti", 4, 8),
            "Pitcairn" => (PIT, "gcn1/pitcairn", 4, 5),
            "Verde" => (VRD, "gcn1/verde", 2, 5),
            "Oland" => (OLN, "gcn1/oland", 1, 6),
            "Hainan" => (HNN, "gcn1/hainan", 1, 5),
            _ => return None,
        };
        let (gen, at) = match fam {
            _ if fam & GCN1 != 0 => (Gen::Gcn1, &DAWN),
            _ if fam & GCN2 != 0 => (Gen::Gcn2, &FAR_BEFORE),
            _ if fam & EARLY != 0 => (Gen::Gcn3, &LONG_BEFORE),
            _ if fam & GCN5 != 0 => (Gen::Gcn5, &BEFORE),
            _ if fam & RDNA1 != 0 => (Gen::Rdna, &FIRST),
            _ if fam & CARDS != 0 => (Gen::Rdna, &SECOND),
            _ => (Gen::Rdna, &WITHIN),
        };
        Some(Model { fam, gen, files, rows, pairs, at })
    }

    /// Prima delle RDNA.
    pub fn old(&self) -> bool {
        self.gen < Gen::Rdna
    }

    /// Prima delle Vega.
    pub fn early(&self) -> bool {
        self.gen < Gen::Gcn5
    }

    /// Prima della terza GCN: i firmware li scrive il driver.
    pub fn bare(&self) -> bool {
        self.gen < Gen::Gcn3
    }

    /// La prima GCN: vedi `first.rs`.
    pub fn first(&self) -> bool {
        self.gen == Gen::Gcn1
    }

    /// Un lancio a blocchi grandi deve girare da solo.
    pub fn lonely(&self) -> bool {
        self.fam & LONELY != 0
    }

    /// File di unità, e quante in ognuna.
    pub fn units(&self) -> (u32, u32) {
        (self.rows, self.pairs)
    }

    /// I registri di chi bada al motore.
    pub fn keeper(&self) -> u32 {
        self.at.keeper
    }

    /// Una scheda a sé, non dentro un processore.
    pub fn card(&self) -> bool {
        self.fam & (INSIDE | RYZEN | BEEMA) == 0
    }
}

/// Dove sta ciò che serve alle tabelle delle pagine: il blocco del driver nella memoria della scheda, che comincia
/// con una pagina a perdere, e una pagina a perdere in RAM.
#[derive(Clone, Copy, Default)]
pub struct Roots {
    pub at: u64,
    pub blank: u64,
}

/// Dove sta ciò che serve a una coda, per la scheda.
pub struct Queue {
    pub ring: u64,
    pub read: u64,
    pub write: u64,
    pub copy: u64,
    pub events: u64,
    /// Una parola con tutte le unità accese.
    pub units: u64,
}

/// I registri che dicono in che stato è una scheda ferma, quattro per riga.
pub type Watch = [[(&'static str, u32); 4]; 4];

/// La scheda e chi la serve.
pub struct Hw<H, R> {
    pub host: H,
    pub io: R,
    pub model: Model,
    /// Byte di memoria, dove comincia per chi sta nella scheda e dove per le tabelle delle pagine.
    pub size: u64,
    pub base: u64,
    pub real: u64,
    pub roots: Roots,
    /// Prima della terza GCN i suoi firmware, e da che registro entrano: servono anche per ripartire.
    pub kept: Vec<(u32, Vec<u8>)>,
}

impl<H: Host, R: Regs> Hw<H, R> {
    pub fn until(&self, us: u64, ok: impl Fn(&R) -> bool) -> bool {
        let end = self.host.now_us() + us;
        while !ok(&self.io) {
            if self.host.now_us() > end {
                return ok(&self.io);
            }
            core::hint::spin_loop();
        }
        true
    }

    pub fn pause(&self, us: u64) {
        self.until(us, |_| false);
    }

    pub fn set(&mut self, at: u32, clear: u32, set: u32) {
        let v = self.io.r32(at) & !clear | set;
        self.io.w32(at, v);
    }

    /// Un indirizzo in due registri.
    pub fn pair(&mut self, at: u32, v: u64) {
        self.io.w32(at, v as u32);
        self.io.w32(at + 1, (v >> 32) as u32);
    }

    /// Guarda la memoria.
    pub fn look(&mut self) -> Result<(), Error> {
        let early = self.model.early();
        let mb = self.io.r32(if early { 0x150a } else { MEMSIZE });
        if mb == 0 || mb == !0 {
            self.io.note(format_args!("il firmware del computer non l'ha accesa"));
            return Err(Error::Unsupported);
        }
        self.size = (mb as u64) << 20;
        if early {
            // Certe schede hanno numeri a caso nella metà alta.
            if mb > 0xffff && mb & 0xffff != 0 {
                self.size = (mb as u64 & 0xffff) << 20;
            }
            self.base = (self.io.r32(0x809) as u64 & 0xffff) << 24;
            if !self.model.card() {
                self.real = (self.io.r32(0x81a) as u64 & 0x3_ffff) << 22;
            }
            return Ok(());
        }
        let [mc, other] = self.model.at.hubs.map(|h| h.mc);
        self.base = (self.io.r32(mc + 0x15) as u64 & 0xff_ffff) << 24;
        self.real = (self.io.r32(mc) as u64) << 24;
        // Se i due blocchi non sono d'accordo, i registri non stanno dove si crede.
        if self.io.r32(other + 0x15) != self.io.r32(mc + 0x15) {
            self.io.note(format_args!("i suoi registri stanno in un posto inatteso"));
            return Err(Error::Unsupported);
        }
        // I Ryzen 2000 e 3000 più piccoli hanno lo stesso numero PCI degli altri: li dice la loro revisione.
        if self.model.fam & RAVEN != 0 && self.io.r32(0xd2f) >> 24 & 15 > 7 {
            self.model = Model::find("Raven 2", 0).unwrap_or(self.model);
        }
        Ok(())
    }

    /// Come finiscono i nomi dei firmware che questa scheda ha diversi dalle sorelle: le Navi 14 da lavoro (Radeon Pro
    /// W5500), i Ryzen 3000 da scrivania, e i Ryzen 2000 a cui il firmware del computer ha aggiornato chi governa la corrente.
    pub fn tail(&mut self, device: u16, revision: u8) -> &'static str {
        match self.model.fam {
            f if f & EARLY != 0 => self.kick(device, revision),
            NV14 if device != 0x7340 || revision == 0 => "_wks",
            PCO if revision & 0xe8 == 0xc8 => "_am4",
            RV => if self.manager() >= 0x4_1e2b { "_kicker" } else { "" },
            _ => "",
        }
    }

    /// Chiede a chi governa la corrente di un Ryzen 2000 che versione è.
    fn manager(&mut self) -> u32 {
        let said = |r: &R| r.r32(0x1649a) != 0;
        self.until(10_000, said);
        self.io.w32(0x1649a, 0);
        self.io.w32(0x16482, 2);
        if self.until(100_000, said) { self.io.r32(0x16492) } else { 0 }
    }

    /// Le file di unità spente in fabbrica, un bit l'una: solo RDNA 2 lo dice.
    fn dark(&self) -> u32 {
        if self.model.fam & RDNA2 == 0 {
            return 0;
        }
        (self.io.r32(0x2249) | self.io.r32(0x224a)) >> 8 & ((1 << self.model.rows) - 1)
    }

    /// Picosecondi fra due battiti del suo orologio.
    pub fn tick(&mut self) -> u32 {
        match self.model.fam {
            _ if self.model.early() => self.pace(),
            RV | PCO | RV2 => 40_000,
            f if f & VEGA != 0 => 37_037,
            _ => 10_000,
        }
    }

    /// Apre le strade fra CPU e scheda: i campanelli, e un registro da toccare per far arrivare ciò che
    /// la CPU scrive nella sua memoria (`land`).
    pub fn open(&mut self) {
        if self.model.early() {
            return self.unlock();
        }
        self.io.w32(0xde0, 1);
        self.io.w32(0xe4d, 0x7f000);
        self.set(0xff3, 0, 1);
        if self.model.old() {
            // Dove comincia la memoria che la CPU vede.
            self.io.w32(0xf60, (self.base >> 8) as u32);
            self.io.w32(0xf62, (self.base >> 40) as u32);
        }
    }

    /// Ciò che la CPU ha scritto nella memoria della scheda ci arriva.
    pub fn land(&mut self) {
        let (at, v, back) = if self.model.early() { (0x1520, 1, 0x1520) } else { (0x7f000 / 4, 0, MEMSIZE) };
        self.io.w32(at, v);
        self.io.r32(back);
    }

    /// La CPU legge la memoria della scheda com'è adesso.
    pub fn fresh(&mut self) {
        self.io.w32(0xff1, 1);
        self.io.r32(0xff1);
    }

    /// Accende le tabelle delle pagine: per il driver (spazio 0) e per i programmi (spazio 1) sono le
    /// stesse. Lo spazio 0 vede anche la memoria della scheda così com'è, a `base`.
    pub fn tables(&mut self, both: bool) -> Result<(), Error> {
        if self.model.early() {
            self.chart();
            return self.changed();
        }
        let r = self.roots;
        let scratch = self.real + r.at;
        // Queste traducono anche per le file spente, che non rispondono: vanno saltate prima di tutto il resto.
        if self.model.fam & (VGH | RMB) != 0 {
            let dark = self.dark();
            self.io.w32(0x2958, (0..8).map(|k| (dark >> k & 1) * 3 << (2 * k)).sum());
        }
        let old = self.model.old();
        for h in &self.model.at.hubs[..1 + both as usize] {
            let (vm, mc, late) = (h.vm, h.mc, h.late());
            for id in 0..2 {
                let [top, first, last] = h.space(id);
                self.pair(top, scratch + TOP | 1);
                self.pair(first, 0);
                self.pair(last, 0xf_ffff_ffff);
            }
            // Niente finestra AGP: comincia dopo dove finisce.
            for (at, v) in [(0x19, 0), (0x18, 0xff_ffff), (0x17, 0)] {
                self.io.w32(mc + at, v);
            }
            self.io.w32(mc + 0x1a, (self.base >> 18) as u32);
            // Questi processori si fermano se la finestra finisce dove finisce la memoria.
            let more = (self.model.fam & (RV2 | RN) != 0) as u32;
            self.io.w32(mc + 0x1b, ((self.base + self.size - 1) >> 18) as u32 + more);
            // Chi sbaglia indirizzo trova le pagine a perdere: prima delle RDNA tutte nella memoria della scheda.
            self.io.w32(mc + 1, (scratch >> 12) as u32);
            self.io.w32(mc + 2, (scratch >> 44) as u32);
            self.pair(late + 0xf, if old { scratch } else { r.blank } >> 12);
            self.set(late + 9, 0, 1 << 18);
            self.set(mc + 0x1c, 3 << 3 | 1 << 5 | 7 << 11, 1 | 3 << 3 | 1 << 6 | 3 << 11 | (old as u32) << 13);
            self.set(vm, 1 << 1 | 1 << 8 | 1 << 11 | 1 << 18 | 3 << 19 | 31 << 21, 1 | 1 << 19 | if old { 1 << 1 } else { 1 << 11 });
            self.set(vm + 1, 0, 3);
            self.io.w32(vm + 2, 0x8013_0009);
            self.io.w32(late + 0x18, 1);
            if h.fifth != 0 {
                self.io.w32(vm + h.fifth, 0x3fe0);
            }
            // Quattro livelli; ogni errore va sulla pagina a perdere e resta scritto.
            for id in 0..2 {
                self.io.w32(vm + 0x40 + id, 0x55_5407);
            }
            for (at, v) in [(0x12, 0xf_ffff_ffff), (0x14, 0), (0x16, 0)] {
                self.pair(late + at, v);
            }
            for k in 0..18 {
                self.pair(h.broom(k)[3], 0x1f_ffff_ffff);
            }
            self.forget(h)?;
        }
        Ok(())
    }

    /// Le voci delle tabelle sono cambiate: le nuove arrivano nella memoria della scheda, e chi calcola
    /// dimentica quelle vecchie.
    pub fn changed(&mut self) -> Result<(), Error> {
        self.land();
        if self.model.early() {
            // Qui nessuno dice quando ha finito.
            self.io.w32(0x51e, 3);
            self.io.r32(0x51f);
            return Ok(());
        }
        self.forget(&self.model.at.hubs[0])
    }

    fn forget(&mut self, h: &Hub) -> Result<(), Error> {
        let [turn, ask, answer, _] = h.broom(17);
        // Fuori dal calcolo prima si chiede il turno, che un Ryzen 3000 non dà.
        let line = h.vm != self.model.at.hubs[0].vm && self.model.fam != PCO;
        let mut ok = !line || self.until(100_000, |r| r.r32(turn) & 1 != 0);
        self.io.w32(ask, 3 | 31 << if self.model.old() { 18 } else { 19 });
        // La prima risposta può essere quella della volta prima: rileggere la fa cadere.
        self.io.r32(ask);
        ok &= self.until(100_000, |r| r.r32(answer) & 3 == 3);
        if line {
            self.io.w32(turn, 0);
        }
        if !ok {
            self.io.note(format_args!("le tabelle delle pagine non rispondono"));
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// Mette in moto il motore di calcolo, coi firmware già dentro, e conta le sue unità.
    pub fn engine(&mut self) -> Result<u32, Error> {
        let (m, keeper) = (self.model, self.model.at.keeper);
        if !m.old() && !self.until(1_000_000, |r| r.r32(0x21a0) == 0 && r.r32(0xee8d) >> 31 == 1) {
            self.io.note(format_args!("il motore di calcolo non è partito"));
            self.tell();
            return Err(Error::Lost);
        }
        if !m.early() {
            self.tables(false)?;
        }
        // Nelle schede RDNA 2 anche i sedici contatori, spenti.
        let idle = (0..16).filter(|_| m.fam & CARDS != 0).map(|k| (0, 0xd9c0 + k, 0xf0f0_01ff, 0));
        for (_, at, mask, v) in GOLDEN.into_iter().filter(|g| g.0 & m.fam != 0).chain(idle) {
            let old = if mask == !0 { 0 } else { self.io.r32(at) };
            self.io.w32(at, old & !mask | v);
        }
        // Il risparmio delle unità ferme, che per ora è spento: cinque registri ognuna.
        for k in (0..m.pairs).filter(|_| m.fam & (TPZ | TNG | GCN2) != 0) {
            let shared = if m.fam == TPZ && k % 4 == 0 { 0xf84_0f87 } else { 0x4_0007 };
            for (i, v) in (0..).zip([0x1_0000, 0x3_0002, shared, 0x6_0005, 0x9_0008]) {
                self.io.w32(0xf008 + 5 * k + i, v);
            }
        }
        self.set(0x2000, 0, 0xff);
        if m.first() {
            self.shares();
            self.slices();
        }
        // Indirizzi a 64 bit, letture a parole intere, niente ritentativi, le finestre speciali lontano dai nostri
        // indirizzi: nella prima GCN non si sceglie.
        for id in (0..16).filter(|_| !m.first()) {
            self.io.w32(m.at.select, id << 4);
            if m.early() {
                self.io.w32(0x230d, if m.bare() { 0x19c } else if id == 0 { 0x378 } else { 0x318 });
                self.io.w32(0x230a, if id == 0 { 0 } else { 0x2000 });
                // Una finestra che comincia dopo dove finisce.
                self.pair(0x230b, 1);
            } else {
                self.io.w32(0x230d, if m.old() { 1 << 12 } else { 3 << 14 });
                self.io.w32(0x230a, 0x2000_1000);
            }
        }
        if !m.first() {
            self.io.w32(m.at.select, 0);
        }
        if m.old() {
            // Chi bada al motore qui non parte da sé. Non deve spegnere niente per risparmiare.
            self.set(keeper, 1, 0);
            self.pause(50);
            if m.early() {
                for v in [1 << 2, 0] {
                    self.set(0x2008, 1 << 2, v);
                    self.pause(50);
                }
            } else {
                self.io.w32(0xec49, 0);
            }
            if m.bare() {
                self.pour(true);
            }
            if !m.first() {
                self.set(keeper + 0x71, 0, 0xf);
            }
            self.set(keeper, 0, 1);
            self.pause(50);
            if m.bare() {
                self.halt();
                self.pause(50);
                self.pour(false);
            }
        } else {
            self.set(keeper + 0x71, 0, 0xf);
            self.set(keeper + 0x80, 0, 3);
        }
        let (n, dark, mut pairs) = (m.pairs, self.dark(), 0);
        for row in (0..m.rows).filter(|k| dark >> k & 1 == 0) {
            self.io.w32(m.at.steer, 1 << 30 | if m.old() && !m.first() { row << 16 } else { row / 2 << 16 | row % 2 << 8 });
            let off = (self.io.r32(0x226f) | self.io.r32(0x2270)) >> 16 & ((1 << n) - 1);
            pairs += n - off.count_ones();
            // Qui le coppie di unità spente non rispondono a chi svuota le cache: non vanno aspettate.
            if m.fam & RDNA1 != 0 {
                let (mut shared, mut own) = (0, 0);
                for k in (0..n).filter(|k| off >> k & 1 == 1) {
                    shared |= 3 << (2 * k) | 1 << (2 * n + k);
                    own |= 3 << (2 * k) | 3 << (2 * (n + k));
                }
                self.set(0x27ea, (1 << (4 * n)) - 1, own);
                self.set(0x27eb, (1 << (3 * n)) - 1, shared);
            }
        }
        self.io.w32(m.at.steer, EVERYONE);
        // Nella prima GCN parte quando le code sono pronte.
        if !m.first() {
            self.io.w32(m.at.engine, 0);
            self.pause(50);
        }
        Ok(if m.old() { pairs } else { 2 * pairs })
    }

    /// Accende la coda, da capo. `copy` è la sua descrizione in RAM: la scheda la rilegge.
    pub fn queue(&mut self, q: &Queue, copy: &mut [u32]) {
        if self.model.first() {
            return self.queues(q);
        }
        let (at, m, bare) = (self.model.at.queue, self.model, self.model.bare());
        // Dove sta nella descrizione la copia dei registri della coda, e quanti sono.
        let (first, count) = if bare { (0x33, 0x23) } else { (0x80, 0x36) };
        copy.fill(0);
        copy[0] = 0xc031_0800;
        copy[0xb] = 1;
        for i in [23, 24, 26, 27] {
            copy[i] = !0;
        }
        copy[0x20] = if bare { 0 } else { 3 };
        self.io.w32(m.at.select, 1 << 2);
        // Il campanello avvisa, nessuno guarda in RAM da sé.
        self.set(0x3083, 1 << 31, 0);
        self.io.w32(at + 0xf, 0);
        // Due KB di eventi: prima della terza GCN sono di tutte le code dello stesso gruppo.
        if bare {
            self.pair(0x3241, q.events >> 8);
            self.io.w32(0x3243, 0);
            self.set(0x3244, 0x3f, 8);
        } else if m.fam & (TPZ | TNG) == 0 {
            self.pair(0x305c, if m.early() { 0x17 << 2 } else { 0x450 } << 32);
        }
        if m.early() {
            if !bare {
                (copy[126], copy[127]) = (q.units as u32, (q.units >> 32) as u32);
            }
            // Ciò che il driver non decide resta com'era.
            (0..count).for_each(|r| copy[first + r as usize] = self.io.r32(at + r));
        }
        let pairs = [(0, q.copy), (8, q.ring >> 8), (0xb, q.read), (0xd, q.write), (0x25, q.events >> 8)];
        // 1024 parole, del driver, coi suoi permessi; dalle RDNA anche senza un ordine fra i lanci.
        let how = 3 << 30 | 9 << 8 | 9 | (!m.old() as u32) << 28;
        // Registro, bit che decide il driver, valore: uguali per tutte, poi quelli della sua generazione.
        let words = [
            (0x22, 0xf, 1 << 8), // la descrizione si legge dallo spazio 0
            (0x11, 3 << 28 | 0x3f3f, how),
            (0x15, 0, 3 << 20),
            (7, !0, 0x111),
            (0xa, !0, 0),
            (LEAVE, !0, 0),
            (3, !0, 0),
            (0xf, !0, BELL << 2 | 1 << 30),
        ];
        let own: &[_] = match m.gen {
            _ if bare => &[(0x10, !0, 0), (0x11, 1 << 26, 0)],
            Gen::Gcn3 => &[(0x10, !0, 0), (0x27, 0x3f, 8), (0x15, 0, 3 << 27), (0x16, 3 << 27, 3 << 27), (0x2d, 3 << 1, 3 << 1), (4, 0x3ff << 8, 0x53 << 8)],
            _ => &[(0x36, !0, 0), (0x37, !0, 0), (0x27, !0, 8), (0x11, 0, 0x30_8000), (4, !0, 0xbe0_5301)],
        };
        let pairs = pairs.into_iter().filter(|p| p.0 < count).flat_map(|(r, v)| [(r, !0, v as u32), (r + 1, !0, (v >> 32) as u32)]);
        for (r, ours, v) in pairs.chain(words).chain(own.iter().copied()).chain([(ACTIVE, !0, 1)]) {
            let c = &mut copy[first + r as usize];
            *c = *c & !ours | v;
            self.io.w32(at + r, *c);
        }
        self.set(0x30b8, 0, 1 << 1);
        self.io.w32(m.at.select, 0);
    }

    /// Ferma la coda e butta via i lanci in corso.
    pub fn cut(&mut self) -> bool {
        if self.model.first() {
            return self.restart().is_ok();
        }
        let (at, mut ok) = (self.model.at, true);
        self.io.w32(at.select, 1 << 2);
        if self.io.r32(at.queue + ACTIVE) & 1 != 0 {
            if at.turns != 0 {
                self.set(at.turns, 0xff << 8, 0);
            }
            self.io.w32(at.queue + LEAVE, 2);
            ok = self.until(1_000_000, |r| r.r32(at.queue + ACTIVE) & 1 == 0);
        }
        self.io.w32(at.select, 0);
        ok
    }

    pub fn halt(&mut self) {
        self.io.w32(self.model.at.engine, self.model.at.still);
    }

    /// Scrive nel registro di avvio in che stato è rimasta.
    pub fn tell(&mut self) {
        if self.model.first() {
            return self.show(first::WATCH);
        }
        let (Places { select, queue: q, keeper, .. }, early) = (self.model.at, self.model.early());
        let keeper = if self.model.old() { keeper + 0x40 } else { 0xee8d };
        let [gc, mm] = self.model.at.hubs.map(|h| h.late() + 0xc);
        // Prima delle Vega l'indirizzo sta in una parola, contato a pagine; poi c'è chi l'ha chiesto.
        let [fault, lo, hi, mm] = if early { [0x537, 0x53f, 0x539, 0x536] } else { [gc, gc + 1, gc + 2, mm] };
        self.io.w32(*select, 1 << 2);
        self.show([
            [("GRBM", 0x2004), ("CP", 0x21a0), ("CPC", 0x2084), ("CPC_BUSY", 0x2085)],
            [("CPC_STALL", 0x2086), ("HEADER", 0x208e), ("RLC", keeper), ("ACTIVE", q + ACTIVE)],
            [("RPTR", q + 0xa), ("WPTR", q + if early { 0x10 } else { 0x36 }), ("IB_RPTR", q + 0x14), ("ERROR", q + if self.model.bare() { 0x20 } else { 0x33 })],
            [("FAULT", fault), ("FAULT_LO", lo), ("FAULT_HI", hi), ("MM_FAULT", mm)],
        ]);
        self.io.w32(*select, 0);
    }

    fn show(&self, watch: Watch) {
        for w in watch {
            let v = |i: usize| (w[i].0, self.io.r32(w[i].1));
            let ((a, x), (b, y), (c, z), (d, t)) = (v(0), v(1), v(2), v(3));
            self.io.note(format_args!("{a} {x:#x}, {b} {y:#x}, {c} {z:#x}, {d} {t:#x}"));
        }
    }
}

/// Il campanello della coda, contato a parole dall'inizio del BAR 2.
pub const BELL: u32 = 6;
