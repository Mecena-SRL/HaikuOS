//! Liste di GR dai file `gp102/gr/sw_*` (formati di nouveau `gk20a_gr_av_to_init`,
//! `gk20a_gr_aiv_to_init`, `gk20a_gr_av_to_method_init`): parole little endian.
//! Lette e controllate qui; le scriverà l'avvio di GR (docs/gpu-nvidia.md, "Cosa manca per GR").
//! Topologia (GPC, TPC, PPC, tile, SM) calcolata da `haiku_nvgr::topo`.

use alloc::format;
use alloc::string::String;

/// (registro, valore): `sw_nonctx` e `sw_bundle_init`.
pub fn av(b: &[u8]) -> impl Iterator<Item = (u32, u32)> + '_ {
    b.chunks_exact(8).map(|c| (word(c, 0), word(c, 4)))
}

/// (registro, indice, valore): `sw_ctx`.
pub fn aiv(b: &[u8]) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
    b.chunks_exact(12).map(|c| (word(c, 0), word(c, 4), word(c, 8)))
}

/// (classe, metodo, valore): `sw_method_init`, classe nei 16 bit bassi, metodo/4 in quelli alti.
pub fn methods(b: &[u8]) -> impl Iterator<Item = (u16, u32, u32)> + '_ {
    av(b).map(|(a, v)| (a as u16, (a >> 16) << 2, v))
}

fn word(c: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]])
}

pub struct Lists {
    pub nonctx: &'static [u8],
    pub ctx: &'static [u8],
    pub bundle: &'static [u8],
    pub method: &'static [u8],
}

/// Le quattro liste dalla sandbox firmware, con misure intere e registri nella zona di GR.
pub fn load() -> Result<Lists, String> {
    let get = |n: &str| super::acr::get(&format!("gp102/gr/{}.bin", n));
    let l = Lists { nonctx: get("sw_nonctx")?, ctx: get("sw_ctx")?, bundle: get("sw_bundle_init")?, method: get("sw_method_init")? };
    let gr = |a: u32| (0x40_0000..0x60_0000).contains(&a);
    if [l.nonctx, l.bundle, l.method].iter().any(|b| b.len() % 8 != 0) || l.ctx.len() % 12 != 0 {
        return Err(String::from("GR: lista sw_* di misura sbagliata"));
    }
    if !av(l.nonctx).all(|(a, _)| gr(a)) || !aiv(l.ctx).all(|(a, _, _)| gr(a)) {
        return Err(String::from("GR: registro fuori dalla zona di GR"));
    }
    Ok(l)
}

/// Riga d'avvio: quante voci per lista e quali classi tocca `sw_method_init`.
pub fn summary(l: &Lists) -> String {
    let mut classes = [0u16; 4];
    let mut n = 0;
    for (c, _, _) in methods(l.method) {
        if !classes[..n].contains(&c) && n < classes.len() {
            classes[n] = c;
            n += 1;
        }
    }
    format!(
        "[ok] GR: liste sw_* lette: {} registri, {} nel contesto, {} bundle, {} metodi (classi {:x?})",
        l.nonctx.len() / 8,
        l.ctx.len() / 12,
        l.bundle.len() / 8,
        l.method.len() / 8,
        &classes[..n]
    )
}

/// Topologia di GR letta dalla scheda (`gf100_gr_oneinit`), con FECS e GPCCS già caricati.
pub fn topology(r: super::Bar0) -> Result<haiku_nvgr::topo::Topo, String> {
    haiku_nvgr::topo::Topo::read(|a| r.rd(a as usize)).ok_or_else(|| format!("GR: topologia strana ({:#x} GPC)", r.rd(0x40_9604)))
}

/// Riga d'avvio della topologia.
pub fn topo_line(t: &haiku_nvgr::topo::Topo) -> String {
    let per: alloc::vec::Vec<String> = t.tpc_nr[..t.gpc_nr].iter().map(|n| format!("{}", n)).collect();
    format!(
        "[ok] GR: {} GPC, {} TPC ({}), {} PPC, {} ROP; {} SM e mappa dei tile (passo {})",
        t.gpc_nr,
        t.tpc_total,
        per.join("+"),
        t.ppc_total,
        t.rop_nr,
        t.sm_nr,
        t.row_offset
    )
}

impl haiku_nvgr::init::Bar for super::Bar0 {
    fn rd(&mut self, a: u32) -> u32 {
        super::Bar0::rd(*self, a as usize)
    }
    fn wr(&mut self, a: u32, v: u32) {
        super::Bar0::wr(*self, a as usize, v)
    }
    fn wait_idle(&mut self) -> bool {
        let mut r = *self;
        super::acr::wait(2_000_000, || haiku_nvgr::init::idle(&mut r))
    }
    fn poll(&mut self, a: u32, ok: fn(u32) -> bool) -> Option<u32> {
        let (r, mut v) = (*self, 0);
        super::acr::wait(2_000_000, || ok({ v = r.rd(a as usize); v })).then_some(v)
    }
}

/// Registri iniziali di GR (`gf100_gr_init` fino alle eccezioni), avvio di FECS e GPCCS e misure
/// del contesto; la riga d'avvio.
pub fn init(r: super::Bar0, t: &haiku_nvgr::topo::Topo) -> String {
    let mut b = r;
    let res = load()
        .and_then(|l| haiku_nvgr::init::gr(&mut b, t, av(l.nonctx)).map_err(String::from))
        .and_then(|_| haiku_nvgr::init::ctxctl(&mut b).map_err(String::from));
    res.map_or_else(
        |e| format!("[nv] GR: {}", e),
        |s| format!("[ok] GR: registri scritti, FECS e GPCCS avviati; contesto {} KB, zcull {} B, contatori {} B", s.image / 1024, s.zcull, s.pm),
    )
}
