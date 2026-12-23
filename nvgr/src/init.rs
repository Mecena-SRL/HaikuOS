//! Registri iniziali di GR (`gf100_gr_init` con le funzioni di `gm200_gr`, `gp102_gr`, `gp104_gr` e
//! `gp107_gr`, che cambiano solo in ciò che dice `Chip`): MMU dei GPC, lista `sw_nonctx`, zcull,
//! LTC e FBP attivi, maschera PES, eccezioni di FECS, GPC, TPC, PPC e ROP; poi avvio di FECS e
//! GPCCS già caricati e verificati dalla scheda (`gf100_gr_init_ctxctl_ext`). ZBC (tabelle di cancellazione rapida
//! per il 3D) è saltato: il calcolo non lo usa.

use crate::topo::{gpc_unit, Topo};

/// Accesso a BAR0 della scheda.
pub trait Bar {
    fn rd(&mut self, a: u32) -> u32;
    fn wr(&mut self, a: u32, v: u32);
    /// GR fermo entro 2 s (`gf100_gr_wait_idle`); il kernel ripete `idle` col suo orologio.
    fn wait_idle(&mut self) -> bool;
    /// Rilegge `a` per al massimo 2 s finché `ok` è vero; `None` allo scadere.
    fn poll(&mut self, a: u32, ok: fn(u32) -> bool) -> Option<u32>;
    fn mask(&mut self, a: u32, m: u32, v: u32) {
        let o = self.rd(a);
        self.wr(a, o & !m | v);
    }
}

/// Un controllo di `gf100_gr_wait_idle`: GR spento nel PMC, oppure né occupato né in cambio di
/// contesto (stato del motore 0 in `0x002640`).
pub fn idle<B: Bar>(b: &mut B) -> bool {
    b.rd(0x40_0700);
    let enabled = b.rd(0x200) & 0x1000 != 0;
    let chsw = b.rd(0x2640) & 0x8000_8000 == 0x8000_8000;
    let busy = b.rd(0x40_060c) & 1 != 0;
    !enabled || (!busy && !chsw)
}

const fn gpc_bcast(r: u32) -> u32 {
    0x41_8000 + r
}
const fn tpc_unit(g: usize, t: usize, r: u32) -> u32 {
    0x50_4000 + g as u32 * 0x8000 + t as u32 * 0x800 + r
}
const fn ppc_unit(g: usize, p: usize, r: u32) -> u32 {
    0x50_3000 + g as u32 * 0x8000 + p as u32 * 0x200 + r
}
const fn rop_unit(u: usize, r: u32) -> u32 {
    0x41_0000 + u as u32 * 0x400 + r
}

const ESR: u32 = 0xc000_0000;

/// `gf100_gr_init` fino alle eccezioni dei ROP comprese; `nonctx` = lista `sw_nonctx`.
pub fn gr<B: Bar>(b: &mut B, t: &Topo, nonctx: impl Iterator<Item = (u32, u32)>) -> Result<(), &'static str> {
    b.mask(0x40_0500, 0x0001_0001, 0);
    // `gm200_gr_init_gpc_mmu`: la MMU dei GPC copia quella del framebuffer.
    let v = b.rd(0x10_0c80) & 0xf000_1fff;
    b.wr(0x41_8880, v);
    b.wr(0x41_8890, 0);
    b.wr(0x41_8894, 0);
    for (to, from) in [(0x41_88b4, 0x10_0cc8), (0x41_88b8, 0x10_0ccc), (0x41_88b0, 0x10_0cc4)] {
        let v = b.rd(from);
        b.wr(to, v);
    }
    for (a, v) in nonctx {
        b.wr(a, v);
    }
    if !b.wait_idle() {
        return Err("GR occupato dopo sw_nonctx");
    }
    b.wr(gpc_unit(0, 0x3018), 1); // `gk104_gr_init_vsc_stream_master`
    zcull(b, t);
    // `gm200_gr_init_num_active_ltcs`, `gp100_gr_init_rop_active_fbps`.
    for (to, from) in [(gpc_bcast(0x08ac), 0x10_0800), (gpc_bcast(0x033c), 0x10_0804)] {
        let v = b.rd(from);
        b.wr(to, v);
    }
    let fbps = b.rd(0x12_006c) & 0xf;
    b.mask(0x40_8850, 0xf, fbps);
    b.mask(0x40_8958, 0xf, fbps);
    let old = t.chip.maxwell;
    if !old {
        // `gp102_gr_init_swdx_pes_mask`.
        let mut pes = 0;
        for g in 0..t.gpc_nr {
            pes |= (b.rd(gpc_unit(g, 0x0c50)) & 0xf) << (4 * g);
        }
        b.wr(0x41_81d0, pes);
    }
    let fecs = if old { 0x000e_0000 } else { 0x000e_0002 };
    for (a, v) in [(0x40_0500, 0x0001_0001), (0x40_0100, !0), (0x40_013c, !0), (0x40_0124, 2), (0x40_9c24, fecs), (0x40_5848, ESR)] {
        b.wr(a, v);
    }
    b.mask(0x40_584c, 1, 1);
    for a in [0x40_4000, 0x40_4600, 0x40_8030, 0x40_6018, 0x40_4490] {
        b.wr(a, ESR);
    }
    b.wr(0x40_7020, 0x4000_0000); // `gk104_gr_init_sked_hww_esr`
    b.wr(0x40_5840, ESR);
    b.wr(0x40_5844, 0x00ff_ffff);
    // `gf100_gr_init_419cc0`.
    b.mask(0x41_9cc0, 8, 8);
    for g in 0..t.gpc_nr {
        for tpc in 0..t.tpc_nr[g] as usize {
            b.wr(tpc_unit(g, tpc, 0x48c), ESR);
        }
    }
    // `gk104_gr_init_ppc_exceptions`.
    for g in 0..t.gpc_nr {
        for p in 0..t.chip.ppc {
            if t.ppc_mask[g] & 1 << p != 0 {
                b.wr(ppc_unit(g, p, 0x038), ESR);
            }
        }
    }
    for g in 0..t.gpc_nr {
        for r in [0x0420, 0x0900, 0x1028, 0x0824] {
            b.wr(gpc_unit(g, r), ESR);
        }
        for tpc in 0..t.tpc_nr[g] as usize {
            for (r, v) in [(0x508, !0), (0x50c, !0), (0x224, ESR), (0x084, ESR), (0x430, ESR), (0x644, 0x00df_fffe), (0x64c, if old { 5 } else { 0x105 })] {
                b.wr(tpc_unit(g, tpc, r), v);
            }
        }
        b.wr(gpc_unit(g, 0x2c90), !0);
        b.wr(gpc_unit(g, 0x2c94), !0);
    }
    for u in 0..t.rop_nr as usize {
        for (r, v) in [(0x144, 0x4000_0000), (0x070, 0x4000_0000), (0x204, !0), (0x208, !0)] {
            b.wr(rop_unit(u, r), v);
        }
    }
    for a in [0x40_0108, 0x40_0138, 0x40_0118, 0x40_0130, 0x40_011c, 0x40_0134] {
        b.wr(a, !0);
    }
    if old {
        b.wr(0x40_0054, 0x2c35_0f63); // `gm107_gr_init_400054`
    }
    Ok(())
}

/// `gf117_gr_init_zcull`: banchi dei tile, righe e la costante 0x800000 / TPC.
fn zcull<B: Bar>(b: &mut B, t: &Topo) {
    let magic = 0x80_0000u32.div_ceil(t.tpc_total as u32);
    let mut bank = [0u32; crate::topo::GPC];
    let tiles = if t.chip.maxwell { t.tpc_total.next_multiple_of(32) } else { t.chip.gpc * t.chip.tpc };
    for i in (0..tiles).step_by(8) {
        let mut data = 0;
        for j in (0..8).take_while(|j| i + j < t.tpc_total) {
            let g = t.tile[i + j] as usize;
            data |= bank[g] << (4 * j);
            bank[g] += 1;
        }
        b.wr(gpc_bcast(0x0980 + (i / 8) as u32 * 4), data);
    }
    for g in 0..t.gpc_nr {
        b.wr(gpc_unit(g, 0x0914), (t.row_offset as u32) << 8 | t.tpc_nr[g] as u32);
        b.wr(gpc_unit(g, 0x0910), 0x0004_0000 | t.tpc_total as u32);
        b.wr(gpc_unit(g, 0x0918), magic);
    }
    b.wr(gpc_bcast(0x3fd4), magic);
}

/// Misure chieste a FECS, in byte: contesto, zcull, contatori.
#[derive(Debug, PartialEq, Eq)]
pub struct Sizes {
    pub image: u32,
    pub zcull: u32,
    pub pm: u32,
}

const FECS: u32 = 0x40_9000;
const GPCCS: u32 = 0x41_a000;

/// Metodo a FECS: `0x409800` azzerato, dato in `0x409500`, metodo in `0x409504`.
fn method<B: Bar>(b: &mut B, m: u32, data: u32) {
    for (a, v) in [(FECS + 0x800, 0), (FECS + 0x500, data), (FECS + 0x504, m)] {
        b.wr(a, v);
    }
}

/// Avvia GPCCS e FECS (`nvkm_falcon_v1_start`), aspetta FECS pronto, mette il watchdog al
/// massimo e chiede le misure (metodi 0x10, 0x16, 0x25). Il PMC di GP10x non ha `unk260`.
pub fn ctxctl<B: Bar>(b: &mut B) -> Result<Sizes, &'static str> {
    for a in [FECS + 0x800, GPCCS + 0x10c, FECS + 0x10c] {
        b.wr(a, 0);
    }
    for f in [GPCCS, FECS] {
        let alias = b.rd(f + 0x100) & 0x40 != 0;
        b.wr(f + if alias { 0x130 } else { 0x100 }, 2);
    }
    b.poll(FECS + 0x800, |v| v & 1 != 0).ok_or("FECS non parte")?;
    method(b, 0x21, 0x7fff_ffff);
    let mut size = |m| {
        method(b, m, 0);
        b.poll(FECS + 0x800, |v| v != 0).ok_or("FECS non risponde alle misure")
    };
    Ok(Sizes { image: size(0x10)?, zcull: size(0x16)?, pm: size(0x25)? })
}
