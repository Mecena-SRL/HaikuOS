//! Topologia di GR (`gf100_gr_oneinit` di nouveau): GPC, TPC, PPC, ROP; mappa dei tile dello
//! schermo (`gm200_gr_oneinit_tiles`) e numerazione degli SM (`gf100_gr_oneinit_sm_id`, dalle
//! Turing `gv100_gr_oneinit_sm_id`).

/// GPC, TPC per GPC e PPC per GPC al massimo, dal Maxwell 2 alle Ampere.
pub const GPC: usize = 7;
pub const TPC: usize = 8;
pub const PPC: usize = 3;
const TILES: usize = GPC * TPC;

/// Le generazioni, dalla più vecchia.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gen {
    /// La seconda: GTX 900.
    Maxwell,
    Pascal,
    Turing,
    Ampere,
}

/// Ciò che cambia da un chip all'altro: le misure di `gm200`, `gp10x`, `tu102` e `ga102`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    /// GPC, TPC per GPC e PPC per GPC previsti.
    pub(crate) gpc: usize,
    pub(crate) tpc: usize,
    pub(crate) ppc: usize,
    /// `bundle_token_limit`, `alpha_nr` (il massimo è una volta e mezza), `attrib_nr`, e `gfxp_nr`
    /// (nel Maxwell `attrib_nr_max`).
    pub(crate) token: u32,
    pub(crate) alpha: u32,
    pub(crate) attrib: u32,
    pub(crate) gfxp: u32,
    /// Vuole anche `gp102_grctx_generate_r408840`.
    pub(crate) last: bool,
    pub gen: Gen,
}

/// GTX 900 (GM200, GM204 e GM206).
pub const GM200: Chip = Chip { gpc: 6, tpc: 4, ppc: 2, token: 0x780, alpha: 0x1000, attrib: 0x400, gfxp: 0x600, last: false, gen: Gen::Maxwell };
/// GTX 1080 Ti; GTX 1060, 1070 e 1080 (GP106 e GP104); GTX 1050 e GT 1030 (GP107 e GP108).
pub const GP102: Chip = Chip { last: true, ..GP104 };
pub const GP104: Chip = Chip { gpc: 6, tpc: 5, ppc: 3, token: 0x900, alpha: 0x800, attrib: 0x320, gfxp: 0xba8, last: false, gen: Gen::Pascal };
pub const GP107: Chip = Chip { gpc: 2, tpc: 3, ppc: 1, token: 0x300, attrib: 0x540, gfxp: 0xe94, ..GP104 };
/// GTX 16, RTX 20 e i Titan e Quadro della stessa famiglia: per nouveau le misure sono uguali per ogni chip.
pub const TU102: Chip = Chip { gpc: 6, tpc: 6, ppc: 3, token: 0xa80, alpha: 0x800, attrib: 0x700, gfxp: 0xfa8, last: false, gen: Gen::Turing };
/// RTX 30, anche qui uguale per ogni chip.
pub const GA102: Chip = Chip { gpc: 7, tpc: 6, ppc: 3, token: 0x1140, alpha: 0x800, attrib: 0x4a1, gfxp: 0xd28, last: false, gen: Gen::Ampere };

/// Registro `r` del GPC `g` (`GPC_UNIT`).
pub const fn gpc_unit(g: usize, r: u32) -> u32 {
    0x50_0000 + g as u32 * 0x8000 + r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Topo {
    pub chip: Chip,
    pub rop_nr: u8,
    pub gpc_nr: usize,
    pub tpc_nr: [u8; GPC],
    pub tpc_max: u8,
    pub tpc_total: usize,
    pub ppc_nr: [u8; GPC],
    pub ppc_mask: [u8; GPC],
    pub ppc_tpc_mask: [[u8; PPC]; GPC],
    pub ppc_tpc_nr: [[u8; PPC]; GPC],
    pub ppc_tpc_min: u8,
    pub ppc_tpc_max: u8,
    pub ppc_total: usize,
    /// Tile dello schermo → GPC, e passo fra le righe.
    pub tile: [u8; TILES],
    pub row_offset: u8,
    /// SM in ordine: (GPC, TPC).
    pub sm: [(u8, u8); TILES],
    pub sm_nr: usize,
}

impl Topo {
    /// Legge la topologia con `rd` (lettura di un registro BAR0). `None` se ha più GPC di quel
    /// `chip`, o più TPC di `TPC` per GPC, o (dalle Turing) un TPC senza PPC.
    pub fn read(chip: Chip, mut rd: impl FnMut(u32) -> u32) -> Option<Topo> {
        let gpc_nr = (rd(0x40_9604) & 0x1f) as usize;
        if !(1..=chip.gpc).contains(&gpc_nr) {
            return None;
        }
        let mut t = Topo {
            chip,
            rop_nr: rd(0x12_006c) as u8,
            gpc_nr,
            tpc_nr: [0; GPC],
            tpc_max: 0,
            tpc_total: 0,
            ppc_nr: [0; GPC],
            ppc_mask: [0; GPC],
            ppc_tpc_mask: [[0; PPC]; GPC],
            ppc_tpc_nr: [[0; PPC]; GPC],
            ppc_tpc_min: 0,
            ppc_tpc_max: 0,
            ppc_total: 0,
            tile: [0xff; TILES],
            row_offset: 0,
            sm: [(0, 0); TILES],
            sm_nr: 0,
        };
        for g in 0..gpc_nr {
            let n = rd(gpc_unit(g, 0x2608)) as u8;
            if !(1..=TPC as u8).contains(&n) {
                return None;
            }
            t.tpc_nr[g] = n;
            t.tpc_max = t.tpc_max.max(n);
            t.tpc_total += n as usize;
            for p in 0..chip.ppc {
                let m = rd(gpc_unit(g, 0x0c30 + 4 * p as u32)) as u8;
                if m == 0 {
                    continue;
                }
                let c = m.count_ones() as u8;
                (t.ppc_tpc_mask[g][p], t.ppc_tpc_nr[g][p]) = (m, c);
                t.ppc_nr[g] += 1;
                t.ppc_mask[g] |= 1 << p;
                if t.ppc_tpc_min == 0 || t.ppc_tpc_min > c {
                    t.ppc_tpc_min = c;
                }
                t.ppc_tpc_max = t.ppc_tpc_max.max(c);
            }
            t.ppc_total += t.ppc_nr[g] as usize;
            if chip.gen >= Gen::Turing && t.ppc_tpc_mask[g].iter().fold(0, |a, m| a | m) as u32 != (1 << n) - 1 {
                return None;
            }
        }
        t.tiles();
        if chip.gen >= Gen::Turing {
            t.balance();
            return Some(t);
        }
        // SM: prima il TPC 0 di ogni GPC, poi il TPC 1, e così via.
        for tpc in 0..t.tpc_max {
            for g in 0..gpc_nr {
                if tpc < t.tpc_nr[g] {
                    t.sm[t.sm_nr] = (g as u8, tpc);
                    t.sm_nr += 1;
                }
            }
        }
        Some(t)
    }

    /// `gv100_gr_oneinit_sm_id`: uno alla volta si toglie il TPC che lascia gli altri più
    /// equilibrati; a pari merito il primo.
    fn balance(&mut self) {
        let mut left: [u32; GPC] = core::array::from_fn(|g| (1 << self.tpc_nr[g]) - 1);
        let without = |left: &[u32; GPC], g: usize, tpc: u8| {
            let mut l = *left;
            l[g] &= !(1 << tpc);
            l
        };
        while self.sm_nr < self.tpc_total {
            let all = (0..self.gpc_nr).flat_map(|g| (0..self.tpc_nr[g]).map(move |tpc| (g, tpc)));
            let best = all.filter(|&(g, tpc)| left[g] >> tpc & 1 != 0).min_by_key(|&(g, tpc)| !self.worth(&without(&left, g, tpc)));
            let Some((g, tpc)) = best else { return };
            left = without(&left, g, tpc);
            self.sm[self.sm_nr] = (g as u8, tpc);
            self.sm_nr += 1;
        }
    }

    /// `gv100_gr_scg_estimate_perf`: quanto rendono i TPC `left`. Prima conta il GPC che ha perso di
    /// più, poi i PPC ancora vivi, poi l'equilibrio fra i GPC.
    fn worth(&self, left: &[u32; GPC]) -> u32 {
        let n = |g: usize| left[g].count_ones();
        let gpcs = 0..self.gpc_nr;
        let most = gpcs.clone().map(n).max().unwrap_or(0);
        if most == 0 {
            return 0;
        }
        let pix = gpcs.clone().map(|g| 512 * n(g) / self.tpc_nr[g] as u32).min().unwrap_or(0);
        let alive = gpcs.clone().map(|g| self.ppc_tpc_mask[g].iter().filter(|&&m| m as u32 & left[g] != 0).count()).sum::<usize>();
        let mean = 512 * gpcs.clone().map(n).sum::<u32>() / self.gpc_nr as u32;
        let off = gpcs.map(|g| mean.abs_diff(512 * n(g))).sum::<u32>() / self.gpc_nr as u32;
        pix << 20 | (512 * alive / self.ppc_total) as u32 * 1024 + (512 - off / most)
    }

    /// `gv100_gr_nonpes_aware_tpc`: il posto del TPC `tpc` contando i TPC un PPC dopo l'altro.
    pub(crate) fn place(&self, g: usize, tpc: usize) -> usize {
        let masks = &self.ppc_tpc_mask[g];
        let own = masks.iter().position(|m| m >> tpc & 1 != 0).unwrap_or(0);
        let before: u32 = masks[..own].iter().map(|m| m.count_ones()).sum();
        (before + (masks[own] & ((1 << tpc) - 1)).count_ones()) as usize
    }

    /// `gm200_gr_oneinit_tiles`: tre configurazioni fisse, altrimenti l'algoritmo di NVGPU
    /// (`gf100_gr_oneinit_tiles`): GPC dal più carico, errore accumulato come Bresenham.
    fn tiles(&mut self) {
        const MAP_2_8: [u8; 8] = [0, 1, 1, 0, 0, 1, 1, 0];
        const MAP_4_16: [u8; 16] = [0, 1, 2, 3, 2, 3, 0, 1, 3, 0, 1, 2, 1, 2, 3, 0];
        const MAP_6_24: [u8; 24] = [0, 1, 2, 3, 4, 5, 3, 4, 5, 0, 1, 2, 0, 1, 2, 3, 4, 5, 3, 4, 5, 0, 1, 2];
        let (g, total) = (self.gpc_nr, self.tpc_total);
        let fixed: Option<(&[u8], u8)> = match (g, total) {
            (2, 8) => Some((&MAP_2_8, 1)),
            (4, 16) => Some((&MAP_4_16, 4)),
            (6, 24) => Some((&MAP_6_24, 5)),
            _ => None,
        };
        if let Some((m, off)) = fixed {
            self.tile[..m.len()].copy_from_slice(m);
            self.row_offset = off;
            return;
        }
        const PRIMES: [u8; 17] = [3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61];
        self.row_offset = match total {
            15 => 6,
            14 => 5,
            13 => 2,
            11 => 7,
            10 => 6,
            7 | 5 => 1,
            3 => 2,
            2 | 1 => 1,
            _ => PRIMES.into_iter().find(|&p| total % p as usize != 0).unwrap_or(3),
        };
        // GPC ordinati per numero di TPC, dal più alto (bolle come nouveau: stabile).
        let mut map: [usize; GPC] = core::array::from_fn(|i| i);
        let mut sorted = false;
        while !sorted {
            sorted = true;
            for i in 0..g - 1 {
                if self.tpc_nr[map[i + 1]] > self.tpc_nr[map[i]] {
                    map.swap(i, i + 1);
                    sorted = false;
                }
            }
        }
        let max = self.tpc_max as i32;
        let mul = if g as i32 * max & 1 != 0 { 2 } else { 1 };
        let denom = g as i32 * max * mul;
        let frac: [i32; GPC] = core::array::from_fn(|i| self.tpc_nr[map[i]] as i32 * g as i32 * mul);
        let mut err: [i32; GPC] = core::array::from_fn(|i| frac[i] + i as i32 * max * mul - denom / 2);
        let mut i = 0;
        while i < total {
            for j in 0..g {
                // Confronto senza segno come in nouveau (`comm_denom` è u32): un errore negativo
                // conta come grande.
                if (err[j] * 2) as u32 >= denom as u32 {
                    // Come nouveau, un giro può superare il totale: i tile oltre restano fuori.
                    if i < TILES {
                        self.tile[i] = map[j] as u8;
                    }
                    i += 1;
                    err[j] += frac[j] - denom;
                } else {
                    err[j] += frac[j];
                }
            }
        }
    }
}
