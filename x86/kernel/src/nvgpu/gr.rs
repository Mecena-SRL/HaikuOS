//! Liste di GR dai file `gp102/gr/sw_*` (formati di nouveau `gk20a_gr_av_to_init`,
//! `gk20a_gr_aiv_to_init`, `gk20a_gr_av_to_method_init`): parole little endian.
//! Lette e controllate qui; le scriverà l'avvio di GR (docs/gpu-nvidia.md, "Cosa manca per GR").
//! Topologia (GPC, TPC, PPC, tile, SM) calcolata da `haiku_nvgr::topo`.

use alloc::format;
use alloc::string::String;
use haiku_nvgr::init::Sizes;
use haiku_nvgr::topo::Topo;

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
/// del contesto.
pub fn init(r: super::Bar0, t: &Topo) -> Result<Sizes, String> {
    let mut b = r;
    let l = load()?;
    haiku_nvgr::init::gr(&mut b, t, av(l.nonctx))?;
    Ok(haiku_nvgr::init::ctxctl(&mut b)?)
}

/// Contesto d'oro e buffer globali in VRAM, sotto la WPR (in identità nello spazio GPU): dati del
/// contesto (0x80000 riservati + immagine), pagepool e bundle, attrib. Che siano liberi è **da
/// verificare** come per la zona privata; si controlla solo che lo schermo GOP stia sotto.
const GOLD: u64 = super::IDENT - (16 << 20);
const MB4: u64 = 4 << 20;
const CB_RESERVED: u64 = 0x8_0000;
/// Blocco d'istanza del canale del contesto, nella zona privata dopo quello dei falcon.
const IB_GR: u64 = 0x2_1000;

/// `gf100_grctx_generate` col firmware: FE acceso, reset dei rami di FECS, SCC, FECS legato a
/// un'istanza con la mappa del canale, registri del contesto, salvataggio dell'immagine.
pub fn golden(c: &super::Ce, t: &Topo, size: u32) -> Result<String, String> {
    use haiku_nvgr::ctx::{attrib_cb_size, bind, main, save, Bufs};
    let (r, mut b) = (c.r, c.r);
    let bufs = Bufs { pagepool: GOLD + MB4, bundle: GOLD + MB4 + 0x2_0000, attrib: GOLD + 2 * MB4 };
    let len = CB_RESERVED + size as u64;
    if len > MB4 || attrib_cb_size(t) as u64 > MB4 {
        return Err(format!("contesto di {} KB, troppo grande", size / 1024));
    }
    let top = crate::fb::span().filter(|&(a, _)| a >= c.bar1 && a < c.bar1 + super::IDENT).map(|(a, n)| a - c.bar1 + n);
    if top.is_some_and(|e| e > GOLD) {
        return Err(String::from("schermo GOP sopra la zona del contesto"));
    }
    let fe = |v| {
        r.wr(0x40_4170, v); // NV_PGRAPH_FE_PWR_MODE: FORCE_ON poi AUTO
        super::acr::wait(2_000_000, || r.rd(0x40_4170) & 0x10 == 0)
    };
    fe(0x12);
    r.wr(0x40_9614, 0x70); // `gf100_gr_fecs_reset`
    super::acr::wait(10, || false);
    r.mask(0x40_9614, 0x700, 0x700);
    super::acr::wait(10, || false);
    r.rd(0x40_9614);
    fe(0x10);
    r.wr(0x40_802c, 1);
    vram(r, GOLD, len, |a, _| r.wr(a, 0));
    for o in (0..0x1000).step_by(4) {
        c.pw(IB_GR + o, 0);
    }
    let ctx = GOLD + CB_RESERVED;
    c.pw64(IB_GR + 0x200, (super::AREA + super::PD) | 1 << 10 | 1 << 11);
    c.pw64(IB_GR + 0x208, 2 * super::IDENT - 1);
    c.pw64(IB_GR + 0x210, ctx | 4);
    let inst = 0x8000_0000 | ((super::AREA + IB_GR) >> 12) as u32;
    bind(&mut b, inst)?;
    vram(r, GOLD, 0x30, |a, o| if [0x1c, 0x20, 0x28, 0x2c].contains(&o) { r.wr(a, (o == 0x1c) as u32) });
    let l = load()?;
    main(&mut b, t, &bufs, aiv(l.ctx).map(|(a, _, v)| (a, v)), av(l.bundle), av(l.method))?;
    save(&mut b, inst)?;
    let (mut h, mut nz) = (0xcbf2_9ce4_8422_2325u64, 0);
    vram(r, ctx, size as u64, |a, _| {
        let v = r.rd(a);
        nz += (v != 0) as u32;
        h = (h ^ v as u64).wrapping_mul(0x100_0000_01b3);
    });
    Ok(format!("[ok] GR: contesto d'oro salvato da FECS: {} KB, {} parole non nulle, impronta {:016x}", size / 1024, nz, h))
}

/// Ogni parola di VRAM in `base..base+len` vista da PRAMIN: `f(indirizzo BAR0, offset)`.
/// `base` allineata a 64 KB; alla fine la finestra torna sulla zona privata.
fn vram(r: super::Bar0, base: u64, len: u64, mut f: impl FnMut(usize, u64)) {
    for w in (0..len).step_by(1 << 20) {
        r.wr(0x00_1700, ((base + w) >> 16) as u32);
        for o in (w..len.min(w + (1 << 20))).step_by(4) {
            f(super::PRAMIN + (o - w) as usize, o);
        }
    }
    r.wr(0x00_1700, (super::AREA >> 16) as u32);
}
