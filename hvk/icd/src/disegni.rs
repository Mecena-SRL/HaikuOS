//! I disegni: le pipeline coi vertici e i pixel, ciò che l'app sceglie coi comandi, e i comandi che disegnano.
use crate::comandi::{comandi, Comandi, Passo};
use crate::immagini::{colori, piani};
use crate::istanza::Dispositivo;
use crate::legami::Disposizione;
use crate::memoria::Buffer;
use crate::passate::Passata;
use crate::programmi::{passo, Pipeline, Tenuto, Versioni};
use crate::vk::*;
use crate::{di, fila};
use h3d::formati::Formato;
use h3d::miscela::{Chi, Conto, Miscela, Peso, Uscita};
use h3d::programmi::{facce, Fila};
use h3d::quadro::{self, Misure, Registro, Scritto};
use hvk::calcolo::{Legami, Note};
use hvk::disegno::{Attributo, Disegno};
use hvk::modulo::Errore;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Memorie da cui un disegno prende i suoi vertici.
pub const FILE: usize = 32;

/// Ciò che vale per un disegno oltre ai programmi: lo dice la pipeline, o un comando.
#[derive(Clone, Default)]
pub struct Stato {
    fila: Fila,
    vista: [f32; 4],
    limiti: [f32; 2],
    forbici: [u32; 4],
    fisso: [f32; 4],
    butta: VkCullModeFlags,
    orario: bool,
    prova: bool,
    scrive: bool,
    confronto: u32,
    /// Byte da un vertice all'altro.
    pub passi: [u32; FILE],
}
/// Ciò che un comando può cambiare, e come si copia.
type Copia = fn(&mut Stato, &Stato);
const MOBILI: &[(VkDynamicState, Copia)] = &[
    (VK_DYNAMIC_STATE_VIEWPORT, |a, b| (a.vista, a.limiti) = (b.vista, b.limiti)),
    (VK_DYNAMIC_STATE_SCISSOR, |a, b| a.forbici = b.forbici),
    (VK_DYNAMIC_STATE_BLEND_CONSTANTS, |a, b| a.fisso = b.fisso),
];

pub struct Grafica {
    sorgente: Sorgente,
    pub versioni: Versioni<quadro::Programma>,
    stato: Stato,
    /// Ciò che della pipeline non conta, perché lo dicono i comandi.
    mobili: Vec<Copia>,
}
/// Ciò che serve per tradurre i programmi di un disegno.
struct Sorgente {
    vertici: Tenuto,
    pixel: Option<Tenuto>,
    legami: Arc<Legami>,
    attributi: BTreeMap<u32, Attributo>,
    uscite: Vec<Uscita>,
}
impl Sorgente {
    fn scrivi(&self, note: &Note) -> Result<Scritto, Errore> {
        let f = Disegno::nuovo(self.vertici.p(), self.pixel.as_ref().map(|p| p.p()), &self.legami, note, &self.attributi, self.uscite.len() as u32);
        // Un'immagine a cui nessuno dà un colore resta com'è.
        let uscite: Vec<_> = (0..).zip(&self.uscite).map(|(k, u)| if f.colora(k) { *u } else { Uscita { miscela: None, maschera: 0, ..*u } }).collect();
        let s = Scritto::nuovo(&f, &uscite);
        f.fatto().map(|_| s)
    }
}

fn peso(v: VkBlendFactor) -> Result<Peso, Errore> {
    use Chi::*;
    Ok(match v {
        VK_BLEND_FACTOR_ZERO => Peso::Zero,
        VK_BLEND_FACTOR_ONE => Peso::Uno,
        VK_BLEND_FACTOR_SRC_COLOR => Peso::Colore(Nuovo),
        VK_BLEND_FACTOR_ONE_MINUS_SRC_COLOR => Peso::MenoColore(Nuovo),
        VK_BLEND_FACTOR_DST_COLOR => Peso::Colore(Sotto),
        VK_BLEND_FACTOR_ONE_MINUS_DST_COLOR => Peso::MenoColore(Sotto),
        VK_BLEND_FACTOR_SRC_ALPHA => Peso::Alfa(Nuovo),
        VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA => Peso::MenoAlfa(Nuovo),
        VK_BLEND_FACTOR_DST_ALPHA => Peso::Alfa(Sotto),
        VK_BLEND_FACTOR_ONE_MINUS_DST_ALPHA => Peso::MenoAlfa(Sotto),
        VK_BLEND_FACTOR_CONSTANT_COLOR => Peso::Colore(Fisso),
        VK_BLEND_FACTOR_ONE_MINUS_CONSTANT_COLOR => Peso::MenoColore(Fisso),
        VK_BLEND_FACTOR_CONSTANT_ALPHA => Peso::Alfa(Fisso),
        VK_BLEND_FACTOR_ONE_MINUS_CONSTANT_ALPHA => Peso::MenoAlfa(Fisso),
        VK_BLEND_FACTOR_SRC_ALPHA_SATURATE => Peso::Satura,
        _ => return Err(Errore::Manca("un peso per mescolare", v as u32)),
    })
}
fn miscela(a: &VkPipelineColorBlendAttachmentState) -> Result<Option<Miscela>, Errore> {
    let voce = |da, a, come| {
        let conto = match come {
            VK_BLEND_OP_ADD => Conto::Somma,
            VK_BLEND_OP_SUBTRACT => Conto::Meno,
            VK_BLEND_OP_REVERSE_SUBTRACT => Conto::Contro,
            VK_BLEND_OP_MIN => Conto::Minimo,
            VK_BLEND_OP_MAX => Conto::Massimo,
            _ => return Err(Errore::Manca("un modo di mescolare", come as u32)),
        };
        Ok((peso(da)?, peso(a)?, conto))
    };
    let m = Miscela([voce(a.srcColorBlendFactor, a.dstColorBlendFactor, a.colorBlendOp)?, voce(a.srcAlphaBlendFactor, a.dstAlphaBlendFactor, a.alphaBlendOp)?]);
    // Chi copre del tutto non ha bisogno di sapere che cosa c'è sotto.
    Ok((a.blendEnable != 0 && m.0 != [(Peso::Uno, Peso::Zero, Conto::Somma); 2]).then_some(m))
}

pub unsafe extern "system" fn vkCreateGraphicsPipelines(d: VkDevice, _: VkPipelineCache, n: u32, i: *const VkGraphicsPipelineCreateInfo, _: crate::Ali, p: *mut VkPipeline) -> VkResult {
    let d = di::<Dispositivo>(d as u64);
    crate::programmi::tutte(i, n, p, |i| grafica(d, i).map(Pipeline::Disegno))
}
unsafe fn grafica(d: &Dispositivo, i: &VkGraphicsPipelineCreateInfo) -> Result<Grafica, Errore> {
    let mobili = i.pDynamicState.as_ref().map_or(&[][..], |m| fila(m.pDynamicStates, m.dynamicStateCount));
    let copie = mobili.iter().map(|m| MOBILI.iter().find(|q| q.0 == *m).map(|q| q.1).ok_or(Errore::Manca("uno stato che cambia", *m as u32))).collect::<Result<_, _>>()?;
    let mut s = Stato { limiti: [0.0, 1.0], ..Default::default() };

    // I vertici.
    let (v, a) = (&*i.pVertexInputState, &*i.pInputAssemblyState);
    s.fila = match a.topology {
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST => Fila::Sciolti,
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP => Fila::Striscia,
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_FAN => Fila::Ventaglio,
        t => return Err(Errore::Manca("un disegno fatto di", t as u32)),
    };
    let file = fila(v.pVertexBindingDescriptions, v.vertexBindingDescriptionCount);
    file.iter().for_each(|f| s.passi[f.binding as usize] = f.stride);
    let mut attributi = BTreeMap::new();
    for a in fila(v.pVertexAttributeDescriptions, v.vertexAttributeDescriptionCount) {
        let (t, numeri) = colori(a.format).ok_or(Errore::Manca("un formato di vertici", a.format as u32))?;
        let istanze = file.iter().any(|f| f.binding == a.binding && f.inputRate == VK_VERTEX_INPUT_RATE_INSTANCE).then_some(1);
        attributi.insert(a.location, Attributo { fila: a.binding, da: a.offset, formato: t.f, sciolto: numeri.ends_with("SCALED"), istanze });
    }

    // Dove cadono, e quali si vedono.
    let r = &*i.pRasterizationState;
    (s.butta, s.orario) = (r.cullMode, r.frontFace == VK_FRONT_FACE_CLOCKWISE);
    if let Some(v) = i.pViewportState.as_ref() {
        v.pViewports.as_ref().into_iter().for_each(|v| s.vista(v));
        v.pScissors.as_ref().into_iter().for_each(|v| s.forbici(v));
    }
    if let Some(p) = i.pDepthStencilState.as_ref() {
        (s.prova, s.scrive, s.confronto) = (p.depthTestEnable != 0, p.depthWriteEnable != 0, p.depthCompareOp as u32);
        if p.stencilTestEnable != 0 {
            crate::dire(|| "stampo".into());
        }
    }

    // I colori.
    let passata = di::<Passata>(i.renderPass);
    let mut uscite = Vec::new();
    if let Some(c) = i.pColorBlendState.as_ref() {
        s.fisso = c.blendConstants;
        for (k, a) in fila(c.pAttachments, c.attachmentCount).iter().enumerate() {
            let t = piani(passata.formato(i.subpass, k)).first().map(|t| t.1);
            uscite.push(Uscita { formato: t.map_or(Formato::RGBA8, |t| t.f), miscela: miscela(a)?, maschera: if t.is_some() { a.colorWriteMask as u8 } else { 0 } });
        }
    }

    // I programmi.
    let fasi = fila(i.pStages, i.stageCount);
    if let Some(f) = fasi.iter().find(|f| !matches!(f.stage, VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT)) {
        return Err(Errore::Manca("un programma per", f.stage));
    }
    let fase = |q| fasi.iter().find(|f| f.stage == q).map(|f| passo(f)).transpose();
    let vertici = fase(VK_SHADER_STAGE_VERTEX_BIT)?.ok_or(Errore::Rotto("un disegno senza vertici"))?;
    let sorgente = Sorgente { vertici, pixel: fase(VK_SHADER_STAGE_FRAGMENT_BIT)?, legami: di::<Disposizione>(i.layout).legami.clone(), attributi, uscite };
    let note = Note::default();
    let scritto = sorgente.scrivi(&note)?;
    Ok(Grafica { sorgente, versioni: Versioni::nuove(note, || traduci(d, &scritto))?, stato: s, mobili: copie })
}
fn traduci(d: &Dispositivo, s: &Scritto) -> Result<quadro::Programma, Errore> {
    s.traduci(&mut d.gpu.clone()).map_err(|_| Errore::Grande)
}

// ---- Ciò che si sceglie coi comandi.

impl Stato {
    /// Quello di una pipeline, con ciò che i comandi hanno già detto.
    pub fn prendi(&mut self, g: &Grafica) {
        let prima = std::mem::replace(self, g.stato.clone());
        g.mobili.iter().for_each(|m| m(self, &prima));
    }
    fn vista(&mut self, v: &VkViewport) {
        (self.vista, self.limiti) = ([v.x, v.y, v.width, v.height], [v.minDepth, v.maxDepth]);
    }
    fn forbici(&mut self, r: &VkRect2D) {
        self.forbici = [r.offset.x as u32, r.offset.y as u32, r.extent.width, r.extent.height];
    }
}
pub unsafe extern "system" fn vkCmdSetViewport(c: VkCommandBuffer, _: u32, _: u32, v: *const VkViewport) {
    comandi(c).stato.vista(&*v);
}
pub unsafe extern "system" fn vkCmdSetScissor(c: VkCommandBuffer, _: u32, _: u32, r: *const VkRect2D) {
    comandi(c).stato.forbici(&*r);
}
pub unsafe extern "system" fn vkCmdSetBlendConstants(c: VkCommandBuffer, v: *const [f32; 4]) {
    comandi(c).stato.fisso = *v;
}
pub unsafe extern "system" fn vkCmdBindVertexBuffers(c: VkCommandBuffer, da: u32, n: u32, b: *const VkBuffer, a: *const VkDeviceSize) {
    for (k, (&b, &a)) in (da as usize..).zip(fila(b, n).iter().zip(fila(a, n))) {
        let file = [b].into_iter().filter(|b| *b != 0).map(|b| di::<Buffer>(b)).map(|b| [(b.da + a) as u32, (b.lungo - a) as u32]).next();
        comandi(c).vertici(k, file.unwrap_or([0; 2]));
    }
}
pub unsafe extern "system" fn vkCmdBindIndexBuffer(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize, tipo: VkIndexType) {
    let larghi = match tipo {
        VK_INDEX_TYPE_UINT16 => 2,
        VK_INDEX_TYPE_UINT8_EXT => 1,
        _ => 4,
    };
    comandi(c).indici = ((di::<Buffer>(b).da + da) as u32, larghi);
}

// ---- Disegnare.

impl Comandi {
    /// Un disegno con tutto ciò che è legato adesso; mancano solo i numeri dei vertici.
    fn modello(&mut self) -> Option<(&'static quadro::Programma, quadro::Disegno)> {
        let g = self.grafica()?;
        let p = self.versione(0, |d, gruppi| g.versioni.scegli(d, gruppi, |note| traduci(d, &g.sorgente.scrivi(note)?)))?;
        let costanti = self.tavola(0);
        let s = &self.stato;
        let d = quadro::Disegno {
            fila: s.fila,
            costanti,
            vista: s.vista,
            limiti: s.limiti,
            forbici: s.forbici,
            facce: facce(s.butta & VK_CULL_MODE_FRONT_BIT != 0, s.butta & VK_CULL_MODE_BACK_BIT != 0, s.orario),
            passa: if s.prova { s.confronto } else { 7 },
            scrive: s.prova && s.scrive,
            fisso: s.fisso,
            ..Default::default()
        };
        Some((p, d))
    }
}
/// Ciò che dice un comando di disegno, nell'ordine in cui sta in memoria.
fn con_vertici(d: &quadro::Disegno, [quanti, istanze, primo, prima]: [u32; 4]) -> quadro::Disegno {
    quadro::Disegno { triangoli: d.fila.triangoli(quanti), istanze, prima_istanza: prima, vertice: primo as i32, ..d.clone() }
}
fn con_indici(d: &quadro::Disegno, (da, larghi): (u32, u32), [quanti, istanze, primo, piu, prima]: [u32; 5]) -> quadro::Disegno {
    quadro::Disegno { indici: Some((da + primo * larghi, larghi)), ..con_vertici(d, [quanti, istanze, piu, prima]) }
}
pub unsafe extern "system" fn vkCmdDraw(c: VkCommandBuffer, quanti: u32, istanze: u32, primo: u32, prima: u32) {
    let c = comandi(c);
    if let Some((p, d)) = c.modello() {
        let d = con_vertici(&d, [quanti, istanze, primo, prima]);
        c.dentro(move |c| c.disegna(p, &d));
    }
}
pub unsafe extern "system" fn vkCmdDrawIndexed(c: VkCommandBuffer, quanti: u32, istanze: u32, primo: u32, piu: i32, prima: u32) {
    let c = comandi(c);
    if let Some((p, d)) = c.modello() {
        let d = con_indici(&d, c.indici, [quanti, istanze, primo, piu as u32, prima]);
        c.dentro(move |c| c.disegna(p, &d));
    }
}
/// I numeri li dice la memoria, quando tocca a loro: `n` disegni, o quanti ne dice un'altra parola.
unsafe fn da_memoria(c: VkCommandBuffer, b: VkBuffer, da: u64, n: u32, conta: Option<(VkBuffer, u64)>, passo: u32, indici: bool) {
    let c = comandi(c);
    let Some((p, modello)) = c.modello() else { return };
    let (da, conta, indici) = (((di::<Buffer>(b).da + da) / 4) as u32, conta.map(|(b, a)| ((di::<Buffer>(b).da + a) / 4) as u32), indici.then_some(c.indici));
    c.dentro(move |c| {
        let Some((tela, modello)) = c.corso.as_ref().map(|c| (c.tela(), c.limita(&modello))) else { return };
        c.passo(Passo::Ospite(Arc::new(move |d| {
            let mut r = Registro::nuovo(tela.clone(), Misure::default());
            let numeri = |k: u32| *(d.parole(da + k * (passo / 4), 5).as_ptr() as *const [u32; 5]);
            for k in 0..conta.map_or(n, |q| d.parole(q, 1)[0].min(n)) {
                let [a, b, c, e, _] = numeri(k);
                let dis = indici.map_or_else(|| con_vertici(&modello, [a, b, c, e]), |i| con_indici(&modello, i, numeri(k)));
                r.disegna(p, &quadro::Disegno { numero: k, ..dis });
            }
            r.chiudi();
            d.disegna(&r);
        })));
    });
}
pub unsafe extern "system" fn vkCmdDrawIndirect(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize, n: u32, passo: u32) {
    da_memoria(c, b, da, n, None, passo, false);
}
pub unsafe extern "system" fn vkCmdDrawIndexedIndirect(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize, n: u32, passo: u32) {
    da_memoria(c, b, da, n, None, passo, true);
}
pub unsafe extern "system" fn vkCmdDrawIndirectCount(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize, q: VkBuffer, a: VkDeviceSize, n: u32, passo: u32) {
    da_memoria(c, b, da, n, Some((q, a)), passo, false);
}
pub unsafe extern "system" fn vkCmdDrawIndexedIndirectCount(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize, q: VkBuffer, a: VkDeviceSize, n: u32, passo: u32) {
    da_memoria(c, b, da, n, Some((q, a)), passo, true);
}
