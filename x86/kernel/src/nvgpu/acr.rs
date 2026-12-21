//! Passo (c) di docs/gpu-nvidia.md, solo immagine `nv-ce`: firmware firmato dalla sandbox
//! (`fwbox`), falcon, VPR, WPR in VRAM, ACR HS su SEC2, RTOS di SEC2 che carica FECS e GPCCS.
//! Poi si spegne tutto (SEC2 fermo, ACR unload su PMU): GR non è ancora scritto.
//! Flusso, registri e formati da nouveau (acr/gp102.c, sec2/gp102.c, falcon/*.c, nvfw/*.h; MIT).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::{log, Bar0, Ce, AREA, IDENT, LOW, MANIFEST, PD, PRAMIN, SYS_VA};
use crate::{fwbox, timer};

/// Istanza dei DMA virtuali dei falcon (stessa mappa del canale), nella zona tabelle.
const IB_ACR: u64 = 0x2_0000;
/// RAM del canale: immagini HS (il bootloader le legge via DMA virtuale) e WPR da copiare.
const HS_LOAD: u64 = 0x1_0000;
const HS_UNLOAD: u64 = 0x1_8000;
const HS_SCRUB: u64 = 0x1_c000;
const WPR_TMP: u64 = 0x4_0000;
const WPR_MAX: usize = 0x8_0000;
/// Falcon LS (`NVKM_ACR_LSF_*`).
const FECS: u32 = 2;
const GPCCS: u32 = 3;
const SEC2: u32 = 7;
/// SEC2: EMEM vista come DMEM da questo indirizzo in su (`gp102_sec2_flcn.emem_addr`).
const EMEM: u32 = 0x0100_0000;

fn w(b: &[u8], o: usize) -> Result<usize, String> {
    let x = b.get(o..o + 4).ok_or_else(|| format!("intestazione fuori dal file ({:#x})", o))?;
    Ok(u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
}

fn put(b: &mut [u8], o: usize, v: u64, n: usize) {
    b[o..o + n].copy_from_slice(&v.to_le_bytes()[..n]);
}

fn align(x: usize, a: usize) -> usize {
    x.div_ceil(a) * a
}

pub(super) fn wait(us: u64, mut f: impl FnMut() -> bool) -> bool {
    let t0 = timer::now_us();
    while !f() {
        if timer::now_us() - t0 > us {
            return f();
        }
        core::hint::spin_loop();
    }
    true
}

/// Un falcon: base in BAR0, bit PMC, reset del motore (0x3c0), registro del fusibile di debug.
#[derive(Clone, Copy)]
struct Flcn {
    r: Bar0,
    base: usize,
    name: &'static str,
    pmc: u32,
    eng: bool,
    debug: usize,
    pmu: bool,
}

impl Flcn {
    fn rd(self, o: usize) -> u32 {
        self.r.rd(self.base + o)
    }
    fn wr(self, o: usize, v: u32) {
        self.r.wr(self.base + o, v)
    }
    fn mask(self, o: usize, m: u32, v: u32) {
        self.r.mask(self.base + o, m, v)
    }
    fn err(self, what: &str) -> String {
        format!("{} {}: CPUCTL {:#010x}, mailbox {:#010x} {:#010x}", self.name, what, self.rd(0x100), self.rd(0x040), self.rd(0x044))
    }

    /// `gm200_flcn_reset_wait_mem_scrubbing`.
    fn scrubbed(self) -> bool {
        self.mask(0x040, 0, 0);
        wait(10_000, || self.rd(0x10c) & 6 == 0)
    }
    /// `gp102_flcn_reset_eng`.
    fn reset_eng(self) -> bool {
        self.mask(0x3c0, 1, 1);
        wait(10, || false);
        self.mask(0x3c0, 1, 0);
        self.scrubbed()
    }
    /// `gm200_flcn_enable`.
    fn enable(self) -> Result<(), String> {
        if self.eng && !self.reset_eng() {
            return Err(self.err("reset: IMEM/DMEM non pulite"));
        }
        if self.pmc != 0 {
            self.r.mask(0x200, self.pmc, self.pmc);
            self.r.rd(0x200);
        }
        if !self.scrubbed() {
            return Err(self.err("acceso: IMEM/DMEM non pulite"));
        }
        self.wr(0x084, self.r.rd(0));
        Ok(())
    }
    /// `gm200_flcn_disable`.
    fn disable(self) {
        self.mask(0x048, 3, 0);
        self.wr(0x014, !0);
        if self.pmc != 0 {
            self.r.mask(0x200, self.pmc, 0);
        }
        if self.eng {
            self.reset_eng();
        }
    }
    /// IMEM dalla porta 0, a blocchi da 256 byte con etichetta (`gm200_flcn_imem_pio`).
    fn imem(self, b: &[u8], at: usize, tag: usize, sec: bool) {
        self.wr(0x180, (sec as u32) << 28 | 1 << 24 | at as u32);
        for (i, blk) in b.chunks(256).enumerate() {
            self.wr(0x188, (tag + i) as u32);
            for x in blk.chunks(4) {
                self.wr(0x184, u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
            }
        }
    }
    /// Porta 0 di DMEM, o di EMEM da 0x01000000 (`gm200_flcn_dmem_pio`, `gp102_flcn_emem_pio`).
    fn port(self, at: u32) -> (usize, u32) {
        if at >= EMEM {
            (0xac0, at - EMEM)
        } else {
            (0x1c0, at)
        }
    }
    fn dmem_wr(self, at: u32, b: &[u8]) {
        let (p, a) = self.port(at);
        self.wr(p, 1 << 24 | a);
        for x in b.chunks(4) {
            let mut v = [0u8; 4];
            v[..x.len()].copy_from_slice(x);
            self.wr(p + 4, u32::from_le_bytes(v));
        }
    }
    fn dmem_rd(self, at: u32, n: usize) -> Vec<u8> {
        let (p, a) = self.port(at);
        self.wr(p, 1 << 25 | a);
        (0..n.div_ceil(4)).flat_map(|_| self.rd(p + 4).to_le_bytes()).take(n).collect()
    }
    /// Istanza in VRAM per i DMA virtuali (`gm200_flcn_fw_load`, `gm200_flcn_bind_inst`,
    /// `gm200_pmu_flcn_bind_inst`, `gm200_flcn_bind_stat`).
    fn bind(self, inst: u64) -> Result<(), String> {
        let stat = |intr: bool| if intr && self.rd(0x008) & 8 == 0 { 9 } else { self.rd(0x0dc) >> 12 & 7 };
        self.mask(0x048, 1, 1);
        if self.pmu {
            for (o, v) in [(0xe00, 4), (0xe04, 0), (0xe08, 4), (0xe0c, 5), (0xe10, 6)] {
                self.wr(o, v);
            }
            self.mask(0x090, 0x1_0000, 0x1_0000);
            self.wr(0x480, 1 << 30 | (inst >> 12) as u32);
        } else {
            self.mask(0x604, 7, 0);
            self.wr(0x054, 1 << 30 | (inst >> 12) as u32);
            self.mask(0x090, 0x1_0000, 0x1_0000);
            self.mask(0x0a4, 8, 8);
        }
        if !wait(10_000, || stat(!self.pmu) == 5) {
            return Err(self.err("istanza: legame non confermato"));
        }
        self.mask(0x004, 8, 8);
        self.mask(0x058, 2, 2);
        wait(10_000, || stat(false) == 0).then_some(()).ok_or_else(|| self.err("istanza: stato non azzerato"))
    }
    /// Avvio e attesa dell'arresto, poi mailbox 0 (`gm200_flcn_fw_boot`).
    fn boot(self, addr: usize, ok: u32, irqsclr: u32) -> Result<(), String> {
        self.wr(0x040, 0xcafe_beef);
        self.wr(0x104, addr as u32);
        self.wr(0x100, 2);
        let halted = wait(2_000_000, || self.rd(0x100) & 0x10 != 0);
        let e = (!halted || self.rd(0x040) != ok).then(|| self.err(if halted { "mailbox inattesa" } else { "non si ferma" }));
        if irqsclr != 0 {
            self.wr(0x004, irqsclr);
        }
        e.map_or(Ok(()), Err)
    }
}

/// Bootloader (`nvfw_bin_hdr` + `nvfw_bl_desc`): codice e start_tag.
fn bl_code(bl: &'static [u8]) -> Result<(&'static [u8], usize), String> {
    let (ho, doff) = (w(bl, 12)?, w(bl, 16)?);
    let (off, n) = (doff + w(bl, ho + 8)?, w(bl, ho + 12)?);
    let code = bl.get(off..off + n).filter(|c| !c.is_empty() && c.len() % 256 == 0).ok_or("bootloader: codice fuori misura")?;
    Ok((code, w(bl, ho)?))
}

/// Avvio di un firmware HS (`nvkm_falcon_fw_ctor_hs` + `nvkm_falcon_fw_boot`, formato 0x10de).
/// Con `bl` l'immagine sta nella RAM del canale a `at` e il bootloader la legge via DMA
/// virtuale; senza, va in IMEM/DMEM dalla CPU. `acr` = (ombra, inizio, fine) della WPR da
/// scrivere nel descrittore (`gp102_acr_load_setup`). Il blob della sandbox non cambia: si
/// ritocca la copia.
#[allow(clippy::too_many_arguments)]
fn hs_boot(c: &Ce, f: Flcn, file: &'static [u8], bl: Option<&'static [u8]>, at: u64, acr: Option<(u64, u64, u64)>, ok: u32, irqsclr: u32) -> Result<(), String> {
    if w(file, 0)? != 0x10de {
        return Err(format!("{}: formato HS sconosciuto", f.name));
    }
    let (ho, doff, dlen) = (w(file, 12)?, w(file, 16)?, w(file, 20)?);
    let src = file.get(doff..doff + dlen).ok_or("HS: immagine fuori dal file")?;
    let h = |i: usize| w(file, ho + i * 4);
    let (loc, sig, n) = (w(file, h(4)?)?, w(file, h(5)?)?, h(3)?);
    let lh = h(6)?;
    let l = |i: usize| w(file, lh + i * 4);
    let (nbase, nsize, dimg, dsize, apps) = (l(0)?, l(1)?, l(2)?, l(3)?, l(4)?);
    let (simg, ssize) = (l(5)?, l(5 + apps)?);
    let sbase = align(simg, 0x100);
    let fits = |o: usize, n: usize| o + n <= src.len();
    if !(fits(loc, n) && fits(0, nsize) && fits(simg, ssize) && fits(dimg, if acr.is_some() { dsize.max(0x23c) } else { dsize }) && (nsize | ssize) % 256 == 0 && dsize % 4 == 0 && dlen <= 0x8000) {
        return Err(format!("{}: sezioni HS fuori misura", f.name));
    }
    // Firma di produzione o di debug secondo il fusibile (`gm200_flcn_fw_signature`).
    f.enable()?;
    let s = sig + if f.rd(f.debug) & 1 << 20 != 0 { h(0)? } else { h(2)? };
    let sigb = file.get(s..s + n).ok_or("HS: firma fuori dal file")?;
    // SAFETY: zona `at` della RAM del canale, riservata al passo (c) (32 KB, controllato sopra).
    let img = unsafe { core::slice::from_raw_parts_mut((c.sys.phys + at) as *mut u8, src.len()) };
    img.copy_from_slice(src);
    img[loc..loc + n].copy_from_slice(sigb);
    f.disable();
    f.enable()?;
    if let Some((shadow, start, end)) = acr {
        // flcn_acr_desc_v1: regione 1, due regioni, la prima è la WPR con la sua ombra.
        for (o, v) in [(0x210, 1), (0x21c, 2), (0x220, start >> 8), (0x224, end >> 8), (0x228, 1), (0x22c, 0xf), (0x230, 0xc), (0x234, 2), (0x238, shadow >> 8)] {
            put(img, dimg + o, v, 4);
        }
    }
    let Some(bl) = bl else {
        f.mask(0x624, 0x80, 0x80);
        f.wr(0x10c, 0);
        f.imem(&img[..nsize], nbase, nbase >> 8, false);
        f.imem(&img[simg..simg + ssize], sbase, sbase >> 8, true);
        f.dmem_wr(0, &img[dimg..dimg + dsize]);
        return f.boot(nbase, ok, irqsclr);
    };
    let (code, tag) = bl_code(bl)?;
    let limit = (f.rd(0x108) as usize & 0x1ff) << 8;
    let base = limit.checked_sub(code.len()).ok_or_else(|| f.err("bootloader oltre IMEM"))?;
    f.bind(AREA + IB_ACR)?;
    f.imem(code, base, tag, false);
    // flcn_bl_dmem_desc_v1 (`gm200_acr_hsfw_load_bld`): ctx_dma 1 = virtuale.
    let va = SYS_VA + at;
    let mut d = [0u8; 0x4c];
    for (o, v, n) in [(0x20, 1, 4), (0x24, va, 8), (0x2c, nbase as u64, 4), (0x30, nsize as u64, 4), (0x34, sbase as u64, 4), (0x38, ssize as u64, 4), (0x40, va + dimg as u64, 8), (0x48, dsize as u64, 4)] {
        put(&mut d, o, v, n);
    }
    f.dmem_wr(0, &d);
    f.boot(tag << 8, ok, irqsclr)
}

/// Firmware LS per la WPR (`nvkm_acr_lsfw`): parti dell'immagine e campi del descrittore.
struct Ls {
    id: u32,
    sig: &'static [u8],
    parts: [(&'static [u8], usize); 3],
    size: usize,
    bl: usize,
    bl_imem: usize,
    app: usize,
    app_size: usize,
    entry: usize,
    code: [usize; 2],
    data: [usize; 2],
    flags: usize,
}

pub(super) fn get(p: &str) -> Result<&'static [u8], String> {
    fwbox::get(MANIFEST.name, p)
}

/// FECS/GPCCS: bootloader + istruzioni + dati, allineati a 256 (`nvkm_acr_lsfw_load_bl_inst_data_sig`).
fn ls_gr(id: u32, n: &str, flags: usize) -> Result<Ls, String> {
    let bl = get(&format!("gm200/gr/{}_bl.bin", n))?;
    let inst = get(&format!("gp102/gr/{}_inst.bin", n))?;
    let data = get(&format!("gp106/gr/{}_data.bin", n))?;
    let sig = get(&format!("gp106/gr/{}_sig.bin", n))?;
    let (ho, doff) = (w(bl, 12)?, w(bl, 16)?);
    let bls = align(w(bl, ho + 12)?, 256);
    let blc = bl.get(doff..).ok_or("bootloader GR: dati fuori dal file")?;
    let (cs, ds) = (align(inst.len(), 256), align(data.len(), 256));
    let parts = [(&blc[..bls.min(blc.len())], 0), (inst, bls), (data, bls + cs)];
    Ok(Ls { id, sig, parts, size: bls + cs + ds, bl: bls, bl_imem: w(bl, ho)? << 8, app: bls, app_size: cs + ds, entry: 0, code: [0, cs], data: [cs, ds], flags })
}

/// SEC2 versione 1 (desc-1/image-1/sig-1, `nvfw_ls_desc_v1`), quella che nouveau prova per prima.
fn ls_sec2() -> Result<Ls, String> {
    let (desc, image, sig) = (get("gp102/sec2/desc-1.bin")?, get("gp102/sec2/image-1.bin")?, get("gp102/sec2/sig-1.bin")?);
    let d = |i: usize| w(desc, 0x50 + i * 4);
    let (app, data) = (d(4)?, [d(11)?, d(12)?]);
    if app + data[0] + data[1] > image.len() || app + d(9)? + d(10)? > image.len() {
        return Err("SEC2: descrittore fuori dall'immagine".into());
    }
    Ok(Ls { id: SEC2, sig, parts: [(image, 0), (&[], 0), (&[], 0)], size: image.len(), bl: align(d(1)?, 256), bl_imem: d(2)?, app, app_size: align(d(5)?, 256), entry: d(7)?, code: [d(9)?, d(10)?], data, flags: 0 })
}

/// WPR in `buf` (`gp102_acr_wpr_layout` + `_build`): intestazioni v1, LSB, immagini, descrittori BL
/// con gli indirizzi già spostati sull'inizio della WPR vera (`gp102_acr_wpr_patch`), che sta
/// subito dopo l'ombra. Ritorna la metà (ombra e WPR hanno la stessa misura).
fn wpr_build(buf: &mut [u8], ls: &[Ls], shadow: u64) -> Result<usize, String> {
    let mut o = align(11 * 24, 256) + 0x100;
    let mut at = Vec::new();
    for l in ls {
        if l.sig.len() != 192 || w(l.sig, 0x48)? != l.id as usize {
            return Err(format!("falcon {}: firma LS non valida", l.id));
        }
        let lsb = align(o, 256);
        let img = align(lsb + 240, 4096);
        let bld = align(img + l.size, 256);
        o = bld + 256;
        at.push((lsb, img, bld));
    }
    let half = align(o, 0x4_0000);
    if 2 * half > buf.len() {
        return Err(format!("{} byte, troppi", o));
    }
    buf[..2 * half].fill(0);
    let wpr = shadow + half as u64;
    for (i, (l, &(lsb, img, bld))) in ls.iter().zip(&at).enumerate() {
        let lazy = (l.id != SEC2) as usize;
        for (k, v) in [l.id as usize, lsb, SEC2 as usize, lazy, w(l.sig, 0x50)?, 1].into_iter().enumerate() {
            put(buf, i * 24 + k * 4, v as u64, 4);
        }
        buf[lsb..lsb + 192].copy_from_slice(l.sig);
        let ucode = align(l.data[0], 256) + l.bl;
        let tail = [img, ucode, l.app_size + l.bl - ucode, l.bl, l.bl_imem, bld, 256, l.app + l.code[0], l.code[1], l.app + l.data[0], l.data[1], l.flags];
        for (k, v) in tail.into_iter().enumerate() {
            put(buf, lsb + 192 + k * 4, v as u64, 4);
        }
        for (p, a) in l.parts {
            buf[img + a..img + a + p.len()].copy_from_slice(p);
        }
        // flcn_bl_dmem_desc_v1 per FECS/GPCCS (ctx_dma 0), v2 per SEC2 (ctx_dma 6, argc/argv in EMEM).
        let base = wpr + (img + l.app) as u64;
        let sec2 = l.id == SEC2;
        let f = [(0x20, if sec2 { 6 } else { 0 }, 4), (0x24, base + l.code[0] as u64, 8), (0x2c, l.code[0] as u64, 4), (0x30, l.code[1] as u64, 4), (0x3c, l.entry as u64, 4), (0x40, base + l.data[0] as u64, 8), (0x48, l.data[1] as u64, 4)];
        for (k, v, n) in f {
            put(buf, bld + k, v, n);
        }
        if sec2 {
            put(buf, bld + 0x4c, 1, 4);
            put(buf, bld + 0x50, EMEM as u64, 4);
        }
    }
    put(buf, ls.len() * 24, 0xffff_ffff, 4);
    Ok(half)
}

/// WPR chiusa dall'ACR (`gm200_acr_wpr_check`).
fn wpr_check(r: Bar0, start: u64, end: u64) -> Result<(), String> {
    let rd = |i: u32| {
        r.wr(0x10_0cd4, i);
        ((r.rd(0x10_0cd4) & 0xffff_ff00) as u64) << 8
    };
    let (s, e) = (rd(2), rd(3) + 0x2_0000);
    if (s, e) != (start, end) {
        return Err(format!("WPR chiusa a {:#x}-{:#x} invece di {:#x}-{:#x}", s, e, start, end));
    }
    Ok(())
}

/// RTOS di SEC2: code comandi e messaggi in DMEM/EMEM (`falcon/cmdq.c`, `msgq.c`).
struct Rtos {
    f: Flcn,
    cmd: [usize; 2],
    coff: u32,
    csize: u32,
    msg: [usize; 2],
    moff: u32,
    seq: u8,
}

impl Rtos {
    /// Avvio (`nvkm_sec2_init`) e messaggio d'avvio con le due code (`gp102_sec2_initmsg`).
    fn start(f: Flcn) -> Result<Rtos, String> {
        f.wr(0x014, !0);
        if f.rd(0x100) & 1 << 6 != 0 {
            f.wr(0x130, 2);
        } else {
            f.wr(0x100, 2);
        }
        if !wait(1_000_000, || f.rd(0xa30) != f.rd(0xa34)) {
            return Err(f.err("RTOS: nessun messaggio d'avvio"));
        }
        let tail = f.rd(0xa34);
        let m = f.dmem_rd(tail, 32);
        f.wr(0xa34, tail + 32);
        if (m[0], m[1], m[4]) != (1, 32, 0) {
            return Err(format!("SEC2: messaggio d'avvio inatteso (unita' {}, {} byte, tipo {})", m[0], m[1], m[4]));
        }
        let mut q = Rtos { f, cmd: [0; 2], coff: 0, csize: 0, msg: [0; 2], moff: 0, seq: 0 };
        for b in m[8..24].chunks(8) {
            let (off, size, idx) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u16::from_le_bytes([b[4], b[5]]) as u32, b[6] as usize * 8);
            if b[7] == 1 {
                (q.msg, q.moff) = ([0xa30 + idx, 0xa34 + idx], off);
            } else {
                (q.cmd, q.coff, q.csize) = ([0xa00 + idx, 0xa04 + idx], off, size);
            }
        }
        if q.cmd[0] == 0 || q.msg[0] == 0 {
            return Err("SEC2: code non annunciate".into());
        }
        Ok(q)
    }

    /// Un messaggio dalla coda, se c'è (`nvkm_falcon_msgq_read`).
    fn recv(&mut self) -> Result<Option<Vec<u8>>, String> {
        let f = self.f;
        let (head, mut pos) = (f.rd(self.msg[0]), f.rd(self.msg[1]));
        if head == pos {
            return Ok(None);
        }
        if head < pos {
            pos = self.moff;
        }
        let n = f.dmem_rd(pos, 4)[1] as u32;
        if !(4..=128).contains(&n) || head.saturating_sub(pos) < n {
            return Err(format!("SEC2: messaggio di {} byte non valido", n));
        }
        let m = f.dmem_rd(pos, n as usize);
        f.wr(self.msg[1], pos + n.div_ceil(4) * 4);
        Ok(Some(m))
    }

    /// Comando con stato e risposta entro 1 s (`nvkm_falcon_cmdq_send`).
    fn send(&mut self, cmd: &mut [u8]) -> Result<Vec<u8>, String> {
        let f = self.f;
        self.seq = self.seq.wrapping_add(1);
        (cmd[2], cmd[3]) = (3, self.seq);
        let n = cmd.len() as u32;
        let (head, tail) = (f.rd(self.cmd[0]), f.rd(self.cmd[1]));
        let mut free = if head >= tail { (self.coff + self.csize).saturating_sub(head + 4) } else { tail - head - 1 };
        let rewind = head >= tail && n > free;
        if rewind && self.coff < tail {
            free = tail - self.coff - 1;
        }
        if n > free {
            return Err("SEC2: coda comandi piena".into());
        }
        let mut pos = head;
        if rewind {
            f.dmem_wr(head, &[0, 4, 0, 0]);
            pos = self.coff;
        }
        f.dmem_wr(pos, cmd);
        f.wr(self.cmd[0], pos + n.div_ceil(4) * 4);
        let t0 = timer::now_us();
        loop {
            if let Some(m) = self.recv()? {
                if m[3] == self.seq {
                    return Ok(m);
                }
            }
            if timer::now_us() - t0 > 1_000_000 {
                return Err(f.err("RTOS: nessuna risposta"));
            }
        }
    }

    /// ACR_CMD_BOOTSTRAP_FALCON con reset (`gp102_sec2_acr_bootstrap_falcon`).
    fn bootstrap(&mut self, id: u32, name: &str) -> Result<(), String> {
        let mut c = [0u8; 16];
        (c[0], c[1]) = (0x08, 16);
        c[12..16].copy_from_slice(&id.to_le_bytes());
        let m = self.send(&mut c)?;
        match w(&m, 8)? {
            0 => Ok(()),
            e => Err(format!("SEC2: BOOTSTRAP_FALCON {} fallito, errore {:#x}", name, e)),
        }
    }

    /// UNLOAD all'RTOS e attesa dell'arresto (`nvkm_sec2_fini`).
    fn unload(&mut self) -> Result<(), String> {
        self.send(&mut [0x06, 4, 0, 0])?;
        let f = self.f;
        wait(2_000_000, || f.rd(0x100) & 0x10 != 0).then_some(()).ok_or_else(|| f.err("RTOS: non si ferma dopo UNLOAD"))
    }
}

/// Unità dalla tabella 0x022700 (`gk104_top_parse`): (tipo, istanza, indirizzo, bit di reset).
fn top(r: Bar0) -> Vec<(u32, u32, usize, u32)> {
    let (mut v, mut e) = (Vec::new(), (!0, 0, 0, 0));
    for i in 0..64 {
        let d = r.rd(0x02_2700 + i * 4);
        match d & 3 {
            0 => continue,
            1 => (e.1, e.2) = (d >> 26 & 0xf, (d & 0x00ff_f000) as usize),
            2 if d & 4 != 0 => e.3 = 1 << (d >> 9 & 0x1f),
            2 => {}
            _ => e.0 = d >> 2 & 0x1fff_ffff,
        }
        if d & 1 << 31 == 0 {
            v.push(e);
            e = (!0, 0, 0, 0);
        }
    }
    v
}

/// Passo (c) sulla scheda col motore di copia già acceso. Ogni passo stampa `[ok] NVIDIA: ...` o
/// `[nv] ...`; alla fine SEC2 è fermo e la WPR riaperta: lo schermo GOP non è mai toccato.
pub(super) fn run(c: &mut Ce) {
    let r = c.r;
    let units = top(r);
    let unit = |ty: u32| units.iter().find(|u| u.0 == ty && u.1 == 0 && u.2 != 0).copied();
    let (Some(s), Some(n)) = (unit(0x0d), unit(0x10)) else {
        return log("[nv] falcon: SEC2 o NVDEC assenti dalla tabella 0x022700");
    };
    let sec2 = Flcn { r, base: s.2, name: "SEC2", pmc: s.3, eng: true, debug: 0x408, pmu: false };
    let nvdec = Flcn { r, base: n.2, name: "NVDEC", pmc: n.3, eng: false, debug: 0xd00, pmu: false };
    let pmu = Flcn { r, base: 0x10_a000, name: "PMU", pmc: 0, eng: true, debug: 0xc08, pmu: true };

    let fw = (|| {
        let hs = [get("gp102/acr/bl.bin")?, get("gp102/acr/ucode_load.bin")?, get("gp102/acr/unload_bl.bin")?, get("gp102/acr/ucode_unload.bin")?, get("gp102/nvdec/scrubber.bin")?];
        Ok::<_, String>((hs, [ls_gr(FECS, "fecs", 0)?, ls_gr(GPCCS, "gpccs", 8)?, ls_sec2()?]))
    })();
    let Ok(([bl, load, unload_bl, unload, scrub], ls)) = fw.map_err(|e| log(&format!("[nv] firmware: {}", e))) else { return };
    log("[ok] NVIDIA: firmware firmato dalla sandbox (ACR, SEC2, FECS, GPCCS, scrubber)");

    // VPR bloccata dalla VBIOS: la libera lo scrubber HS su NVDEC (`gp102_fb_vpr_scrub`).
    r.wr(0x10_0cd0, 2);
    if r.rd(0x10_0cd0) & 0x10 == 0 {
        log("[ok] NVIDIA: VPR non bloccata, scrubber non serve");
    } else if let Err(e) = hs_boot(c, nvdec, scrub, None, HS_SCRUB, None, 0, 0) {
        return log(&format!("[nv] VPR: {}", e));
    } else if r.rd(0x10_0cd0) & 0x10 != 0 {
        return log("[nv] VPR: ancora bloccata dopo lo scrubber");
    } else {
        log("[ok] NVIDIA: VPR ripulita (scrubber HS su NVDEC)");
    }

    // WPR: costruita nella RAM del canale e copiata col motore di copia nei 2 MB sotto la zona privata.
    // SAFETY: zona WPR_TMP della RAM del canale, riservata al passo (c).
    let buf = unsafe { core::slice::from_raw_parts_mut((c.sys.phys + WPR_TMP) as *mut u8, WPR_MAX) };
    let half = match wpr_build(buf, &ls, LOW) {
        Ok(h) => h as u64,
        Err(e) => return log(&format!("[nv] WPR: {}", e)),
    };
    let (start, end) = (LOW + half, LOW + 2 * half);
    if let Err(e) = c.copy(SYS_VA + WPR_TMP, LOW, 2 * half as u32, 1, 2 * half as u32, 2 * half as u32) {
        return log(&format!("[nv] WPR: copia in VRAM: {}", e));
    }
    r.wr(0x00_1700, (LOW >> 16) as u32);
    let first = r.rd(PRAMIN);
    r.wr(0x00_1700, (AREA >> 16) as u32);
    if first != FECS {
        return log(&format!("[nv] WPR: in VRAM si legge {:#x} invece dell'intestazione", first));
    }
    log(&format!("[ok] NVIDIA: WPR pronta in VRAM {:#x}-{:#x} (FECS, GPCCS, SEC2), ombra a {:#x}", start, end, LOW));

    // Istanza dei falcon: la stessa mappa del canale (VRAM in identità, RAM del canale sopra).
    for o in (0..0x1000).step_by(4) {
        c.pw(IB_ACR + o, 0);
    }
    c.pw64(IB_ACR + 0x200, (AREA + PD) | 1 << 10 | 1 << 11);
    c.pw64(IB_ACR + 0x208, 2 * IDENT - 1);

    // ACR HS su SEC2: controlla le firme LS, chiude la WPR, carica l'RTOS di SEC2 (`gm200_acr_init`).
    if let Err(e) = hs_boot(c, sec2, load, Some(bl), HS_LOAD, Some((LOW, start, end)), 0, 0x10).and_then(|_| wpr_check(r, start, end)) {
        sec2.disable();
        return log(&format!("[nv] ACR: {}", e));
    }
    log(&format!("[ok] NVIDIA: ACR HS su SEC2, WPR chiusa {:#x}-{:#x}", start, end));

    // RTOS di SEC2, poi FECS e GPCCS caricati e controllati da lui (`gf100_gr_init_ctxctl_ext`).
    let res = Rtos::start(sec2).and_then(|mut q| {
        log(&format!("[ok] NVIDIA: RTOS SEC2 pronto (comandi a {:#x}, messaggi a {:#x})", q.coff, q.moff));
        // GR acceso nel PMC (bit dalla tabella), senza reset: **da verificare** se basta.
        if let Some(g) = unit(0).filter(|g| g.3 != 0 && r.rd(0x200) & g.3 == 0) {
            r.mask(0x200, g.3, g.3);
            r.rd(0x200);
        }
        let b = q.bootstrap(FECS, "FECS").and_then(|_| q.bootstrap(GPCCS, "GPCCS"));
        if b.is_ok() {
            log("[ok] NVIDIA: FECS e GPCCS caricati da SEC2 (firme LS accettate)");
            match super::gr::topology(r) {
                Ok(t) => {
                    log(&super::gr::topo_line(&t));
                    let g = super::gr::init(r, &t).and_then(|z| {
                        log(&format!("[ok] GR: registri scritti, FECS e GPCCS avviati; contesto {} KB, zcull {} B, contatori {} B", z.image / 1024, z.zcull, z.pm));
                        let g = super::gr::golden(c, &t, z.image)?;
                        log(&g);
                        super::gr::compute(c, &t, z.image)
                    });
                    log(&g.unwrap_or_else(|e| format!("[nv] GR: {}", e)));
                }
                Err(e) => log(&format!("[nv] {}", e)),
            }
        }
        let u = q.unload();
        b.and(u)
    });
    if let Err(e) = res {
        log(&format!("[nv] {}", e));
    }
    // Spegnimento (`nvkm_sec2_fini`, `nvkm_acr_unload`): SEC2 fermo, ACR unload su PMU.
    sec2.disable();
    match hs_boot(c, pmu, unload, Some(unload_bl), HS_UNLOAD, None, 0x1d, 0x10) {
        Ok(()) => log("[ok] NVIDIA: SEC2 fermo, WPR riaperta (ACR unload su PMU)"),
        Err(e) => log(&format!("[nv] ACR unload: {} (la WPR resta chiusa, fuori dallo schermo)", e)),
    }
    log("[nv] GR: ZBC e primi programmi di calcolo non ancora scritti, fermo qui");
}
