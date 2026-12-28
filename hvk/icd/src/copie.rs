//! Copie fra immagini e memorie, pulizie, ingrandimenti: programmi nostri, tradotti la prima volta che servono.
use crate::comandi::{comandi, Comandi, Passo};
use crate::immagini::{piani, resto, Bersaglio, Immagine, Piano, Tessuto};
use crate::istanza::Dispositivo;
use crate::memoria::Buffer;
use crate::vk::*;
use crate::{di, fila};
use h3d::formati::{Formato, Numeri};
use h3d::immagini::{colonna, come, descrivi, riga, Domanda, Forma, Lettore, Lettura, Vista};
use h3d::parola::Parola;
use h3d::programmi::{da_passo, ultimo_passo, U};
use haiku_gpu::hal::Pipe;
use haiku_gpu::typed::{Shader, Writer};
use haiku_gpu::AtomOp::{And, Or};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Interno {
    /// Pixel da un posto all'altro. Ognuno dei due è a blocchi, o riga per riga; un pixel ha tanti byte, o è una profondità di tanti passi.
    Copia { blocchi: [bool; 2], byte: u32, passi: u8 },
    /// Quattro parole, da capo: in tutta una memoria, o in un rettangolo di pixel di tante parole.
    Tinta,
    Area(u32),
    /// La media dei campioni di ogni pixel.
    Media { formato: VkFormat, campioni: u32 },
    /// Un rettangolo ingrandito o rimpicciolito.
    Stira { da: VkFormat, a: VkFormat, aspetto: VkImageAspectFlags, sfuma: bool, solida: bool },
}
/// I pixel di un rettangolo, un blocco di 8×8 per gruppo.
fn pixel<'a>(g: &'a Writer, [larga, alta]: [U<'a>; 2], f: impl FnOnce([U<'a>; 3])) {
    let (b, l) = (g.block(), g.lid());
    let (fila, righe) = (larga + 7 >> 3, alta + 7 >> 3);
    let (x, y) = ((b % fila << 3) + (l & 7), (b / fila % righe << 3) + (l >> 3));
    g.when(x.lt(larga) & y.lt(alta), || f([x, y, b / (fila * righe)]));
}
fn copia(g: &Writer, blocchi: [bool; 2], byte: u32, passi: u8) {
    let p = g.params::<12>();
    let (app, parole, da) = ([g.buf(0), g.buf(1)], (byte / 4).max(1), |k: usize| p[2 + 5 * k]);
    pixel(g, [p[0], p[1]], |[x, y, z]| {
        // Da che parola comincia un pixel, se sta a blocchi; se no da che byte.
        let dove = |k: usize| {
            let (da, lato, fetta) = (da(k), p[3 + 5 * k], p[4 + 5 * k]);
            let (x, y) = (x + p[5 + 5 * k], y + p[6 + 5 * k]);
            da + z * fetta + if blocchi[k] { (colonna(x) + riga(y, lato)) * parole } else { y * lato + x * byte }
        };
        let (da, a) = (dove(0), dove(1));
        let (intere, bit) = (|k: usize| blocchi[k] || byte >= 4, if byte < 4 { (1 << (8 * byte)) - 1 } else { !0u32 });
        // Un pixel di uno o due byte comincia anche a metà di una parola.
        let [parola, resto] = [[da, a].map(|p| p >> 2), [da, a].map(|p| (p & 3) << 3)];
        let parola = [if blocchi[0] { da } else { parola[0] }, if blocchi[1] { a } else { parola[1] }];
        for k in 0..parole {
            let v = app[0].at(parola[0] + k);
            let v = if intere(0) { v } else { v >> resto[0] & bit };
            let v = match blocchi {
                // Di 24 bit per l'app sono i più bassi di una parola.
                [false, true] if passi > 0 => da_passo((v & (1u32 << passi) - 1).f(), passi).bits(),
                [true, false] if passi > 0 => (v.bits::<f32>().clamp(0.0, 1.0) * ultimo_passo(passi)).round().u(),
                _ => v,
            };
            if intere(1) {
                app[1].put(parola[1] + k, v);
            } else {
                // I byte vicini può averli un altro filo.
                app[1].atom(And, parola[1], !(g.k(bit) << resto[1]));
                app[1].atom(Or, parola[1], (v & bit) << resto[1]);
            }
        }
    });
}
fn media(g: &Writer, f: &Formato, campioni: u32) {
    let p = g.params::<12>();
    pixel(g, [p[0], p[1]], |[x, y, z]| {
        let dove = |k: usize, fette: u32| p[2 + k] + z * p[4 + k] * fette + (colonna(x + p[5 + k]) + riga(y + p[6 + k], p[3 + k])) * f.parole();
        let (da, a) = (dove(0, campioni), dove(5, 1));
        let letti: Vec<Vec<_>> = (0..campioni).map(|s| (0..f.parole()).map(|k| g.buf(0).at(da + p[4] * s + k)).collect()).collect();
        // Quasi ovunque sono tutti uguali.
        let uguali = letti[1..].iter().flat_map(|v| v.iter().zip(&letti[0])).map(|(a, b)| a.eq(*b)).reduce(|a, b| a & b).unwrap();
        let uniti = g.either_all(uguali, || letti[0].clone(), || {
            let somma = letti.iter().map(|v| f.leggi(g, v).map(|c| c.bits::<f32>())).reduce(|a, b| [0, 1, 2, 3].map(|k| a[k] + b[k])).unwrap();
            f.scrivi(g, somma.map(|c| (c * (1.0 / campioni as f32)).bits()), 15).into_iter().map(|w| w.0).collect()
        });
        (0..).zip(uniti).for_each(|(k, v)| g.buf(1).put(a + k, v));
    });
}
fn stira(g: &Writer, da: &Tessuto, a: &Tessuto, sfuma: bool, solida: bool) {
    let [larga, alta, chi, posto, lato, fetta, ax, ay, u, du, v, dv, w, dw] = g.params();
    let intera = matches!(da.f.numeri, Numeri::Uint | Numeri::Sint);
    let come = come(&da.f, da.f.parole() * 4, [0, 1, 2, 3], true, false).expect("un formato di immagini");
    let vista = Vista { g, mem: g.buf(0), chi: g.buf(0), posto: chi, come: Parola::Nota(come), forma: if solida { Forma::Solida } else { Forma::Piana }, fila: !solida, intera };
    pixel(g, [larga, alta], |[x, y, z]| {
        let [s, t, r] = [(x, u, du), (y, v, dv), (z, w, dw)].map(|(k, da, passo)| k.f().mad(passo.bits::<f32>(), da.bits::<f32>()));
        let d = Domanda { punto: [s, t, r, g.k(0.0)], ..Domanda::nuova(g, [s, t], None) };
        let c = vista.leggi(&Lettore::noto(Lettura { sfuma: [sfuma; 2], pixel: true, ..Default::default() }), &d);
        let p = posto + z * fetta + (colonna(x + ax) + riga(y + ay, lato)) * a.f.parole();
        a.f.scrivi(g, c, 15).into_iter().enumerate().for_each(|(k, v)| g.buf(1).put(p + k as u32, v.0));
    });
}
impl Dispositivo {
    fn interno(&self, i: Interno) -> Option<Pipe> {
        let mut noti = self.interni.lock().unwrap();
        if let Some(p) = noti.get(&i) {
            return Some(*p);
        }
        let quale = |f: VkFormat, aspetto| piani(f).into_iter().find(|p| p.0 == aspetto).map(|p| p.1);
        let s = match i {
            Interno::Copia { blocchi, byte, passi } => Shader::write(64, |g| copia(g, blocchi, byte, passi)),
            Interno::Tinta => Shader::write(1, |g| {
                let [da, a, b, c, d] = g.params();
                let k = g.gid() & 3;
                g.buf(1).put(da + g.gid(), k.lt(2).sel(k.eq(0).sel(a, b), k.eq(2).sel(c, d)));
            }),
            Interno::Area(parole) => Shader::write(64, |g| {
                let [larga, alta, da, lato, fetta, ax, ay, c @ ..] = g.params::<11>();
                pixel(g, [larga, alta], |[x, y, z]| {
                    let p = da + z * fetta + (colonna(x + ax) + riga(y + ay, lato)) * parole;
                    (0..parole).zip(c).for_each(|(k, c)| g.buf(1).put(p + k, c));
                });
            }),
            Interno::Media { formato, campioni } => {
                let t = quale(formato, VK_IMAGE_ASPECT_COLOR_BIT)?;
                Shader::write(64, |g| media(g, &t.f, campioni))
            }
            Interno::Stira { da, a, aspetto, sfuma, solida } => {
                let (da, a) = (quale(da, aspetto)?, quale(a, aspetto)?);
                Shader::write(64, |g| stira(g, &da, &a, sfuma, solida))
            }
        };
        let p = self.traduci(&s).map_err(|e| crate::dire(|| format!("programma interno: {e:?}"))).ok()?;
        noti.insert(i, p);
        Some(p)
    }
}

/// Da dove si copia, o dove.
#[derive(Clone, Copy)]
struct Lato {
    blocchi: bool,
    /// Dove comincia la prima fetta: una parola se è a blocchi, se no il byte del primo pixel.
    da: u32,
    /// Quanti pixel è larga l'immagine, se no quanti byte ha una riga; e quanto è lontana la fetta dopo.
    riga: u32,
    fetta: u32,
    x: u32,
    y: u32,
}
impl Lato {
    /// Un pezzo di un livello, e quanti strati ha.
    fn immagine(m: &Immagine, p: &Piano, livello: u32, strati: [u32; 2], o: VkOffset3D) -> (Lato, u32) {
        let (x, y) = (o.x as u32, o.y as u32);
        if let Some(riga) = m.righe {
            return (Lato { blocchi: false, da: m.da as u32 + y * riga + x * p.t.byte, riga, fetta: 0, x: 0, y: 0 }, 1);
        }
        let [prima, quante] = resto(strati[0], strati[1], p.m.strati).map(|v| v * p.m.campioni);
        let fetta = p.m.fetta(livello);
        let da = m.inizio(p) + p.m.livello(livello) + fetta * (prima + o.z as u32) as u64;
        (Lato { blocchi: true, da: da as u32, riga: p.m.lati(livello)[0], fetta: fetta as u32, x, y }, quante)
    }
    /// Per un programma, dalla fetta `k` in poi.
    fn parole(&self, k: u32) -> [u32; 5] {
        [self.da + k * self.fetta, self.riga, self.fetta, self.x, self.y]
    }
}
impl Comandi {
    /// Un programma nostro su `fette` fette di `[larga, alta]` pixel: `f` mette i parametri di quelle da `da` in poi.
    fn pixel(&mut self, i: Interno, [larga, alta, fette]: [u32; 3], f: impl Fn(u32) -> Vec<u32>) {
        let Some(pipe) = self.d().interno(i) else { return };
        let una = larga.div_ceil(8) * alta.div_ceil(8) * 64;
        let (mut da, molte) = (0, ((1 << 31) / una.max(1)).max(1));
        while da < fette && una > 0 {
            let n = molte.min(fette - da);
            let mut params = [0; 16];
            f(da).into_iter().zip(&mut params).for_each(|(v, p)| *p = v);
            self.passo(Passo::Lancio { pipe, params, fili: una * n });
            da += n;
        }
    }
    fn pezzo(&mut self, t: &Tessuto, da: Lato, a: Lato, [larga, alta, fette]: [u32; 3]) {
        let blocchi = [da.blocchi, a.blocchi];
        let i = Interno::Copia { blocchi, byte: t.byte.max(if blocchi == [true; 2] { 4 } else { 0 }), passi: if da.blocchi == a.blocchi { 0 } else { t.passi } };
        self.pixel(i, [larga, alta, fette], |k| [&[larga, alta][..], &da.parole(k), &a.parole(k)].concat());
    }
    /// La media dei campioni di ogni pixel, in un'immagine che ne ha uno solo. Di interi non si fa: vale il primo.
    fn media(&mut self, formato: VkFormat, campioni: u32, da: Lato, a: Lato, [larga, alta, strati]: [u32; 3]) {
        let Some((_, t)) = piani(formato).pop() else { return };
        if matches!(t.f.numeri, Numeri::Uint | Numeri::Sint) {
            return self.pezzo(&t, Lato { fetta: da.fetta * campioni, ..da }, a, [larga, alta, strati]);
        }
        self.pixel(Interno::Media { formato, campioni }, [larga, alta, strati], |k| [&[larga, alta][..], &da.parole(k * campioni), &a.parole(k)].concat());
    }
    /// Lo stesso, alla fine di una passata.
    pub fn unisci(&mut self, da: &Bersaglio, a: &Bersaglio, strati: u32, r: VkRect2D) {
        let lato = |b: &Bersaglio| Lato { blocchi: true, da: b.da, riga: b.lati[0], fetta: b.fetta, x: r.offset.x as u32, y: r.offset.y as u32 };
        let misure = [r.extent.width, r.extent.height, strati];
        if a.aspetto == VK_IMAGE_ASPECT_COLOR_BIT {
            self.media(a.formato, da.campioni, lato(da), lato(a), misure);
        } else {
            self.pezzo(&a.t, Lato { fetta: da.fetta * da.campioni, ..lato(da) }, lato(a), misure);
        }
    }
    /// Le stesse quattro parole, da capo.
    fn tinta(&mut self, da: u64, n: u64, c: [u32; 4]) {
        if c == [c[0]; 4] {
            return self.passo(Passo::Riempi { a: da * 4, n: n * 4, v: c[0] });
        }
        let Some(pipe) = self.d().interno(Interno::Tinta) else { return };
        for da in (da..da + n).step_by(1 << 30) {
            let mut params = [0; 16];
            params[0] = da as u32;
            params[1..5].copy_from_slice(&c);
            self.passo(Passo::Lancio { pipe, params, fili: n.min(1 << 30) as u32 });
        }
    }
    /// Quelle parole in ogni pixel di un rettangolo, in tanti strati di ciò su cui si disegna.
    pub fn riempi(&mut self, b: &Bersaglio, [strato, strati]: [u32; 2], r: VkRect2D, v: [u32; 4]) {
        let ([x, y], [larga, alta]) = ([r.offset.x, r.offset.y].map(|v| v.max(0) as u32), b.lati);
        let [w, h] = [r.extent.width.min(larga.saturating_sub(x)), r.extent.height.min(alta.saturating_sub(y))];
        let [strato, strati] = [strato, strati].map(|v| v * b.campioni);
        let da = b.da + strato * b.fetta;
        if [w, h] == b.lati {
            return self.tinta(da as u64, strati as u64 * b.fetta as u64, v);
        }
        let parole = b.t.f.parole();
        self.pixel(Interno::Area(parole), [w, h, strati], |k| [&[w, h, da + k * b.fetta, larga, b.fetta, x, y][..], &v].concat());
    }
}

// ---- Copie.

unsafe fn fra_immagini(c: VkCommandBuffer, da: VkImage, a: VkImage, ds: VkImageSubresourceLayers, dq: VkOffset3D, s: VkImageSubresourceLayers, q: VkOffset3D, e: VkExtent3D) {
    let (da, a) = (di::<Immagine>(da), di::<Immagine>(a));
    for (p, r) in da.piani.iter().filter(|p| p.aspetto & ds.aspectMask != 0).zip(a.piani.iter().filter(|p| p.aspetto & s.aspectMask != 0)) {
        let (dl, dn) = Lato::immagine(da, p, ds.mipLevel, [ds.baseArrayLayer, ds.layerCount], dq);
        let (l, n) = Lato::immagine(a, r, s.mipLevel, [s.baseArrayLayer, s.layerCount], q);
        let fette = e.depth.max(dn).max(n);
        // Tutto un livello in uno uguale: sono parole di seguito.
        let tutto = |m: &Piano, l: &Lato, k: u32| l.blocchi && [l.x, l.y] == [0; 2] && m.m.lati(k)[..2] == [e.width, e.height];
        if tutto(p, &dl, ds.mipLevel) && tutto(r, &l, s.mipLevel) && dl.fetta == l.fetta {
            comandi(c).copia(dl.da as u64 * 4, l.da as u64 * 4, dl.fetta as u64 * fette as u64 * 4);
        } else {
            comandi(c).pezzo(&p.t, dl, l, [e.width, e.height, fette]);
        }
    }
}
pub unsafe extern "system" fn vkCmdCopyImage(c: VkCommandBuffer, da: VkImage, _: VkImageLayout, a: VkImage, _: VkImageLayout, n: u32, r: *const VkImageCopy) {
    for r in fila(r, n) {
        fra_immagini(c, da, a, r.srcSubresource, r.srcOffset, r.dstSubresource, r.dstOffset, r.extent);
    }
}
pub unsafe extern "system" fn vkCmdCopyImage2(c: VkCommandBuffer, i: *const VkCopyImageInfo2) {
    let i = &*i;
    for r in fila(i.pRegions, i.regionCount) {
        fra_immagini(c, i.srcImage, i.dstImage, r.srcSubresource, r.srcOffset, r.dstSubresource, r.dstOffset, r.extent);
    }
}
/// Un'immagine e una memoria con le righe di seguito; `verso`: dalla memoria all'immagine.
unsafe fn con_memoria(c: VkCommandBuffer, b: VkBuffer, m: VkImage, verso: bool, da: u64, [riga, alta]: [u32; 2], s: VkImageSubresourceLayers, o: VkOffset3D, e: VkExtent3D) {
    let m = di::<Immagine>(m);
    let Some(p) = m.piano(s.aspectMask) else { return };
    let (l, n) = Lato::immagine(m, p, s.mipLevel, [s.baseArrayLayer, s.layerCount], o);
    let oppure = |v: u32, se: u32| if v == 0 { se } else { v };
    let riga = oppure(riga, e.width) * p.t.byte;
    let b = Lato { blocchi: false, da: (di::<Buffer>(b).da + da) as u32, riga, fetta: riga * oppure(alta, e.height), x: 0, y: 0 };
    let (da, a) = if verso { (b, l) } else { (l, b) };
    comandi(c).pezzo(&p.t, da, a, [e.width, e.height, e.depth.max(n)]);
}
pub unsafe extern "system" fn vkCmdCopyBufferToImage(c: VkCommandBuffer, b: VkBuffer, m: VkImage, _: VkImageLayout, n: u32, r: *const VkBufferImageCopy) {
    for r in fila(r, n) {
        con_memoria(c, b, m, true, r.bufferOffset, [r.bufferRowLength, r.bufferImageHeight], r.imageSubresource, r.imageOffset, r.imageExtent);
    }
}
pub unsafe extern "system" fn vkCmdCopyBufferToImage2(c: VkCommandBuffer, i: *const VkCopyBufferToImageInfo2) {
    let i = &*i;
    for r in fila(i.pRegions, i.regionCount) {
        con_memoria(c, i.srcBuffer, i.dstImage, true, r.bufferOffset, [r.bufferRowLength, r.bufferImageHeight], r.imageSubresource, r.imageOffset, r.imageExtent);
    }
}
pub unsafe extern "system" fn vkCmdCopyImageToBuffer(c: VkCommandBuffer, m: VkImage, _: VkImageLayout, b: VkBuffer, n: u32, r: *const VkBufferImageCopy) {
    for r in fila(r, n) {
        con_memoria(c, b, m, false, r.bufferOffset, [r.bufferRowLength, r.bufferImageHeight], r.imageSubresource, r.imageOffset, r.imageExtent);
    }
}
pub unsafe extern "system" fn vkCmdCopyImageToBuffer2(c: VkCommandBuffer, i: *const VkCopyImageToBufferInfo2) {
    let i = &*i;
    for r in fila(i.pRegions, i.regionCount) {
        con_memoria(c, i.dstBuffer, i.srcImage, false, r.bufferOffset, [r.bufferRowLength, r.bufferImageHeight], r.imageSubresource, r.imageOffset, r.imageExtent);
    }
}

unsafe fn unite(c: VkCommandBuffer, da: VkImage, a: VkImage, ds: VkImageSubresourceLayers, dq: VkOffset3D, s: VkImageSubresourceLayers, q: VkOffset3D, e: VkExtent3D) {
    let (da, a) = (di::<Immagine>(da), di::<Immagine>(a));
    let (Some(p), Some(r)) = (da.piano(ds.aspectMask), a.piano(s.aspectMask)) else { return };
    let (dl, _) = Lato::immagine(da, p, ds.mipLevel, [ds.baseArrayLayer, ds.layerCount], dq);
    let (l, n) = Lato::immagine(a, r, s.mipLevel, [s.baseArrayLayer, s.layerCount], q);
    comandi(c).media(a.formato, p.m.campioni, dl, l, [e.width, e.height, n]);
}
pub unsafe extern "system" fn vkCmdResolveImage(c: VkCommandBuffer, da: VkImage, _: VkImageLayout, a: VkImage, _: VkImageLayout, n: u32, r: *const VkImageResolve) {
    for r in fila(r, n) {
        unite(c, da, a, r.srcSubresource, r.srcOffset, r.dstSubresource, r.dstOffset, r.extent);
    }
}
pub unsafe extern "system" fn vkCmdResolveImage2(c: VkCommandBuffer, i: *const VkResolveImageInfo2) {
    let i = &*i;
    for r in fila(i.pRegions, i.regionCount) {
        unite(c, i.srcImage, i.dstImage, r.srcSubresource, r.srcOffset, r.dstSubresource, r.dstOffset, r.extent);
    }
}

// ---- Pulizie.

/// Un colore nei bit di un formato, e da capo fino a quattro parole.
pub fn codifica(t: &Tessuto, c: [u32; 4]) -> [u32; 4] {
    let mut w = [0; 4];
    if t.f.numeri == Numeri::Condiviso {
        w[0] = condiviso(c.map(f32::from_bits));
    } else {
        let s = Shader::write(1, |g| t.f.scrivi(g, g.params(), 15).into_iter().enumerate().for_each(|(k, w)| g.buf(0).put(k as u32, w.0)));
        _ = s.code().and_then(|s| haiku_gpu::cpu::run_code(s, &c, &mut [&mut w], 1));
    }
    let n = t.f.parole() as usize;
    std::array::from_fn(|k| w[k % n])
}
/// Tre numeri da 9 bit con l'esponente del più grande.
fn condiviso([r, g, b, _]: [f32; 4]) -> u32 {
    let v = [r, g, b].map(|v| v.clamp(0.0, 65408.0));
    let grande = v.into_iter().fold(0.0, f32::max);
    // L'esponente come sta nei bit di un float, mai meno di quello più piccolo.
    let mut e = ((grande.to_bits() >> 23) as i32 - 127).max(-16) + 16;
    let intero = |v: f32, e: i32| (v / 2f32.powi(e - 24) + 0.5) as u32;
    e += (intero(grande, e) == 512) as i32;
    let [r, g, b] = v.map(|v| intero(v, e));
    r | g << 9 | b << 18 | (e as u32) << 27
}
unsafe fn pulisci(c: VkCommandBuffer, m: VkImage, tratti: &[VkImageSubresourceRange], quale: impl Fn(&Piano) -> [u32; 4]) {
    let (c, m) = (comandi(c), di::<Immagine>(m));
    for t in tratti {
        for p in m.piani.iter().filter(|p| p.aspetto & t.aspectMask != 0) {
            let mut v = quale(p);
            if let Some(riga) = m.righe {
                // Riga per riga i pixel piccoli stanno in più di uno per parola.
                (p.t.byte..4).step_by(p.t.byte as usize).for_each(|k| v = v.map(|w| w | (w & ((1 << (8 * p.t.byte)) - 1)) << (8 * k)));
                c.tinta(m.da / 4, riga as u64 * p.m.lati[1] as u64 / 4, v);
                continue;
            }
            let [primo, livelli] = resto(t.baseMipLevel, t.levelCount, p.m.livelli);
            for l in primo..primo + livelli {
                let strati = resto(t.baseArrayLayer, t.layerCount, p.m.strati);
                let [da, n] = strati.map(|v| (v * p.m.campioni * p.m.lati(l)[2]) as u64 * p.m.fetta(l));
                c.tinta(m.inizio(p) + p.m.livello(l) + da, n, v);
            }
        }
    }
}
pub unsafe extern "system" fn vkCmdClearColorImage(c: VkCommandBuffer, m: VkImage, _: VkImageLayout, v: *const VkClearColorValue, n: u32, r: *const VkImageSubresourceRange) {
    let v = *(v as *const [u32; 4]);
    pulisci(c, m, fila(r, n), |p| codifica(&p.t, v));
}
/// La profondità o lo stampo di un'immagine nuova, com'è in memoria.
pub fn fondo(aspetto: VkImageAspectFlags, t: &Tessuto, v: VkClearDepthStencilValue) -> u32 {
    match aspetto {
        VK_IMAGE_ASPECT_STENCIL_BIT => v.stencil & 0xFF,
        // Lo stesso conto di `da_passo`.
        _ if t.passi > 0 => {
            let poco = 1.0 / (1u32 << t.passi) as f32;
            let k = (v.depth.clamp(0.0, 1.0) * ultimo_passo(t.passi)).round_ties_even() * poco;
            (k + k * poco).to_bits()
        }
        _ => v.depth.to_bits(),
    }
}
pub unsafe extern "system" fn vkCmdClearDepthStencilImage(c: VkCommandBuffer, m: VkImage, _: VkImageLayout, v: *const VkClearDepthStencilValue, n: u32, r: *const VkImageSubresourceRange) {
    let v = *v;
    pulisci(c, m, fila(r, n), |p| [fondo(p.aspetto, &p.t, v); 4]);
}

// ---- Ingrandimenti.

unsafe fn stirata(c: VkCommandBuffer, da: VkImage, a: VkImage, ds: VkImageSubresourceLayers, dq: [VkOffset3D; 2], s: VkImageSubresourceLayers, q: [VkOffset3D; 2], filtro: VkFilter) {
    let (c, da, a) = (comandi(c), di::<Immagine>(da), di::<Immagine>(a));
    let solida = da.solida || a.solida;
    let lati = |o: [VkOffset3D; 2]| [[o[0].x, o[1].x], [o[0].y, o[1].y], [o[0].z, o[1].z]];
    let (dq, q) = (lati(dq), lati(q));
    // Dove cade nell'originale il centro del primo pixel, e di quanto ci si sposta al pixel dopo.
    let scala = [0, 1, 2].map(|k| {
        let ([s0, s1], [d0, d1]) = (dq[k].map(|v| v as f32), q[k].map(|v| v as f32));
        let passo = (s1 - s0) / (d1 - d0);
        [(d0.min(d1) + 0.5 - d0) * passo + s0, passo].map(f32::to_bits)
    });
    let q = q.map(|[a, b]| [a.min(b), a.max(b)]);
    let [larga, alta, fonda] = q.map(|[a, b]| (b - a) as u32);
    for (p, r) in da.piani.iter().filter(|p| p.aspetto & ds.aspectMask != 0).zip(a.piani.iter().filter(|p| p.aspetto & s.aspectMask != 0)) {
        let o = VkOffset3D { x: q[0][0], y: q[1][0], z: if solida { q[2][0] } else { 0 } };
        let (l, n) = Lato::immagine(a, r, s.mipLevel, [s.baseArrayLayer, s.layerCount], o);
        let prima = if da.solida { [0, p.m.lati(ds.mipLevel)[2]] } else { [ds.baseArrayLayer, if solida { 1 } else { n }] };
        let chi = descrivi(&p.m, da.inizio(p) as u32, 0, [ds.mipLevel, 1], prima);
        let chi = c.scrivi(&chi);
        let i = Interno::Stira { da: da.formato, a: a.formato, aspetto: p.aspetto, sfuma: filtro == VK_FILTER_LINEAR && p.t.f.numeri != Numeri::Uint && p.t.f.numeri != Numeri::Sint, solida };
        c.pixel(i, [larga, alta, if solida { fonda } else { n }], |k| {
            // In una fila la terza coordinata è lo strato.
            let [w, dw] = if solida { scala[2].map(f32::from_bits) } else { [0.0, 1.0] };
            let [[u, du], [v, dv], _] = scala;
            vec![larga, alta, chi, l.da + k * l.fetta, l.riga, l.fetta, l.x, l.y, u, du, v, dv, (w + k as f32 * dw).to_bits(), dw.to_bits()]
        });
    }
}
pub unsafe extern "system" fn vkCmdBlitImage(c: VkCommandBuffer, da: VkImage, _: VkImageLayout, a: VkImage, _: VkImageLayout, n: u32, r: *const VkImageBlit, filtro: VkFilter) {
    for r in fila(r, n) {
        stirata(c, da, a, r.srcSubresource, r.srcOffsets, r.dstSubresource, r.dstOffsets, filtro);
    }
}
pub unsafe extern "system" fn vkCmdBlitImage2(c: VkCommandBuffer, i: *const VkBlitImageInfo2) {
    let i = &*i;
    for r in fila(i.pRegions, i.regionCount) {
        stirata(c, i.srcImage, i.dstImage, r.srcSubresource, r.srcOffsets, r.dstSubresource, r.dstOffsets, i.filter);
    }
}
