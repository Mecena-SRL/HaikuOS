//! Contesto di GR (`ctxgf100.c` con le funzioni `gp104_grctx`): parti che dipendono solo dalla
//! topologia, scritte prima del salvataggio del contesto d'oro.

use crate::init::Bar;
use crate::topo::{gpc_unit, Topo, GPC, PPC};

const fn tpc_unit(g: usize, t: usize, r: u32) -> u32 {
    0x50_4000 + g as u32 * 0x8000 + t as u32 * 0x800 + r
}

/// `gf100_grctx_generate_floorsweep`: numeri degli SM, TPC per GPC, mappa dei ROP, tabella dei
/// TPC saltati, maschere e configurazione degli SM.
pub fn floorsweep<B: Bar>(b: &mut B, t: &Topo) {
    for (sm, &(g, tpc)) in t.sm[..t.sm_nr].iter().enumerate() {
        let (g, tpc, sm) = (g as usize, tpc as usize, sm as u32);
        b.wr(tpc_unit(g, tpc, 0x698), sm); // `gm107_grctx_generate_sm_id`
        b.wr(gpc_unit(g, 0x0c10 + tpc as u32 * 4), sm);
        b.wr(tpc_unit(g, tpc, 0x088), sm);
    }
    // `gf100_gr_init_num_tpc_per_gpc`: prima DS, poi PD.
    let mut per = [0u32; 4];
    for (g, &n) in t.tpc_nr[..t.gpc_nr].iter().enumerate() {
        per[g / 8] |= (n as u32) << (g % 8 * 4);
    }
    for base in [0x40_5870, 0x40_6028] {
        for (i, &v) in per.iter().enumerate() {
            b.wr(base + i as u32 * 4, v);
        }
    }
    rop_mapping(b, t);
    // `gm200_grctx_generate_dist_skip_table`: TPC oltre il minimo di ogni PPC.
    let mut skip = [0u8; 32];
    for g in 0..t.gpc_nr {
        for p in 0..PPC {
            let mut m = t.ppc_tpc_mask[g][p];
            for _ in t.ppc_tpc_min..t.ppc_tpc_nr[g][p] {
                m &= m.wrapping_sub(1);
            }
            skip[g] |= m ^ t.ppc_tpc_mask[g][p];
        }
    }
    for (i, w) in skip.chunks(4).enumerate() {
        b.wr(0x40_64d0 + i as u32 * 4, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    }
    b.wr(0x40_6500, 0);
    b.wr(0x40_5b00, (t.tpc_total as u32) << 8 | t.gpc_nr as u32);
    // `gm200_grctx_generate_tpc_mask` (5 TPC per GPC in `gp104_gr`).
    let mask = t.tpc_nr[..t.gpc_nr].iter().enumerate().fold(0u32, |m, (g, &n)| m | ((1u32 << n) - 1) << (g * 5));
    b.wr(0x40_41c4, mask);
    // `gp100_grctx_generate_smid_config`.
    let (mut dist, mut gpcs) = ([0u32; 12], [0u32; 16]);
    for (sm, &(g, tpc)) in t.sm[..t.sm_nr].iter().enumerate() {
        let (g, tpc) = (g as u32, tpc as u32);
        dist[sm / 4] |= (g << 4 | tpc) << (sm % 4 * 8);
        gpcs[(g + GPC as u32 * (tpc / 4)) as usize] |= (sm as u32) << (tpc % 4 * 8);
    }
    for (i, &v) in dist[..t.tpc_total.div_ceil(4)].iter().enumerate() {
        b.wr(0x40_5b60 + i as u32 * 4, v);
    }
    for (i, &v) in gpcs.iter().enumerate() {
        b.wr(0x40_5ba0 + i as u32 * 4, v);
    }
}

/// `gf117_grctx_generate_rop_mapping`: i primi 32 tile in gruppi di 6 da 5 bit, più le costanti
/// per dividere per il numero di TPC.
fn rop_mapping<B: Bar>(b: &mut B, t: &Topo) {
    let mut data = [0u32; 6];
    for i in 0..32 {
        data[i / 6] |= (t.tile[i] as u32 & 7) << (i % 6 * 5);
    }
    let (mut ntpcv, mut shift) = (t.tpc_total as u8, 0u32);
    // Da 32 a 47 TPC il C di nouveau non finisce: un Pascal ne ha al massimo 30.
    while ntpcv & 0x10 == 0 && shift < 8 {
        ntpcv <<= 1;
        shift += 1;
    }
    let n = (ntpcv as u32).max(1);
    let d0 = n << 16 | shift << 21 | (32 % n) << 24;
    let d1 = (1..7).fold(0, |d, i| d | ((1u32 << (i + 5)) % n) << ((i - 1) * 5));
    let head = (t.tpc_total as u32) << 8 | t.row_offset as u32;
    b.wr(0x41_8bb8, head);
    for (i, &v) in data.iter().enumerate() {
        b.wr(0x41_8b08 + i as u32 * 4, v);
    }
    b.wr(0x41_bfd0, head | d0);
    b.wr(0x41_bfe4, d1);
    for (i, &v) in data.iter().enumerate() {
        b.wr(0x41_bf00 + i as u32 * 4, v);
    }
    b.wr(0x40_78bc, head);
    for (i, &v) in data.iter().enumerate() {
        b.wr(0x40_780c + i as u32 * 4, v);
    }
}
