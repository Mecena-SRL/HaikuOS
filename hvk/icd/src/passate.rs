//! Dove si disegna: le passate, e il pezzo di disegno aperto. Ciò che l'app disegna fra due attese diventa un [`Registro`] del motore 3D.
use crate::comandi::{comandi, Comandi, Intorno, Passo, Se};
use crate::copie::{codifica, fondo};
use crate::davanti::{si_toccano, Letti, Letto, Tratto};
use crate::immagini::{Bersaglio, Vista};
use crate::istanza::Dispositivo;
use crate::vk::*;
use crate::{attaccata, butta, di, fila, nuovo, Ali};
use h3d::programmi::FOGLI;
use h3d::quadro::{Disegno, Misure, Programma, Registro, Tela};
use std::sync::Arc;

/// Che cosa si pulisce di un'immagine quando la passata comincia: il colore o la profondità, e lo stampo.
type Pulisce = [bool; 2];
/// Quali immagini della passata usa una sua parte (`!0` = nessuna).
struct Parte {
    colori: Vec<u32>,
    fondo: u32,
    /// Dove finisce, di ogni colore, la media dei suoi campioni; e della profondità e dello stampo il primo.
    medie: Vec<u32>,
    primi: [u32; 2],
}
pub struct Passata {
    allegati: Vec<(VkFormat, Pulisce)>,
    parti: Vec<Parte>,
}
/// I formati delle immagini su cui si disegna: i colori, poi la profondità e lo stampo.
pub type Formati = (Vec<VkFormat>, [VkFormat; 2]);
/// Quelli di una pipeline: li dice la parte di una passata, o la richiesta stessa.
pub unsafe fn formati(i: &VkGraphicsPipelineCreateInfo) -> Formati {
    let detti = attaccata::<VkPipelineRenderingCreateInfo>(i.pNext, VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO);
    match detti {
        _ if i.renderPass != 0 => {
            let p = di::<Passata>(i.renderPass);
            let (parte, formato) = (&p.parti[i.subpass as usize], |a: &u32| p.allegati.get(*a as usize).map_or(VK_FORMAT_UNDEFINED, |a| a.0));
            (parte.colori.iter().map(formato).collect(), [formato(&parte.fondo); 2])
        }
        Some(d) => (fila(d.pColorAttachmentFormats, d.colorAttachmentCount).to_vec(), [d.depthAttachmentFormat, d.stencilAttachmentFormat]),
        None => (Vec::new(), [VK_FORMAT_UNDEFINED; 2]),
    }
}
const PULISCE: VkAttachmentLoadOp = VK_ATTACHMENT_LOAD_OP_CLEAR;
/// Le due versioni della richiesta hanno gli stessi nomi.
macro_rules! passata {
    ($i:expr) => {{
        let i = &*$i;
        let parti = fila(i.pSubpasses, i.subpassCount).iter().map(|s| {
            let [colori, medie] = [s.pColorAttachments, s.pResolveAttachments].map(|a| fila(a, s.colorAttachmentCount).iter().map(|a| a.attachment).collect());
            Parte { colori, fondo: s.pDepthStencilAttachment.as_ref().map_or(VK_ATTACHMENT_UNUSED, |a| a.attachment), medie, primi: [VK_ATTACHMENT_UNUSED; 2] }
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
    for (s, p) in fila((*i).pSubpasses, (*i).subpassCount).iter().zip(&mut di::<Passata>(*p).parti) {
        if let Some(r) = attaccata::<VkSubpassDescriptionDepthStencilResolve>(s.pNext, VK_STRUCTURE_TYPE_SUBPASS_DESCRIPTION_DEPTH_STENCIL_RESOLVE) {
            let dove = r.pDepthStencilResolveAttachment.as_ref().map_or(VK_ATTACHMENT_UNUSED, |a| a.attachment);
            p.primi = [r.depthResolveMode, r.stencilResolveMode].map(|m| if m == VK_RESOLVE_MODE_NONE { VK_ATTACHMENT_UNUSED } else { dove });
        }
    }
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyRenderPass(_: VkDevice, p: VkRenderPass, _: Ali) {
    butta::<Passata>(p);
}
pub unsafe extern "system" fn vkGetRenderAreaGranularity(_: VkDevice, _: VkRenderPass, g: *mut VkExtent2D) {
    *g = VkExtent2D { width: 1, height: 1 };
}
pub unsafe extern "system" fn vkGetRenderingAreaGranularityKHR(d: VkDevice, _: *const VkRenderingAreaInfoKHR, g: *mut VkExtent2D) {
    vkGetRenderAreaGranularity(d, 0, g);
}

struct Quadro {
    /// Nessuna: le dice chi comincia la passata.
    viste: Vec<VkImageView>,
    lati: [u32; 2],
    strati: u32,
}
pub unsafe extern "system" fn vkCreateFramebuffer(_: VkDevice, i: *const VkFramebufferCreateInfo, _: Ali, q: *mut VkFramebuffer) -> VkResult {
    let i = &*i;
    let viste = if i.flags & VK_FRAMEBUFFER_CREATE_IMAGELESS_BIT != 0 { Vec::new() } else { fila(i.pAttachments, i.attachmentCount).to_vec() };
    *q = nuovo(Arc::new(Quadro { viste, lati: [i.width, i.height], strati: i.layers }));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyFramebuffer(_: VkDevice, q: VkFramebuffer, _: Ali) {
    butta::<Arc<Quadro>>(q);
}

/// Il disegno in corso.
pub struct Corso {
    colori: Vec<Option<Bersaglio>>,
    /// Profondità e stampo.
    fondo: [Option<Bersaglio>; 2],
    /// Chi ha tanti campioni, e dove ne va la media, o il primo.
    medie: Vec<[Bersaglio; 2]>,
    lati: [u32; 2],
    strati: u32,
    area: VkRect2D,
    /// I disegni ancora da mandare, e a che condizione si fanno.
    registro: Option<Registro>,
    se: Option<Se>,
    /// La passata con le sue immagini, e a che parte siamo.
    passata: Option<(VkRenderPass, Arc<Quadro>, usize)>,
    /// Le parole della memoria dove si disegna, e che cosa leggono i disegni da mandare.
    tratti: Vec<Tratto>,
    letti: Letti,
    /// La passata è finita, ma i suoi disegni aspettano: può darsi che riprenda. E se questi disegni l'hanno già vista riprendere.
    finita: bool,
    ripresa: bool,
}
impl Corso {
    fn nuovo(colori: Vec<Option<Bersaglio>>, fondo: [Option<Bersaglio>; 2], medie: Vec<[Bersaglio; 2]>, lati: [u32; 2], strati: u32, area: VkRect2D) -> Corso {
        let tratti = colori.iter().chain(&fondo).flatten().map(|b| [b.da as u64, b.da as u64 + b.fetta as u64 * (b.campioni * strati) as u64]).collect();
        Corso { colori, fondo, medie, lati, strati, area, registro: None, se: None, passata: None, tratti, letti: Letti::default(), finita: false, ripresa: false }
    }
    /// Un passo che legge e scrive quei pezzi si può fare prima dei disegni che aspettano?
    fn lascia_passare(&mut self, d: &Dispositivo, legge: Tratto, scrive: Tratto) -> bool {
        let tela = self.tratti.iter().any(|t| si_toccano(*t, legge) || si_toccano(*t, scrive));
        self.finita && self.aperto() && !tela && (scrive[0] == scrive[1] || !self.letti.toccano(d, &[scrive]))
    }
    /// Una passata dopo può continuare i disegni di questa? Deve disegnare nello stesso posto, e nessuno può leggere ciò che si disegna.
    fn riprende(&mut self, d: &Dispositivo, dopo: &Corso) -> bool {
        self.finita && self.aperto() && self.dove() == dopo.dove() && !self.letti.toccano(d, &self.tratti)
    }
    /// Ci sono disegni ancora da mandare?
    pub fn aperto(&self) -> bool {
        self.registro.is_some()
    }
    /// Dove disegna un programma: quanti campioni ha ogni pixel lo sa lui, anche quando di immagini non ce n'è.
    pub fn tela(&self, p: &Programma) -> Tela {
        Tela { lisci: p.lisci(), ..self.dove() }
    }
    fn dove(&self) -> Tela {
        let [fondo, stampo] = self.fondo.map(|b| b.map(|b| b.da));
        let passi = self.fondo[0].map_or(0, |b| b.t.passi);
        // Ogni immagine è grande almeno quanto il quadro.
        let ([larga, alta], mut lati) = (self.lati, [None; FOGLI]);
        lati.iter_mut().zip(&self.colori).for_each(|(l, b)| *l = b.map(|b| b.lati));
        lati[FOGLI - 1] = self.fondo[0].or(self.fondo[1]).map(|b| b.lati);
        let mut passi_strati = [0; 10];
        let tutte = self.colori.iter().enumerate().chain((8..).zip(&self.fondo));
        tutte.for_each(|(k, b)| passi_strati[k] = b.map_or(0, |b| b.fetta * b.campioni));
        Tela { larga, alta, lisci: 0, colori: self.colori.iter().map(|b| b.map_or(0, |b| b.da)).collect(), fondo, passi, stampo, lati, strati: self.strati, passi_strati }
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
        if let Some((mut r, se)) = self.corso.as_mut().and_then(|c| Some((c.registro.take()?, c.se))) {
            // Un registro finisce aspettando: chi viene dopo vede ciò che ha disegnato.
            r.chiudi();
            self.passi.extend(se.map(|se| Passo::Se { se, passi: 1 }));
            self.passi.push(Passo::Quadro(Arc::new(r)));
        }
        self.passi.append(&mut self.pronte);
    }
    /// Aggiunge un passo che legge e scrive solo quei pezzi di memoria: se ai disegni di una passata finita non importa va davanti a
    /// loro, che restano aperti.
    pub fn passa_davanti(&mut self, p: Passo, legge: Tratto, scrive: Tratto) {
        let d = self.d();
        if !self.corso.as_mut().is_some_and(|c| c.lascia_passare(d, legge, scrive)) {
            self.chiudi();
        }
        self.passi.push(p);
    }
    /// I passi che aggiunge `f` si fanno solo a quella condizione.
    pub fn solo_se(&mut self, se: Option<Se>, f: impl FnOnce(&mut Comandi)) {
        self.chiudi();
        let da = self.passi.len();
        f(self);
        if let Some(se) = se {
            self.passi.insert(da, Passo::Se { se, passi: self.passi.len() - da });
        }
    }
    /// Fa una cosa che ha senso solo dentro una passata. I comandi secondari non sanno in quale saranno: la mettono via.
    pub fn dentro(&mut self, f: impl Fn(&mut Comandi) + Send + Sync + 'static) {
        if self.corso.as_ref().is_some_and(|c| !c.finita) { f(self) } else { self.passi.push(Passo::Dentro(Arc::new(f))) }
    }
    pub fn disegna(&mut self, p: &Programma, d: &Disegno, i: Intorno) {
        let (qui, letto) = (self.d(), Letto::nuovo(d, &i));
        if self.corso.as_ref().is_some_and(|c| c.se != i.se || c.ripresa && letto.tocca(qui, &c.tratti)) {
            self.chiudi();
        }
        if let Some(c) = &mut self.corso {
            if c.registro.is_none() {
                (c.registro, c.se) = (Some(Registro::nuovo(c.tela(p), Misure::default())), i.se);
                (c.letti, c.ripresa) = (Letti::default(), false);
            }
            c.letti.aggiungi(letto);
            let r = c.registro.as_mut().unwrap();
            r.conta(i.pixel);
            r.salva(i.salva);
            r.disegna(p, d);
        }
    }
    /// Comincia una passata, dopo aver pulito ciò che c'è da pulire. Se è quella appena finita, i suoi disegni continuano.
    unsafe fn comincia(&mut self, dopo: Corso, pulisce: &[(Bersaglio, [u32; 4])]) {
        let d = self.d();
        if let Some(c) = self.corso.as_mut().filter(|_| pulisce.is_empty()) {
            if c.riprende(d, &dopo) {
                (c.medie, c.area, c.passata, c.finita, c.ripresa) = (dopo.medie, dopo.area, dopo.passata, false, true);
                return self.passi.push(Passo::Aspetta);
            }
        }
        self.passo(Passo::Aspetta);
        pulisce.iter().for_each(|(b, v)| self.riempi(b, [0, dopo.strati], dopo.area, *v));
        self.passo(Passo::Aspetta);
        self.corso = Some(dopo);
    }
    /// Una parte di una passata.
    unsafe fn parte(&mut self, p: VkRenderPass, quadro: Arc<Quadro>, area: VkRect2D, k: usize, pulisce: &[(Bersaglio, [u32; 4])]) {
        let parte = &di::<Passata>(p).parti[k];
        let vista = |a: u32| quadro.viste.get(a as usize).copied().unwrap_or(0);
        let colore = |a: &u32| bersaglio(vista(*a), VK_IMAGE_ASPECT_COLOR_BIT);
        let colori: Vec<_> = parte.colori.iter().map(colore).collect();
        let fondo = ASPETTI.map(|a| bersaglio(vista(parte.fondo), a));
        let primi = [0, 1].map(|k| Some([fondo[k]?, bersaglio(vista(parte.primi[k]), ASPETTI[k])?]));
        let medie = colori.iter().zip(&parte.medie).map(|(c, m)| Some([(*c)?, colore(m)?])).chain(primi).flatten().collect();
        let c = Corso::nuovo(colori, fondo, medie, quadro.lati, quadro.strati, area);
        self.comincia(Corso { passata: Some((p, quadro, k)), ..c }, pulisce);
    }
    /// Finisce una parte: chi ha tanti campioni ne lascia la media dove gli hanno detto.
    fn finisci(&mut self) {
        let Some(c) = &mut self.corso else { return };
        c.finita = true;
        let (medie, strati, area) = (std::mem::take(&mut c.medie), c.strati, c.area);
        if c.aperto() && medie.is_empty() {
            return;
        }
        self.passo(Passo::Aspetta);
        medie.iter().for_each(|[da, a]| self.unisci(da, a, strati, area));
        self.passo(Passo::Aspetta);
    }
}

pub unsafe extern "system" fn vkCmdBeginRenderPass(c: VkCommandBuffer, i: *const VkRenderPassBeginInfo, _: VkSubpassContents) {
    let (c, i) = (comandi(c), &*i);
    let (p, mut q) = (di::<Passata>(i.renderPass), di::<Arc<Quadro>>(i.framebuffer).clone());
    if let Some(v) = attaccata::<VkRenderPassAttachmentBeginInfo>(i.pNext, VK_STRUCTURE_TYPE_RENDER_PASS_ATTACHMENT_BEGIN_INFO).filter(|v| v.attachmentCount > 0) {
        q = Arc::new(Quadro { viste: fila(v.pAttachments, v.attachmentCount).to_vec(), ..*q });
    }
    let mut pulisce = Vec::new();
    for ((&(_, [colore, stampo]), v), &vista) in p.allegati.iter().zip(fila(i.pClearValues, i.clearValueCount)).zip(&q.viste) {
        let aspetti = [(colore, VK_IMAGE_ASPECT_COLOR_BIT), (colore, ASPETTI[0]), (stampo, ASPETTI[1])].into_iter().filter(|a| a.0);
        pulisce.extend(aspetti.filter_map(|(_, a)| bersaglio(vista, a)).map(|b| (b, pulito(&b, v))));
    }
    c.parte(i.renderPass, q, i.renderArea, 0, &pulisce);
}
pub unsafe extern "system" fn vkCmdBeginRenderPass2(c: VkCommandBuffer, i: *const VkRenderPassBeginInfo, _: *const VkSubpassBeginInfo) {
    vkCmdBeginRenderPass(c, i, 0);
}
pub unsafe extern "system" fn vkCmdNextSubpass(c: VkCommandBuffer, _: VkSubpassContents) {
    let c = comandi(c);
    let Some((area, (p, q, k))) = c.corso.as_ref().and_then(|c| Some((c.area, c.passata.clone()?))) else { return };
    c.finisci();
    c.parte(p, q, area, k + 1, &[]);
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

/// Una passata di una parte sola, detta tutta qui. Chi la sospende la riprende in altri comandi: si pulisce solo la prima volta, e si
/// fa la media solo l'ultima.
pub unsafe extern "system" fn vkCmdBeginRendering(c: VkCommandBuffer, i: *const VkRenderingInfo) {
    let (i, mut medie, mut pulisce) = (&*i, Vec::new(), Vec::new());
    let (riprende, sospende) = (i.flags & VK_RENDERING_RESUMING_BIT != 0, i.flags & VK_RENDERING_SUSPENDING_BIT != 0);
    let mut allega = |a: Option<&VkRenderingAttachmentInfo>, aspetto| {
        let (a, b) = (a?, bersaglio(a?.imageView, aspetto)?);
        if a.loadOp == PULISCE && !riprende {
            pulisce.push((b, pulito(&b, &a.clearValue)));
        }
        if a.resolveMode != VK_RESOLVE_MODE_NONE && !sospende {
            medie.extend(bersaglio(a.resolveImageView, aspetto).map(|m| [b, m]));
        }
        Some(b)
    };
    let colori = fila(i.pColorAttachments, i.colorAttachmentCount).iter().map(|a| allega(Some(a), VK_IMAGE_ASPECT_COLOR_BIT)).collect();
    let fondo = [allega(i.pDepthAttachment.as_ref(), ASPETTI[0]), allega(i.pStencilAttachment.as_ref(), ASPETTI[1])];
    let (o, e) = (i.renderArea.offset, i.renderArea.extent);
    comandi(c).comincia(Corso::nuovo(colori, fondo, medie, [o.x as u32 + e.width, o.y as u32 + e.height], i.layerCount, i.renderArea), &pulisce);
}
pub unsafe extern "system" fn vkCmdEndRendering(c: VkCommandBuffer) {
    comandi(c).finisci();
}

/// Pulisce dei rettangoli di ciò su cui si disegna.
pub unsafe extern "system" fn vkCmdClearAttachments(c: VkCommandBuffer, n: u32, a: *const VkClearAttachment, m: u32, r: *const VkClearRect) {
    let (c, a, r) = (comandi(c), fila(a, n).to_vec(), fila(r, m).to_vec());
    let se = c.intorno.se;
    c.dentro(move |c| {
        let Some((colori, fondo)) = c.corso.as_ref().map(|c| (c.colori.clone(), c.fondo)) else { return };
        c.solo_se(se, |c| {
            for a in &a {
                let colore = colori.get(a.colorAttachment as usize).copied().flatten();
                for b in [colore, fondo[0], fondo[1]].into_iter().flatten().filter(|b| b.aspetto & a.aspectMask != 0) {
                    r.iter().for_each(|r| c.riempi(&b, [r.baseArrayLayer, r.layerCount], r.rect, pulito(&b, &a.clearValue)));
                }
            }
        });
        c.passo(Passo::Aspetta);
    });
}
