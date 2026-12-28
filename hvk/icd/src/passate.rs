//! Dove si disegna: le passate, e il pezzo di disegno aperto. Ciò che l'app disegna fra due attese diventa un [`Registro`] del motore 3D.
use crate::comandi::{comandi, Comandi, Passo};
use crate::copie::{codifica, fondo};
use crate::immagini::{Bersaglio, Vista};
use crate::vk::*;
use crate::{butta, di, fila, nuovo, Ali};
use h3d::quadro::{Disegno, Misure, Programma, Registro, Tela};
use std::sync::Arc;

/// Che cosa si pulisce di un'immagine quando la passata comincia: il colore o la profondità, e lo stampo.
type Pulisce = [bool; 2];
/// Quali immagini della passata usa una sua parte (`!0` = nessuna).
struct Parte {
    colori: Vec<u32>,
    fondo: u32,
    /// Dove finisce, di ogni colore, la media dei suoi campioni.
    medie: Vec<u32>,
}
pub struct Passata {
    allegati: Vec<(VkFormat, Pulisce)>,
    parti: Vec<Parte>,
}
impl Passata {
    /// Il formato della profondità e dello stampo di una parte.
    pub fn profondo(&self, parte: u32) -> VkFormat {
        self.parti.get(parte as usize).and_then(|p| self.allegati.get(p.fondo as usize)).map_or(VK_FORMAT_UNDEFINED, |a| a.0)
    }
    /// Il formato dell'immagine a cui una parte dà un colore.
    pub fn formato(&self, parte: u32, quale: usize) -> VkFormat {
        self.parti.get(parte as usize).and_then(|p| self.allegati.get(*p.colori.get(quale)? as usize)).map_or(VK_FORMAT_UNDEFINED, |a| a.0)
    }
}
const PULISCE: VkAttachmentLoadOp = VK_ATTACHMENT_LOAD_OP_CLEAR;
/// Le due versioni della richiesta hanno gli stessi nomi.
macro_rules! passata {
    ($i:expr) => {{
        let i = &*$i;
        let parti = fila(i.pSubpasses, i.subpassCount).iter().map(|s| {
            let [colori, medie] = [s.pColorAttachments, s.pResolveAttachments].map(|a| fila(a, s.colorAttachmentCount).iter().map(|a| a.attachment).collect());
            Parte { colori, fondo: s.pDepthStencilAttachment.as_ref().map_or(VK_ATTACHMENT_UNUSED, |a| a.attachment), medie }
        });
        let allegati = fila(i.pAttachments, i.attachmentCount).iter().map(|a| (a.format, [a.loadOp, a.stencilLoadOp].map(|c| c == PULISCE)));
        nuovo(Passata { allegati: allegati.collect(), parti: parti.collect() })
    }};
}
pub unsafe extern "system" fn vkCreateRenderPass(_: VkDevice, i: *const VkRenderPassCreateInfo, _: Ali, p: *mut VkRenderPass) -> VkResult {
    *p = passata!(i);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkCreateRenderPass2(_: VkDevice, i: *const VkRenderPassCreateInfo2, _: Ali, p: *mut VkRenderPass) -> VkResult {
    *p = passata!(i);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyRenderPass(_: VkDevice, p: VkRenderPass, _: Ali) {
    butta::<Passata>(p);
}
pub unsafe extern "system" fn vkGetRenderAreaGranularity(_: VkDevice, _: VkRenderPass, g: *mut VkExtent2D) {
    *g = VkExtent2D { width: 1, height: 1 };
}

struct Quadro {
    viste: Vec<VkImageView>,
    lati: [u32; 2],
    strati: u32,
}
pub unsafe extern "system" fn vkCreateFramebuffer(_: VkDevice, i: *const VkFramebufferCreateInfo, _: Ali, q: *mut VkFramebuffer) -> VkResult {
    let i = &*i;
    *q = nuovo(Quadro { viste: fila(i.pAttachments, i.attachmentCount).to_vec(), lati: [i.width, i.height], strati: i.layers });
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyFramebuffer(_: VkDevice, q: VkFramebuffer, _: Ali) {
    butta::<Quadro>(q);
}

/// Il disegno in corso.
#[derive(Default)]
pub struct Corso {
    colori: Vec<Option<Bersaglio>>,
    /// Profondità e stampo.
    fondo: [Option<Bersaglio>; 2],
    /// Chi ha tanti campioni, e dove ne va la media.
    medie: Vec<[Bersaglio; 2]>,
    lati: [u32; 2],
    strati: u32,
    registro: Option<Registro>,
    /// La passata con le sue immagini e il rettangolo che tocca, e a che parte siamo.
    passata: Option<(VkRenderPass, VkFramebuffer, VkRect2D, usize)>,
}
impl Corso {
    /// Ci sono disegni ancora da mandare?
    pub fn aperto(&self) -> bool {
        self.registro.is_some()
    }
    /// Dove disegna un programma: quanti campioni ha ogni pixel lo sa lui, anche quando di immagini non ce n'è.
    pub fn tela(&self, p: &Programma) -> Tela {
        let immagini = || self.colori.iter().chain(&self.fondo).flatten();
        let [larga, alta] = immagini().next().map_or(self.lati, |b| b.lati);
        if immagini().any(|b| b.lati[0].div_ceil(8) != larga.div_ceil(8)) {
            crate::dire(|| "immagini di larghezze diverse nella stessa passata".into());
        }
        let [fondo, stampo] = self.fondo.map(|b| b.map(|b| b.da));
        let sedici = self.fondo[0].is_some_and(|b| b.t.sedici);
        Tela { larga, alta, lisci: p.lisci(), colori: self.colori.iter().map(|b| b.map_or(0, |b| b.da)).collect(), fondo, sedici, stampo }
    }
    /// Il disegno, senza ciò che esce dal quadro.
    pub fn limita(&self, d: &Disegno) -> Disegno {
        let ([x, y, w, h], [larga, alta]) = (d.forbici, self.lati);
        Disegno { forbici: [x, y, w.min(larga.saturating_sub(x)), h.min(alta.saturating_sub(y))], ..d.clone() }
    }
}
const ASPETTI: [VkImageAspectFlags; 2] = [VK_IMAGE_ASPECT_DEPTH_BIT, VK_IMAGE_ASPECT_STENCIL_BIT];
unsafe fn bersaglio(v: VkImageView, aspetto: VkImageAspectFlags) -> Option<Bersaglio> {
    if v == 0 { None } else { di::<Vista>(v).bersaglio(aspetto) }
}
/// Le parole di un pixel pulito.
unsafe fn pulito(b: &Bersaglio, v: &VkClearValue) -> [u32; 4] {
    if b.aspetto == VK_IMAGE_ASPECT_COLOR_BIT { codifica(&b.t, v.color.uint32) } else { [fondo(b.aspetto, &b.t, v.depthStencil); 4] }
}

impl Comandi {
    /// Aggiunge un passo che non è un disegno: vede tutto ciò che è stato disegnato prima.
    pub fn passo(&mut self, p: Passo) {
        self.chiudi();
        self.passi.push(p);
    }
    pub fn chiudi(&mut self) {
        if let Some(mut r) = self.corso.as_mut().and_then(|c| c.registro.take()) {
            r.chiudi();
            self.passi.push(Passo::Quadro(Arc::new(r)));
        }
        self.passi.append(&mut self.pronte);
    }
    /// Fa una cosa che ha senso solo dentro una passata. I comandi secondari non sanno in quale saranno: la mettono via.
    pub fn dentro(&mut self, f: impl Fn(&mut Comandi) + Send + Sync + 'static) {
        if self.corso.is_some() { f(self) } else { self.passi.push(Passo::Dentro(Arc::new(f))) }
    }
    /// `conta`: a che parola si aggiungono i pixel che passano.
    pub fn disegna(&mut self, p: &Programma, d: &Disegno, conta: Option<u32>) {
        if let Some(c) = &mut self.corso {
            if c.registro.is_none() {
                c.registro = Some(Registro::nuovo(c.tela(p), Misure::default()));
            }
            let (d, r) = (c.limita(d), c.registro.as_mut().unwrap());
            r.conta(conta);
            r.disegna(p, &d);
        }
    }
    /// Comincia una parte di una passata.
    unsafe fn parte(&mut self, p: VkRenderPass, q: VkFramebuffer, area: VkRect2D, k: usize) {
        let (parte, quadro) = (&di::<Passata>(p).parti[k], di::<Quadro>(q));
        let vista = |a: u32| quadro.viste.get(a as usize).copied().unwrap_or(0);
        let colore = |a: &u32| bersaglio(vista(*a), VK_IMAGE_ASPECT_COLOR_BIT);
        let colori: Vec<_> = parte.colori.iter().map(colore).collect();
        let medie = colori.iter().zip(&parte.medie).filter_map(|(c, m)| Some([(*c)?, colore(m)?])).collect();
        let fondo = ASPETTI.map(|a| bersaglio(vista(parte.fondo), a));
        self.corso = Some(Corso { colori, fondo, medie, lati: quadro.lati, strati: quadro.strati, registro: None, passata: Some((p, q, area, k)) });
    }
    /// Finisce una parte: chi ha tanti campioni ne lascia la media dove gli hanno detto.
    fn finisci(&mut self) {
        self.passo(Passo::Aspetta);
        let Some(c) = self.corso.take() else { return };
        if let (Some((_, _, area, _)), false) = (c.passata, c.medie.is_empty()) {
            c.medie.iter().for_each(|[da, a]| self.unisci(da, a, c.strati, area));
            self.passo(Passo::Aspetta);
        }
    }
}

pub unsafe extern "system" fn vkCmdBeginRenderPass(c: VkCommandBuffer, i: *const VkRenderPassBeginInfo, _: VkSubpassContents) {
    let (c, i) = (comandi(c), &*i);
    let (p, q) = (di::<Passata>(i.renderPass), di::<Quadro>(i.framebuffer));
    c.passo(Passo::Aspetta);
    for ((&(_, [colore, stampo]), v), &vista) in p.allegati.iter().zip(fila(i.pClearValues, i.clearValueCount)).zip(&q.viste) {
        for (_, a) in [(colore, VK_IMAGE_ASPECT_COLOR_BIT), (colore, ASPETTI[0]), (stampo, ASPETTI[1])].into_iter().filter(|a| a.0) {
            if let Some(b) = bersaglio(vista, a) {
                c.riempi(&b, [0, q.strati], i.renderArea, pulito(&b, v));
            }
        }
    }
    c.passo(Passo::Aspetta);
    c.parte(i.renderPass, i.framebuffer, i.renderArea, 0);
}
pub unsafe extern "system" fn vkCmdBeginRenderPass2(c: VkCommandBuffer, i: *const VkRenderPassBeginInfo, _: *const VkSubpassBeginInfo) {
    vkCmdBeginRenderPass(c, i, 0);
}
pub unsafe extern "system" fn vkCmdNextSubpass(c: VkCommandBuffer, _: VkSubpassContents) {
    let c = comandi(c);
    let Some((p, q, area, k)) = c.corso.as_ref().and_then(|c| c.passata) else { return };
    c.finisci();
    c.parte(p, q, area, k + 1);
}
pub unsafe extern "system" fn vkCmdNextSubpass2(c: VkCommandBuffer, _: *const VkSubpassBeginInfo, _: *const VkSubpassEndInfo) {
    vkCmdNextSubpass(c, 0);
}
pub unsafe extern "system" fn vkCmdEndRenderPass(c: VkCommandBuffer) {
    comandi(c).finisci();
}
pub unsafe extern "system" fn vkCmdEndRenderPass2(c: VkCommandBuffer, _: *const VkSubpassEndInfo) {
    vkCmdEndRenderPass(c);
}

/// Pulisce dei rettangoli di ciò su cui si disegna.
pub unsafe extern "system" fn vkCmdClearAttachments(c: VkCommandBuffer, n: u32, a: *const VkClearAttachment, m: u32, r: *const VkClearRect) {
    let (a, r) = (fila(a, n).to_vec(), fila(r, m).to_vec());
    comandi(c).dentro(move |c| {
        let Some((colori, fondo)) = c.corso.as_ref().map(|c| (c.colori.clone(), c.fondo)) else { return };
        for a in &a {
            let colore = colori.get(a.colorAttachment as usize).copied().flatten();
            for b in [colore, fondo[0], fondo[1]].into_iter().flatten().filter(|b| b.aspetto & a.aspectMask != 0) {
                r.iter().for_each(|r| c.riempi(&b, [r.baseArrayLayer, r.layerCount], r.rect, pulito(&b, &a.clearValue)));
            }
        }
        c.passo(Passo::Aspetta);
    });
}
