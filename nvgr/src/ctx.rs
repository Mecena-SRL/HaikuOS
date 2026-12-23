//! Contesto di GR (`ctxgf100.c` con le funzioni di `gm200_grctx`, `gp102_grctx`, `gp104_grctx` e
//! `gp107_grctx`): i registri scritti mentre FECS tiene legato il canale, prima del salvataggio
//! del contesto d'oro.

use crate::init::Bar;
use crate::topo::{gpc_unit, Topo};

/// Buffer globali di GR: misure uguali per ogni chip e indirizzi virtuali nel canale.
pub const BUNDLE_SIZE: u32 = 0x3000;
pub const PAGEPOOL_SIZE: u32 = 0x2_0000;

pub struct Bufs {
    pub pagepool: u64,
    pub bundle: u64,
    pub attrib: u64,
}

/// `alpha_nr_max`.
fn alpha_max(t: &Topo) -> u32 {
    t.chip.alpha / 2 * 3
}

/// `gp102_grctx_generate_attrib_cb_size`; per il Maxwell `gf100_grctx_generate_attrib_cb_size`.
pub fn attrib_cb_size(t: &Topo) -> u32 {
    let tpcs = if t.chip.maxwell { t.tpc_total } else { t.gpc_nr * t.chip.ppc * t.ppc_tpc_max as usize };
    ((alpha_max(t) * t.tpc_total as u32 + t.chip.gfxp * tpcs as u32) * 0x20).next_multiple_of(128)
}

const fn ppc_unit(g: usize, p: usize, r: u32) -> u32 {
    0x50_3000 + g as u32 * 0x8000 + p as u32 * 0x200 + r
}

/// Registri dei buffer globali (`gp100` pagepool, `gm107` bundle, `gp100` attrib_cb, `gp102`
/// attrib; per il Maxwell tutti `gm107`): scritti subito per il contesto d'oro, poi nella lista
/// mmio di ogni canale.
pub fn patch(t: &Topo, b: &Bufs, mut w: impl FnMut(u32, u32)) {
    let (pp, bu, at) = (b.pagepool, b.bundle, b.attrib);
    let state = 0x180.min(BUNDLE_SIZE / 0x20);
    let (c, old, max) = (&t.chip, t.chip.maxwell, alpha_max(t));
    for (a, v) in [(0x40_800c, (pp >> 8) as u32), (0x40_8010, if old { 1 << 31 } else { 0x8007_d800 }), (0x41_9004, (pp >> 8) as u32), (0x41_9008, 0)] {
        w(a, v);
    }
    if old {
        w(0x40_64cc, 1 << 31);
        w(0x41_8e30, 1 << 31);
    }
    for (a, v) in [
        (0x40_8004, (bu >> 8) as u32),
        (0x40_8008, 0x8000_0000 | BUNDLE_SIZE >> 8),
        (0x41_8e24, (bu >> 8) as u32),
        (0x41_8e28, 0x8000_0000 | BUNDLE_SIZE >> 8),
        (0x40_64c8, state << 16 | c.token),
        (0x41_8810, 0x8000_0000 | (at >> 12) as u32),
        (0x41_9848, 0x1000_0000 | (at >> 12) as u32),
        (0x41_9c2c, 0x1000_0000 | (at >> 12) as u32),
    ] {
        w(a, v);
    }
    if old {
        w(0x40_5830, c.attrib << 16 | c.alpha);
    } else {
        for (a, v) in [(0x41_9b00, (at >> 12) as u32), (0x41_9b04, 0x8000_0000 | attrib_cb_size(t) >> 7), (0x40_5830, c.attrib), (0x40_585c, c.alpha)] {
            w(a, v);
        }
    }
    w(0x40_64c4, (c.alpha / 4) << 16 | 0xffff);
    // Nel Maxwell gli attributi vengono prima degli alfa, e ogni PPC ne ha per i TPC che possiede.
    let (mut ao, mut bo, mut n) = if old { (c.gfxp * t.tpc_total as u32, 0, 0u32) } else { (0, max * t.tpc_total as u32, 0) };
    for g in 0..t.gpc_nr {
        for p in 0..c.ppc {
            let u = 0x41_8ea0 + n * 4;
            n += 1;
            if t.ppc_mask[g] & 1 << p == 0 {
                continue;
            }
            let (o, nr) = (ppc_unit(g, p, 0), t.ppc_tpc_nr[g][p] as u32);
            let own = if old { nr } else { t.ppc_tpc_max as u32 };
            let (bs, gs) = (c.attrib * own, c.gfxp * own);
            w(o + 0xc0, if old { bs } else { gs });
            if !old {
                w(gpc_unit(g, 0xc44 + p as u32 * 4), bs);
            }
            w(o + 0xf4, bo);
            if !old {
                w(o + 0xf0, bs);
            }
            w(o + 0xe4, c.alpha * nr);
            w(o + 0xf8, ao);
            w(u, if old { (bs / 3) << 16 | bs } else { bs });
            bo += gs;
            ao += max * nr;
        }
    }
    if !old {
        w(0x41_81e4, 0x100);
        w(0x41_befc, 0x100);
    }
}

/// `gf100_grctx_generate_main`: lista `sw_ctx`, buffer globali, registri
/// sconosciuti di `gk104`, floorsweep, bundle (`sw_bundle_init`, comandi interni con attesa sui
/// GO_IDLE) e metodi delle classi (`sw_method_init`, coppie (metodo << 16 | classe, dato)).
pub fn main<B: Bar>(
    b: &mut B,
    t: &Topo,
    bufs: &Bufs,
    ctx: impl Iterator<Item = (u32, u32)>,
    bundle: impl Iterator<Item = (u32, u32)>,
    method: impl Iterator<Item = (u32, u32)>,
) -> Result<(), &'static str> {
    for (a, v) in ctx {
        b.wr(a, v);
    }
    idle(b)?;
    let timeout = b.rd(0x40_4154);
    b.wr(0x40_4154, 0);
    patch(t, bufs, |a, v| b.wr(a, v));
    for (a, m) in [(0x41_8c6c, 1), (0x41_980c, 0x10), (0x41_be08, 4), (0x40_64c0, 0x8000_0000), (0x40_5800, 0x0800_0000), (0x41_9c00, 8)] {
        b.mask(a, m, m);
    }
    floorsweep(b, t);
    idle(b)?;
    icmd(b, bundle)?;
    icmd(b, core::iter::empty())?; // `sw_veid_bundle_init` assente: solo apri e chiudi
    b.wr(0x40_4154, timeout);
    let mut last = None;
    for (a, v) in method {
        if last != Some(v) {
            b.wr(0x40_448c, v);
            last = Some(v);
        }
        b.wr(0x40_4488, 0x8000_0000 | a);
    }
    if t.chip.maxwell {
        b.wr(0x41_8e94, 0xc423_0000); // `gm200_grctx_generate_r418e94`
        b.wr(0x41_8e4c, 0x7000_0000);
    }
    b.mask(0x41_9a3c, 0x14, 0); // `gm200_grctx_generate_r419a3c`
    if t.chip.last {
        b.mask(0x40_8840, 3, 0);
    }
    idle(b)
}

fn idle<B: Bar>(b: &mut B) -> Result<(), &'static str> {
    if b.wait_idle() { Ok(()) } else { Err("GR occupato durante il contesto") }
}

/// `gf100_gr_icmd`: dato in `0x400204` quando cambia, indirizzo in `0x400200`, attesa che il
/// comando sia preso (`0x400700` bit 2); dopo un GO_IDLE (`0xe100`) GR deve fermarsi.
fn icmd<B: Bar>(b: &mut B, list: impl Iterator<Item = (u32, u32)>) -> Result<(), &'static str> {
    b.wr(0x40_0208, 0x8000_0000);
    let mut last = None;
    for (a, v) in list {
        if last != Some(v) {
            b.wr(0x40_0204, v);
            last = Some(v);
        }
        b.wr(0x40_0200, a);
        if a & 0xffff == 0xe100 {
            idle(b)?;
        }
        b.poll(0x40_0700, |s| s & 4 == 0).ok_or("GR non prende i bundle")?;
    }
    b.wr(0x40_0208, 0);
    Ok(())
}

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
        for p in 0..t.chip.ppc {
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
    // `gm200_grctx_generate_tpc_mask`.
    let mask = t.tpc_nr[..t.gpc_nr].iter().enumerate().fold(0u32, |m, (g, &n)| m | ((1u32 << n) - 1) << (g * t.chip.tpc));
    b.wr(0x40_41c4, mask);
    // `gp100_grctx_generate_smid_config`; quella di `gm200` scrive solo i GPC che ci sono.
    let (mut dist, mut gpcs) = ([0u32; 12], [0u32; 16]);
    for (sm, &(g, tpc)) in t.sm[..t.sm_nr].iter().enumerate() {
        let (g, tpc) = (g as u32, tpc as u32);
        dist[sm / 4] |= (g << 4 | tpc) << (sm % 4 * 8);
        gpcs[(g + t.chip.gpc as u32 * (tpc / 4)) as usize] |= (sm as u32) << (tpc % 4 * 8);
    }
    for (i, &v) in dist[..t.tpc_total.div_ceil(4)].iter().enumerate() {
        b.wr(0x40_5b60 + i as u32 * 4, v);
    }
    for (i, &v) in gpcs[..if t.chip.maxwell { t.gpc_nr } else { 16 }].iter().enumerate() {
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

/// Metodo FECS con risposta in `0x409800`: `clear` azzerato, poi `ok` o `err` (`gf100_gr_fecs_*`).
fn fecs<B: Bar>(b: &mut B, m: u32, inst: u32, clear: u32) -> Result<(), &'static str> {
    b.mask(0x40_9800, clear, 0);
    b.wr(0x40_9500, inst);
    b.wr(0x40_9504, m);
    let ok = clear & clear.wrapping_neg(); // bit basso: fatto; quello sopra: errore
    let s = match m {
        3 => b.poll(0x40_9800, |s| s & 0x30 != 0),
        _ => b.poll(0x40_9800, |s| s & 3 != 0),
    };
    match s {
        Some(s) if s & ok != 0 && s & (clear & !ok) == 0 => Ok(()),
        Some(_) => Err("FECS ha rifiutato il comando"),
        None => Err("FECS non risponde"),
    }
}

/// `gf100_gr_fecs_bind_pointer`: FECS lega il blocco d'istanza (`inst` = 0x80000000 | ind >> 12).
pub fn bind<B: Bar>(b: &mut B, inst: u32) -> Result<(), &'static str> {
    fecs(b, 3, inst, 0x30)
}

/// `gf100_gr_fecs_wfi_golden_save`, poi il canale non è più quello corrente (`0x409b00`).
pub fn save<B: Bar>(b: &mut B, inst: u32) -> Result<(), &'static str> {
    fecs(b, 9, inst, 3)?;
    b.mask(0x40_9b00, 0x8000_0000, 0);
    Ok(())
}
