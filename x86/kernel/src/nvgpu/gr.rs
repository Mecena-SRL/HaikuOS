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
/// contesto (0x80000 riservati + immagine), pagepool e bundle, attrib, contesto del canale e zona
/// di calcolo, 4 MB ciascuno fino alla WPR. Che siano liberi è **da verificare** come per la zona
/// privata; si controlla solo che lo schermo GOP stia sotto.
const GOLD: u64 = super::LOW - 5 * MB4;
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

/// Canale di calcolo: id 1 nel gruppo 1, sulla runlist di GR, coda nella RAM del canale dopo
/// quella del motore di copia; istanza, runlist e lista mmio nella zona privata.
const GR_RING: super::Ring = super::Ring { chid: 1, gp: 0x4000, push: 0x5000, sem: 0x6000, put: 0, seq: 0 };
const IB_CMP: u64 = 0x2_2000;
const RUNL_GR: u64 = 0x2_3000;
const MMIO: u64 = 0x2_4000;
/// Contesto del canale: copia dell'immagine d'oro, dopo i buffer globali.
const CTX_CH: u64 = GOLD + 3 * MB4;
/// Zona di calcolo: codice (regione dei programmi), buffer costante, QMD, uscita, memoria locale.
const CMP: u64 = GOLD + 4 * MB4;
const CB: u64 = CMP + 0x1_0000;
const QMD: u64 = CB + 0x100;
const OUT: u64 = CMP + 0x2_0000;
const TLS: u64 = CMP + 0x10_0000;
pub const COMPUTE_CLASS: u32 = 0xc1c0;

/// Canale sulla runlist di GR col contesto copiato da quello d'oro (`gf100_gr_chan_new`,
/// `gf100_gr_chan_bind`), poi `PASCAL_COMPUTE_B` sul sottocanale 1 e semaforo. Il canale si
/// ferma e si toglie prima di tornare.
pub fn compute(c: &mut super::Ce, t: &Topo, size: u32) -> Result<String, String> {
    let r = c.r;
    let runl = super::runlists(r).0.trailing_zeros();
    if runl >= 16 {
        return Err(String::from("nessuna runlist di GR nella tabella 0x022700"));
    }
    // Contesto: immagine d'oro copiata dal motore di copia, lista mmio dei buffer globali.
    c.copy(GOLD + CB_RESERVED, CTX_CH, size, 1, size, size).map_err(|e| format!("copia del contesto: {}", e))?;
    let bufs = haiku_nvgr::ctx::Bufs { pagepool: GOLD + MB4, bundle: GOLD + MB4 + 0x2_0000, attrib: GOLD + 2 * MB4 };
    let mut n = 0u64;
    haiku_nvgr::ctx::patch(t, &bufs, |a, v| {
        c.pw(MMIO + n * 4, a);
        c.pw(MMIO + n * 4 + 4, v);
        n += 2;
    });
    let mmio = super::AREA + MMIO;
    vram(r, CTX_CH, 0x100, |a, o| match o {
        0x10 => r.wr(a, n as u32 / 2),
        0x14 => r.wr(a, mmio as u32),
        0x18 => r.wr(a, (mmio >> 32) as u32),
        0x1c => r.wr(a, 1),
        0x20 | 0x28 | 0x2c | 0xf4 | 0xf8 => r.wr(a, 0),
        _ => {}
    });
    // Istanza: mappa del canale, RAMFC, contesto di GR (`gk104_ectx_bind`).
    for o in (0..0x1000).step_by(4) {
        c.pw(IB_CMP + o, 0);
    }
    c.pw64(IB_CMP + 0x200, (super::AREA + super::PD) | 1 << 10 | 1 << 11);
    c.pw64(IB_CMP + 0x208, 2 * super::IDENT - 1);
    let mut g = GR_RING;
    c.ramfc(IB_CMP, &g);
    c.pw64(IB_CMP + 0x210, CTX_CH | 4);
    let inst = ((super::AREA + IB_CMP) >> 12) as u32;
    c.runlist(RUNL_GR, 1, g.chid, inst);
    let ch = 0x80_0000 + g.chid * 8;
    r.wr(ch, 0x8000_0000 | inst);
    r.mask(ch + 4, 0x400, 0x400);
    let res = c
        .commit(runl, RUNL_GR, 2)
        .and_then(|_| c.submit_on(&mut g, &[super::hdr(1, 0, 1), COMPUTE_CLASS]))
        .map(|_| format!("[ok] GR: canale sulla runlist {}, PASCAL_COMPUTE_B ({:#x}) creato", runl, COMPUTE_CLASS))
        .and_then(|a| Ok(format!("{}\n{}", a, launch(c, &mut g, t).map_err(|e| format!("{}\n[nv] GR: {}", a, e))?)));
    // Fermo, gruppo tolto dal motore, runlist vuota, slegato (`gk104_chan_stop`, `gk110_cgrp_preempt`).
    r.mask(ch + 4, 0x800, 0x800);
    r.wr(0x00_2634, 0x0100_0001);
    super::acr::wait(500_000, || r.rd(0x00_2634) & 0x10_0000 == 0);
    let _ = c.commit(runl, RUNL_GR, 0);
    r.wr(ch, 0);
    res
}

/// Primo programma sulla GPU: `splitmix_sum` della lingua hgpu tradotto da `sm50`, lanciato con
/// un QMD (`nve4_launch_grid` di nvc0 per Pascal) e confrontato col risultato della CPU.
fn launch(c: &super::Ce, g: &mut super::Ring, t: &Topo) -> Result<String, String> {
    use haiku_gpu::{cpu, kernels, sm50, Program};
    let r = c.r;
    let mut p = Program::<256>::new();
    kernels::splitmix_sum(&mut p);
    let (threads, params) = (128u32, [0x1234_5678, 0x9abc_def0, 100, 7, 600]);
    let mut code = alloc::vec![0u32; 8192];
    let prog = p.code().map_err(|e| format!("programma: {:?}", e))?;
    let n = sm50::emit(prog, &mut code).map_err(|e| format!("traduzione: {:?}", e))?;
    // Memoria locale per la pila dei salti: 64 warp per SM, uno SM per TPC (`nvk_slm_area_ensure`).
    let per_tpc = (sm50::CRS as u64 * 64).next_multiple_of(0x8000);
    let tls = (per_tpc * t.tpc_total as u64).next_multiple_of(0x2_0000);
    if tls > 3 << 20 {
        return Err(format!("memoria locale di {} KB, troppa", tls >> 10));
    }
    let out = (threads * 2) as u64;
    let mut cb = [0u32; (sm50::CB_SIZE / 4) as usize];
    cb[..params.len()].copy_from_slice(&params);
    cb[(sm50::CB_BUFS / 4) as usize] = OUT as u32;
    cb[(sm50::CB_BUFS / 4) as usize + 1] = (OUT >> 32) as u32;
    let groups = threads.div_ceil(p.block);
    let qmd = sm50::Launch { prog: 0, regs: sm50::regs(prog), block: p.block, groups, cbuf: CB }.qmd();
    vram(r, CMP, OUT - CMP + out * 4, |a, o| {
        let o = CMP + o;
        let w = |s: &[u32], b: u64| s.get(((o - b) / 4) as usize).copied().unwrap_or(0);
        r.wr(a, if o < CB { w(&code[..n], CMP) } else if o < QMD { w(&cb, CB) } else if o < OUT { w(&qmd, QMD) } else { 0 })
    });
    let h = super::hdr;
    let cmds = [
        h(1, 0x790, 2), (TLS >> 32) as u32, TLS as u32, // SET_SHADER_LOCAL_MEMORY_A/B
        h(1, 0x2e4, 3), (per_tpc >> 32) as u32, per_tpc as u32, 0xff, // ..._NON_THROTTLED_A/B/C
        h(1, 0x2f0, 3), (per_tpc >> 32) as u32, per_tpc as u32, 0xff, // ..._THROTTLED_A/B/C
        h(1, 0x77c, 1), 0xff << 24, // SET_SHADER_LOCAL_MEMORY_WINDOW
        h(1, 0x214, 1), 0xfe << 24, // SET_SHADER_SHARED_MEMORY_WINDOW
        h(1, 0x1608, 2), (CMP >> 32) as u32, CMP as u32, // SET_PROGRAM_REGION_A/B
        h(1, 0x2b4, 1), (QMD >> 8) as u32, // SEND_PCAS_A
        h(1, 0x2bc, 1), 3, // SEND_SIGNALING_PCAS_B: INVALIDATE | SCHEDULE
        h(1, 0x110, 1), 0, // WAIT_FOR_IDLE
    ];
    c.submit_on(g, &cmds)?;
    let mut want = alloc::vec![0u32; out as usize];
    cpu::run(&p, &params, &mut [&mut want[..]], threads).map_err(|e| format!("CPU: {:?}", e))?;
    let mut bad = None;
    vram(r, OUT, out * 4, |a, o| {
        let v = r.rd(a);
        if bad.is_none() && v != want[o as usize / 4] {
            bad = Some((o / 4, v, want[o as usize / 4]));
        }
    });
    match bad {
        None => Ok(format!("[ok] GR: primo programma sulla GPU ({} istruzioni, {} fili): risultato uguale alla CPU", n / 2, threads)),
        Some((i, v, w)) => Err(format!("programma eseguito ma parola {} = {:#x}, attesa {:#x}", i, v, w)),
    }
}
