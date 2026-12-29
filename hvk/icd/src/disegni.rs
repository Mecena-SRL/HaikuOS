//! I disegni: le pipeline coi vertici e i pixel, ciò che l'app sceglie coi comandi, e i comandi che disegnano.
use crate::comandi::{comandi, Comandi, Intorno};
use crate::davanti::Letture;
use crate::immagini::{colori, piani};
use crate::istanza::Dispositivo;
use crate::legami::Disposizione;
use crate::memoria::Buffer;
use crate::passate::formati;
use crate::programmi::{passo, Pipeline, Tenuto, Versioni};
use crate::vk::*;
use crate::{attaccata, di, fila};
use h3d::formati::Formato;
use h3d::miscela::{Chi, Conto, Miscela, Peso, Uscita};
use h3d::programmi::{facce, Fila, Forma, Geometria, Linea, Modo, Stampo, Tipo};
use h3d::quadro::{self, Misure, Registro, Riquadro, Scritto, RIQUADRI};
use haiku_gpu::hal::Gpu;
use hvk::calcolo::{Legami, Note, GRUPPI};
use hvk::disegno::{Attributo, Disegno};
use hvk::modulo::Errore;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Memorie da cui un disegno prende i suoi vertici.
pub const FILE: usize = 32;

/// Ciò che vale per un disegno oltre ai programmi: lo dice la pipeline, o un comando.
#[derive(Clone, Default)]
pub struct Stato {
    fila: Fila,
    riparte: bool,
    /// Un triangolo può essere solo i suoi lati, o i suoi angoli. Quanto è larga una linea.
    riempi: Forma,
    larga: f32,
    /// Dove finisce ciò che si disegna, e quanti ce ne sono fra cui un programma può scegliere.
    riquadri: [Riquadro; RIQUADRI],
    quanti: u32,
    fisso: [f32; 4],
    butta: VkCullModeFlags,
    orario: bool,
    prova: bool,
    scrive: bool,
    confronto: u32,
    /// Fuori dai limiti della profondità ci si ferma, o ci si taglia: se nessuno lo dice, chi si ferma non si taglia. Dove comincia
    /// la profondità: da 0, o da -1. E di quanto la si sposta.
    ferma: bool,
    taglia: Option<bool>,
    simmetrica: bool,
    spinge: bool,
    spinta: [f32; 3],
    /// I tratti di una linea ([`quadro::Disegno::tratti`]), come si fa, e se di una figura parla l'ultimo vertice.
    tratti: u32,
    linea: Linea,
    ultimo: bool,
    /// Lo stampo di chi si vede davanti e di chi si vede da dietro.
    timbra: bool,
    stampo: [Stampo; 2],
    /// Quante volte raddoppiano i campioni di un pixel, quali si usano, se l'alfa ne copre solo una parte, e se poi diventa 1.
    lisci: u8,
    campioni: u32,
    alfa: bool,
    piena: bool,
    colori: [Colore; 8],
    /// Un'operazione fra bit al posto delle miscele, col suo nome in Vulkan.
    bit: (bool, VkLogicOp),
    /// Non si disegna niente: contano solo le memorie in cui scrive il programma dei vertici.
    nulla: bool,
    /// Byte da un vertice all'altro.
    pub passi: [u32; FILE],
}
/// Come si mescola su un'immagine, e quali valori se ne scrivono.
#[derive(Clone, Copy)]
struct Colore {
    sfuma: bool,
    voci: Voci,
    maschera: u8,
}
type Voci = [(Peso, Peso, Conto); 2];
/// Chi copre del tutto non ha bisogno di sapere che cosa c'è sotto.
const COPRE: Voci = [(Peso::Uno, Peso::Zero, Conto::Somma); 2];
impl Default for Colore {
    fn default() -> Self {
        Colore { sfuma: false, voci: COPRE, maschera: 15 }
    }
}
/// Ciò che un comando può cambiare, e come si copia.
type Copia = fn(&mut Stato, &Stato);
const MOBILI: &[(VkDynamicState, Copia)] = &[
    (VK_DYNAMIC_STATE_VIEWPORT, viste),
    (VK_DYNAMIC_STATE_SCISSOR, forbici),
    (VK_DYNAMIC_STATE_BLEND_CONSTANTS, |a, b| a.fisso = b.fisso),
    (VK_DYNAMIC_STATE_DEPTH_BIAS, |a, b| a.spinta = b.spinta),
    (VK_DYNAMIC_STATE_STENCIL_COMPARE_MASK, |a, b| facce_di(a, b, |a, b| a.guarda = b.guarda)),
    (VK_DYNAMIC_STATE_STENCIL_WRITE_MASK, |a, b| facce_di(a, b, |a, b| a.scrive = b.scrive)),
    (VK_DYNAMIC_STATE_STENCIL_REFERENCE, |a, b| facce_di(a, b, |a, b| a.valore = b.valore)),
    (VK_DYNAMIC_STATE_LINE_WIDTH, |a, b| a.larga = b.larga),
    (VK_DYNAMIC_STATE_LINE_STIPPLE_EXT, |a, b| a.tratti = b.tratti),
    (VK_DYNAMIC_STATE_VIEWPORT_WITH_COUNT, |a, b| {
        a.quanti = b.quanti;
        viste(a, b);
    }),
    (VK_DYNAMIC_STATE_SCISSOR_WITH_COUNT, forbici),
    (VK_DYNAMIC_STATE_CULL_MODE, |a, b| a.butta = b.butta),
    (VK_DYNAMIC_STATE_FRONT_FACE, |a, b| a.orario = b.orario),
    (VK_DYNAMIC_STATE_PRIMITIVE_TOPOLOGY, |a, b| a.fila = b.fila),
    (VK_DYNAMIC_STATE_PRIMITIVE_RESTART_ENABLE, |a, b| a.riparte = b.riparte),
    (VK_DYNAMIC_STATE_VERTEX_INPUT_BINDING_STRIDE, |a, b| a.passi = b.passi),
    (VK_DYNAMIC_STATE_DEPTH_TEST_ENABLE, |a, b| a.prova = b.prova),
    (VK_DYNAMIC_STATE_DEPTH_WRITE_ENABLE, |a, b| a.scrive = b.scrive),
    (VK_DYNAMIC_STATE_DEPTH_COMPARE_OP, |a, b| a.confronto = b.confronto),
    (VK_DYNAMIC_STATE_DEPTH_BIAS_ENABLE, |a, b| a.spinge = b.spinge),
    (VK_DYNAMIC_STATE_STENCIL_TEST_ENABLE, |a, b| a.timbra = b.timbra),
    (VK_DYNAMIC_STATE_STENCIL_OP, |a, b| facce_di(a, b, |a, b| (a.passa, a.mosse) = (b.passa, b.mosse))),
    (VK_DYNAMIC_STATE_RASTERIZER_DISCARD_ENABLE, |a, b| a.nulla = b.nulla),
    // La profondità fra due valori non la offriamo.
    (VK_DYNAMIC_STATE_DEPTH_BOUNDS, |_, _| {}),
    (VK_DYNAMIC_STATE_DEPTH_BOUNDS_TEST_ENABLE, |_, _| {}),
    (VK_DYNAMIC_STATE_DEPTH_CLAMP_ENABLE_EXT, |a, b| a.ferma = b.ferma),
    (VK_DYNAMIC_STATE_DEPTH_CLIP_ENABLE_EXT, |a, b| a.taglia = b.taglia),
];
/// Lo stesso, per ciò che sta scritto nei programmi ([`Veste`]).
const SCRITTI: &[(VkDynamicState, Copia)] = &[
    (VK_DYNAMIC_STATE_DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT, |a, b| a.simmetrica = b.simmetrica),
    (VK_DYNAMIC_STATE_POLYGON_MODE_EXT, |a, b| a.riempi = b.riempi),
    (VK_DYNAMIC_STATE_PROVOKING_VERTEX_MODE_EXT, |a, b| a.ultimo = b.ultimo),
    (VK_DYNAMIC_STATE_LINE_RASTERIZATION_MODE_EXT, |a, b| a.linea.tipo = b.linea.tipo),
    (VK_DYNAMIC_STATE_LINE_STIPPLE_ENABLE_EXT, |a, b| a.linea.tratti = b.linea.tratti),
    (VK_DYNAMIC_STATE_RASTERIZATION_SAMPLES_EXT, |a, b| a.lisci = b.lisci),
    (VK_DYNAMIC_STATE_SAMPLE_MASK_EXT, |a, b| a.campioni = b.campioni),
    (VK_DYNAMIC_STATE_ALPHA_TO_COVERAGE_ENABLE_EXT, |a, b| a.alfa = b.alfa),
    (VK_DYNAMIC_STATE_ALPHA_TO_ONE_ENABLE_EXT, |a, b| a.piena = b.piena),
    (VK_DYNAMIC_STATE_LOGIC_OP_ENABLE_EXT, |a, b| a.bit.0 = b.bit.0),
    (VK_DYNAMIC_STATE_LOGIC_OP_EXT, |a, b| a.bit.1 = b.bit.1),
    (VK_DYNAMIC_STATE_COLOR_BLEND_ENABLE_EXT, |a, b| colori_di(a, b, |a, b| a.sfuma = b.sfuma)),
    (VK_DYNAMIC_STATE_COLOR_BLEND_EQUATION_EXT, |a, b| colori_di(a, b, |a, b| a.voci = b.voci)),
    (VK_DYNAMIC_STATE_COLOR_WRITE_MASK_EXT, |a, b| colori_di(a, b, |a, b| a.maschera = b.maschera)),
];
fn viste(a: &mut Stato, b: &Stato) {
    a.riquadri.iter_mut().zip(&b.riquadri).for_each(|(a, b)| (a.dove, a.limiti) = (b.dove, b.limiti));
}
fn forbici(a: &mut Stato, b: &Stato) {
    a.riquadri.iter_mut().zip(&b.riquadri).for_each(|(a, b)| a.forbici = b.forbici);
}
fn colori_di(a: &mut Stato, b: &Stato, f: impl Fn(&mut Colore, &Colore)) {
    a.colori.iter_mut().zip(&b.colori).for_each(|(a, b)| f(a, b));
}
fn facce_di(a: &mut Stato, b: &Stato, f: impl Fn(&mut Stampo, &Stampo)) {
    a.stampo.iter_mut().zip(&b.stampo).for_each(|(a, b)| f(a, b));
}

pub struct Grafica {
    sorgente: Sorgente,
    letture: Option<Letture>,
    /// I programmi per ogni veste in cui li si è voluti: stanno fermi nella loro scatola finché c'è la pipeline.
    vestiti: Mutex<Vec<Box<Vestito>>>,
    stato: Stato,
    /// Ciò che della pipeline non conta, perché lo dicono i comandi.
    mobili: Vec<Copia>,
}
/// Ciò che serve per tradurre i programmi di un disegno.
struct Sorgente {
    vertici: Tenuto,
    /// Chi da ogni figura ne crea altre.
    geometria: Option<(Tenuto, Geometria)>,
    pixel: Option<Tenuto>,
    legami: Arc<Legami>,
    attributi: BTreeMap<u32, Attributo>,
    /// Come sono fatte le immagini su cui si disegna: i colori, se la profondità è a 16 bit, e se c'è uno stampo da guardare.
    formati: Vec<Option<Formato>>,
    passi: u8,
    stampo: bool,
    /// I vertici hanno qualcosa da salvare in memoria.
    salva: bool,
    /// Per quale parte dei campioni il pixel si colora da capo, almeno.
    ogni: f32,
}
/// Ciò che di un disegno sta scritto nei suoi programmi: se un comando lo cambia, ne servono altri.
#[derive(PartialEq)]
struct Veste {
    modo: Modo,
    uscite: Vec<Uscita>,
    punti: bool,
    simmetrica: bool,
}
struct Vestito {
    veste: Veste,
    ordine: bool,
    /// Le prime contano i pixel che passano: servono solo a chi colora in ordine. Niente, se non si traduce.
    versioni: Option<[Versioni<quadro::Programma>; 2]>,
}
impl Sorgente {
    fn scrivi(&self, v: &Veste, note: &Note, conta: bool) -> Result<Scritto, Errore> {
        let (geometria, pixel) = (self.geometria.as_ref().map(|g| (g.0.p(), g.1)), self.pixel.as_ref().map(|p| p.p()));
        let mut f = Disegno::nuovo(self.vertici.p(), geometria, pixel, &self.legami, note, &self.attributi, v.uscite.len() as u32, v.punti);
        f.simmetrica = v.simmetrica;
        // Un'immagine a cui nessuno dà un colore resta com'è.
        let uscite: Vec<_> = (0..).zip(&v.uscite).map(|(k, u)| if f.colora(k) { *u } else { Uscita { miscela: None, maschera: 0, ..*u } }).collect();
        let s = Scritto::nuovo(&f, &uscite, Modo { conta, ..v.modo });
        f.fatto().map(|_| s)
    }
    fn vesti(&self, d: &Dispositivo, veste: Veste) -> Result<Vestito, (Veste, Errore)> {
        let note = Note::default();
        let fatto = self.scrivi(&veste, &note, false).and_then(|s| Ok((s.ordine(), Versioni::nuove(note, || traduci(d, &s))?)));
        match fatto {
            Ok((ordine, v)) => Ok(Vestito { veste, ordine, versioni: Some([v.altre(), v]) }),
            Err(e) => Err((veste, e)),
        }
    }
}
impl Grafica {
    /// Il programma per come si disegna adesso, per ciò che si conta e si salva, e per le immagini legate.
    pub fn scegli(&self, d: &Dispositivo, s: &Stato, i: &Intorno, gruppi: &[u32; GRUPPI as usize]) -> Option<&quadro::Programma> {
        let veste = s.veste(&self.sorgente, i.salva.memorie.is_some());
        let mut vestiti = self.vestiti.lock().unwrap();
        let k = vestiti.iter().position(|v| v.veste == veste).unwrap_or_else(|| {
            let v = self.sorgente.vesti(d, veste).unwrap_or_else(|(veste, e)| {
                crate::dire(|| format!("programma non tradotto: {e:?}"));
                Vestito { veste, ordine: false, versioni: None }
            });
            vestiti.push(Box::new(v));
            vestiti.len() - 1
        });
        // SAFETY: nessuno la sposta e nessuno la cambia.
        let v = unsafe { &*(&raw const *vestiti[k]) };
        drop(vestiti);
        let conta = i.pixel.is_some() && v.ordine;
        v.versioni.as_ref()?[!conta as usize].scegli(d, gruppi, |note| traduci(d, &self.sorgente.scrivi(&v.veste, note, conta)?))
    }
    pub fn libera(self, gpu: &mut dyn Gpu) {
        self.vestiti.into_inner().unwrap().into_iter().filter_map(|v| v.versioni).flatten().for_each(|v| v.libera(|p| p.libera(gpu)));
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
        VK_BLEND_FACTOR_SRC1_COLOR => Peso::Colore(Secondo),
        VK_BLEND_FACTOR_ONE_MINUS_SRC1_COLOR => Peso::MenoColore(Secondo),
        VK_BLEND_FACTOR_SRC1_ALPHA => Peso::Alfa(Secondo),
        VK_BLEND_FACTOR_ONE_MINUS_SRC1_ALPHA => Peso::MenoAlfa(Secondo),
        _ => return Err(Errore::Manca("un peso per mescolare", v as u32)),
    })
}
fn voci(a: &VkColorBlendEquationEXT) -> Result<Voci, Errore> {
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
    Ok([voce(a.srcColorBlendFactor, a.dstColorBlendFactor, a.colorBlendOp)?, voce(a.srcAlphaBlendFactor, a.dstAlphaBlendFactor, a.alphaBlendOp)?])
}
fn riempi(m: VkPolygonMode) -> Forma {
    match m {
        VK_POLYGON_MODE_POINT => Forma::Punti,
        VK_POLYGON_MODE_LINE => Forma::Linee,
        _ => Forma::Triangoli,
    }
}
fn tipo_di(m: VkLineRasterizationModeEXT) -> Tipo {
    match m {
        VK_LINE_RASTERIZATION_MODE_BRESENHAM_EXT => Tipo::Gradini,
        VK_LINE_RASTERIZATION_MODE_RECTANGULAR_SMOOTH_EXT => Tipo::Sfumata,
        _ => Tipo::Dritta,
    }
}
/// Una parte della richiesta, che può mancare se tutto ciò che dice lo dicono i comandi.
unsafe fn forse<T: Copy>(p: *const T) -> T {
    // SAFETY: sono solo numeri e puntatori.
    p.as_ref().copied().unwrap_or_else(|| std::mem::zeroed())
}

pub unsafe extern "system" fn vkCreateGraphicsPipelines(d: VkDevice, _: VkPipelineCache, n: u32, i: *const VkGraphicsPipelineCreateInfo, _: crate::Ali, p: *mut VkPipeline) -> VkResult {
    let d = di::<Dispositivo>(d as u64);
    crate::programmi::tutte(i, n, p, |i| i.flags, |i| grafica(d, i).map(Pipeline::Disegno))
}
unsafe fn grafica(d: &Dispositivo, i: &VkGraphicsPipelineCreateInfo) -> Result<Grafica, Errore> {
    let mobili = i.pDynamicState.as_ref().map_or(&[][..], |m| fila(m.pDynamicStates, m.dynamicStateCount));
    let copie = mobili.iter().map(|m| MOBILI.iter().chain(SCRITTI).find(|q| q.0 == *m).map(|q| q.1).ok_or(Errore::Manca("uno stato che cambia", *m as u32))).collect::<Result<_, _>>()?;
    let cambia = |quale| mobili.contains(&quale);
    let mut s = Stato { riquadri: [Riquadro { limiti: [0.0, 1.0], ..Default::default() }; RIQUADRI], ..Default::default() };

    // I vertici.
    let (v, a) = (&*i.pVertexInputState, forse(i.pInputAssemblyState));
    s.fila = in_fila(a.topology).ok_or(Errore::Manca("un disegno fatto di", a.topology as u32))?;
    s.riparte = a.primitiveRestartEnable != 0;
    let file = fila(v.pVertexBindingDescriptions, v.vertexBindingDescriptionCount);
    file.iter().for_each(|f| s.passi[f.binding as usize] = f.stride);
    let ogni = attaccata::<VkPipelineVertexInputDivisorStateCreateInfoEXT>(v.pNext, VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO_EXT);
    let ogni = ogni.map_or(&[][..], |o| fila(o.pVertexBindingDivisors, o.vertexBindingDivisorCount));
    let mut attributi = BTreeMap::new();
    for a in fila(v.pVertexAttributeDescriptions, v.vertexAttributeDescriptionCount) {
        let (t, numeri) = colori(a.format).ok_or(Errore::Manca("un formato di vertici", a.format as u32))?;
        let istanze = file.iter().any(|f| f.binding == a.binding && f.inputRate == VK_VERTEX_INPUT_RATE_INSTANCE).then(|| ogni.iter().find(|o| o.binding == a.binding).map_or(1, |o| o.divisor));
        attributi.insert(a.location, Attributo { fila: a.binding, da: a.offset, formato: t.f, sciolto: numeri.ends_with("SCALED"), istanze });
    }

    // Dove cadono, e quali si vedono.
    let r = forse(i.pRasterizationState);
    (s.butta, s.orario, s.ferma) = (r.cullMode, r.frontFace == VK_FRONT_FACE_CLOCKWISE, r.depthClampEnable != 0);
    let taglia = attaccata::<VkPipelineRasterizationDepthClipStateCreateInfoEXT>(r.pNext, VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_DEPTH_CLIP_STATE_CREATE_INFO_EXT);
    s.taglia = taglia.map(|t| t.depthClipEnable != 0);
    (s.spinge, s.spinta) = (r.depthBiasEnable != 0, [r.depthBiasConstantFactor, r.depthBiasSlopeFactor, r.depthBiasClamp]);
    (s.larga, s.riempi) = (r.lineWidth, riempi(r.polygonMode));
    let ultimo = attaccata::<VkPipelineRasterizationProvokingVertexStateCreateInfoEXT>(r.pNext, VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_PROVOKING_VERTEX_STATE_CREATE_INFO_EXT);
    s.ultimo = ultimo.is_some_and(|u| u.provokingVertexMode == VK_PROVOKING_VERTEX_MODE_LAST_VERTEX_EXT);
    if let Some(l) = attaccata::<VkPipelineRasterizationLineStateCreateInfoEXT>(r.pNext, VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_LINE_STATE_CREATE_INFO_EXT) {
        s.linea = Linea { tipo: tipo_di(l.lineRasterizationMode), tratti: l.stippledLineEnable != 0 };
        s.tratti(l.lineStippleFactor, l.lineStipplePattern);
    }
    // Senza pixel, ciò che segue può non esserci: non si guarda nemmeno.
    s.nulla = r.rasterizerDiscardEnable != 0 && !cambia(VK_DYNAMIC_STATE_RASTERIZER_DISCARD_ENABLE);
    if let Some(v) = i.pViewportState.as_ref().filter(|_| !s.nulla) {
        s.viste(0, fila(v.pViewports, v.viewportCount));
        s.forbici(0, fila(v.pScissors, v.scissorCount));
        s.quanti = v.viewportCount;
    }
    let vista = i.pViewportState.as_ref().filter(|_| !s.nulla).map_or(std::ptr::null(), |v| v.pNext);
    let simmetrica = attaccata::<VkPipelineViewportDepthClipControlCreateInfoEXT>(vista, VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_DEPTH_CLIP_CONTROL_CREATE_INFO_EXT);
    s.simmetrica = simmetrica.is_some_and(|v| v.negativeOneToOne != 0);

    // Le immagini su cui si disegna.
    let (colorate, fondi) = formati(i);
    let c_e = [(0, VK_IMAGE_ASPECT_DEPTH_BIT), (1, VK_IMAGE_ASPECT_STENCIL_BIT)].map(|(k, a)| piani(fondi[k]).into_iter().find(|p| p.0 == a).filter(|_| !s.nulla));
    let (passi, mut ogni) = (c_e[0].as_ref().map_or(0, |p| p.1.passi), 0.0);
    s.campioni = !0;
    if let Some(m) = i.pMultisampleState.as_ref().filter(|_| !s.nulla) {
        (s.lisci, s.alfa, s.piena) = (m.rasterizationSamples.trailing_zeros() as u8, m.alphaToCoverageEnable != 0, m.alphaToOneEnable != 0);
        s.campioni = m.pSampleMask.as_ref().copied().unwrap_or(!0);
        ogni = if m.sampleShadingEnable != 0 { m.minSampleShading } else { 0.0 };
    }
    if let Some(p) = i.pDepthStencilState.as_ref().filter(|_| !s.nulla) {
        (s.prova, s.scrive, s.confronto) = (p.depthTestEnable != 0, p.depthWriteEnable != 0, p.depthCompareOp as u32);
        s.timbra = p.stencilTestEnable != 0;
        s.stampo = [p.front, p.back].map(|o| {
            let mosse = [o.failOp, o.depthFailOp, o.passOp].map(|m| m as u32);
            Stampo { passa: o.compareOp as u32, valore: o.reference, guarda: o.compareMask, scrive: o.writeMask, mosse }
        });
    }
    let stampo = c_e[1].is_some() && (s.timbra || cambia(VK_DYNAMIC_STATE_STENCIL_TEST_ENABLE));
    if let Some(c) = i.pColorBlendState.as_ref().filter(|_| !s.nulla) {
        (s.fisso, s.bit) = (c.blendConstants, (c.logicOpEnable != 0, c.logicOp));
        for (q, a) in s.colori.iter_mut().zip(fila(c.pAttachments, c.attachmentCount)) {
            let e = VkColorBlendEquationEXT { srcColorBlendFactor: a.srcColorBlendFactor, dstColorBlendFactor: a.dstColorBlendFactor, colorBlendOp: a.colorBlendOp, srcAlphaBlendFactor: a.srcAlphaBlendFactor, dstAlphaBlendFactor: a.dstAlphaBlendFactor, alphaBlendOp: a.alphaBlendOp };
            let conta = a.blendEnable != 0 || cambia(VK_DYNAMIC_STATE_COLOR_BLEND_ENABLE_EXT) && !cambia(VK_DYNAMIC_STATE_COLOR_BLEND_EQUATION_EXT);
            *q = Colore { sfuma: a.blendEnable != 0, voci: if conta { voci(&e)? } else { COPRE }, maschera: a.colorWriteMask as u8 };
        }
    }
    let colorate = if s.nulla { Vec::new() } else { colorate.iter().map(|f| piani(*f).first().map(|t| t.1.f)).collect() };

    // I programmi.
    let fasi = fila(i.pStages, i.stageCount);
    if let Some(f) = fasi.iter().find(|f| !matches!(f.stage, VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_GEOMETRY_BIT | VK_SHADER_STAGE_FRAGMENT_BIT)) {
        return Err(Errore::Manca("un programma per", f.stage));
    }
    let fase = |q| fasi.iter().find(|f| f.stage == q).map(|f| passo(f)).transpose();
    let vertici = fase(VK_SHADER_STAGE_VERTEX_BIT)?.ok_or(Errore::Rotto("un disegno senza vertici"))?;
    let stream = attaccata::<VkPipelineRasterizationStateStreamCreateInfoEXT>(r.pNext, VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_STREAM_CREATE_INFO_EXT);
    let disegna = stream.map_or(0, |s| s.rasterizationStream);
    let geometria = fase(VK_SHADER_STAGE_GEOMETRY_BIT)?.map(|p| p.p().geometria(disegna).ok_or(Errore::Rotto("geometria")).map(|e| (p, e))).transpose()?;
    let salva = !geometria.as_ref().map_or(&vertici, |g| &g.0).p().salvati().0.is_empty();
    let sorgente = Sorgente { vertici, geometria, pixel: fase(VK_SHADER_STAGE_FRAGMENT_BIT)?, legami: di::<Disposizione>(i.layout).legami.clone(), attributi, formati: colorate, passi, stampo, salva, ogni };
    // Se la veste la dicono anche i comandi si aspetta il primo disegno.
    let vestiti = if SCRITTI.iter().any(|q| cambia(q.0)) { Vec::new() } else { vec![Box::new(sorgente.vesti(d, s.veste(&sorgente, salva)).map_err(|e| e.1)?)] };
    let programmi = [Some(&sorgente.vertici), sorgente.geometria.as_ref().map(|g| &g.0), sorgente.pixel.as_ref()];
    let letture = Letture::nuove(programmi.into_iter().flatten().map(|p| p.p()), &sorgente.legami, sorgente.attributi.values().map(|a| a.fila).collect());
    Ok(Grafica { sorgente, letture, vestiti: Mutex::new(vestiti), stato: s, mobili: copie })
}
fn in_fila(t: VkPrimitiveTopology) -> Option<Fila> {
    Some(match t {
        VK_PRIMITIVE_TOPOLOGY_POINT_LIST => Fila::Punti,
        VK_PRIMITIVE_TOPOLOGY_LINE_LIST => Fila::Linee,
        VK_PRIMITIVE_TOPOLOGY_LINE_STRIP => Fila::Spezzata,
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST => Fila::Sciolti,
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP => Fila::Striscia,
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_FAN => Fila::Ventaglio,
        VK_PRIMITIVE_TOPOLOGY_LINE_LIST_WITH_ADJACENCY => Fila::LineeVicine,
        VK_PRIMITIVE_TOPOLOGY_LINE_STRIP_WITH_ADJACENCY => Fila::SpezzataVicina,
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST_WITH_ADJACENCY => Fila::ScioltiVicini,
        VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP_WITH_ADJACENCY => Fila::StrisciaVicina,
        _ => return None,
    })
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
    /// Che cosa si vede alla fine: un triangolo può essere solo i suoi lati, o i suoi angoli. Di un punto ogni vertice dice quanto è grosso.
    fn si_vede(&self, s: &Sorgente) -> Forma {
        match self.forma(s) {
            Forma::Triangoli => self.riempi,
            f => f,
        }
    }
    fn forma(&self, s: &Sorgente) -> Forma {
        s.geometria.as_ref().map_or(self.fila.forma(), |g| g.1.forma)
    }
    fn veste(&self, s: &Sorgente, salva: bool) -> Veste {
        let (campioni, si_vede) = (1u32 << self.lisci, self.si_vede(s));
        let modo = Modo {
            stampo: s.stampo,
            passi: s.passi,
            conta: false,
            forma: self.forma(s),
            vicini: s.geometria.is_none() && self.fila.vertici() > 3,
            lisci: self.lisci,
            ogni: s.ogni * campioni as f32 > 1.0,
            alfa: self.alfa,
            esclusi: (!self.campioni & ((1 << campioni) - 1)) as u8,
            piena: self.piena,
            ultimo: self.ultimo,
            linea: if si_vede == Forma::Linee { self.linea } else { Linea::default() },
            salva: salva && s.salva,
        };
        let uscita = |(f, c): (&Option<Formato>, &Colore)| {
            // Il nome di un'operazione fra bit è la sua tavola della verità. Con una di quelle nessuno sfuma.
            let (miscela, resta) = match self.bit {
                (false, _) => ((c.sfuma && c.voci != COPRE).then_some(Miscela::Pesi(c.voci)), false),
                (_, VK_LOGIC_OP_COPY) => (None, false),
                (_, op) => (Some(Miscela::Bit(op as u32)), op == VK_LOGIC_OP_NO_OP),
            };
            Uscita { formato: f.unwrap_or(Formato::RGBA8), miscela, maschera: if f.is_some() && !resta { c.maschera } else { 0 } }
        };
        Veste { modo, uscite: s.formati.iter().zip(&self.colori).map(uscita).collect(), punti: si_vede == Forma::Punti, simmetrica: self.simmetrica }
    }
    fn tratti(&mut self, passo: u32, disegno: u16) {
        self.tratti = disegno as u32 | passo.max(1) << 16;
    }
    fn colori<T>(&mut self, da: u32, v: &[T], f: impl Fn(&mut Colore, &T)) {
        self.colori[da as usize..].iter_mut().zip(v).for_each(|(c, v)| f(c, v));
    }
    fn viste(&mut self, da: u32, v: &[VkViewport]) {
        self.riquadri[da as usize..].iter_mut().zip(v).for_each(|(q, v)| (q.dove, q.limiti) = ([v.x, v.y, v.width, v.height], [v.minDepth, v.maxDepth]));
    }
    fn forbici(&mut self, da: u32, r: &[VkRect2D]) {
        self.riquadri[da as usize..].iter_mut().zip(r).for_each(|(q, r)| q.forbici = [r.offset.x as u32, r.offset.y as u32, r.extent.width, r.extent.height]);
    }
}
/// I comandi che cambiano lo stato e basta, e che cosa si fa dopo.
macro_rules! scelte {
    ($poi:expr => $(fn $nome:ident($($a:ident: $t:ty),*) $s:ident => $fai:expr;)*) => { $(
        pub unsafe extern "system" fn $nome(c: VkCommandBuffer, $($a: $t),*) {
            let c = comandi(c);
            let $s = &mut c.stato;
            $fai;
            $poi(c);
        }
    )* }
}
scelte! { |_| () =>
    fn vkCmdSetViewport(da: u32, n: u32, v: *const VkViewport) s => s.viste(da, fila(v, n));
    fn vkCmdSetViewportWithCount(n: u32, v: *const VkViewport) s => {
        s.viste(0, fila(v, n));
        s.quanti = n;
    };
    fn vkCmdSetScissor(da: u32, n: u32, r: *const VkRect2D) s => s.forbici(da, fila(r, n));
    fn vkCmdSetScissorWithCount(n: u32, r: *const VkRect2D) s => s.forbici(0, fila(r, n));
    fn vkCmdSetBlendConstants(v: *const [f32; 4]) s => s.fisso = *v;
    fn vkCmdSetDepthBias(passi: f32, tetto: f32, inclinato: f32) s => s.spinta = [passi, inclinato, tetto];
    fn vkCmdSetDepthBounds(_da: f32, _a: f32) _s => {};
    fn vkCmdSetDepthBoundsTestEnable(_v: VkBool32) _s => {};
    fn vkCmdSetLineWidth(larga: f32) s => s.larga = larga;
    fn vkCmdSetLineStippleEXT(passo: u32, disegno: u16) s => s.tratti(passo, disegno);
    fn vkCmdSetCullMode(v: VkCullModeFlags) s => s.butta = v;
    fn vkCmdSetFrontFace(v: VkFrontFace) s => s.orario = v == VK_FRONT_FACE_CLOCKWISE;
    fn vkCmdSetPrimitiveRestartEnable(v: VkBool32) s => s.riparte = v != 0;
    fn vkCmdSetDepthTestEnable(v: VkBool32) s => s.prova = v != 0;
    fn vkCmdSetDepthWriteEnable(v: VkBool32) s => s.scrive = v != 0;
    fn vkCmdSetDepthCompareOp(v: VkCompareOp) s => s.confronto = v as u32;
    fn vkCmdSetDepthBiasEnable(v: VkBool32) s => s.spinge = v != 0;
    fn vkCmdSetStencilTestEnable(v: VkBool32) s => s.timbra = v != 0;
    fn vkCmdSetRasterizerDiscardEnable(v: VkBool32) s => s.nulla = v != 0;
    fn vkCmdSetDepthClampEnableEXT(v: VkBool32) s => s.ferma = v != 0;
    fn vkCmdSetDepthClipEnableEXT(v: VkBool32) s => s.taglia = Some(v != 0);
}
// Questi cambiano la [`Veste`].
scelte! { Comandi::altra_veste =>
    fn vkCmdSetPrimitiveTopology(v: VkPrimitiveTopology) s => s.fila = in_fila(v).unwrap_or(s.fila);
    fn vkCmdSetDepthClipNegativeOneToOneEXT(v: VkBool32) s => s.simmetrica = v != 0;
    fn vkCmdSetPolygonModeEXT(v: VkPolygonMode) s => s.riempi = riempi(v);
    fn vkCmdSetProvokingVertexModeEXT(v: VkProvokingVertexModeEXT) s => s.ultimo = v == VK_PROVOKING_VERTEX_MODE_LAST_VERTEX_EXT;
    fn vkCmdSetLineRasterizationModeEXT(v: VkLineRasterizationModeEXT) s => s.linea.tipo = tipo_di(v);
    fn vkCmdSetLineStippleEnableEXT(v: VkBool32) s => s.linea.tratti = v != 0;
    fn vkCmdSetRasterizationSamplesEXT(v: VkSampleCountFlagBits) s => s.lisci = v.trailing_zeros() as u8;
    fn vkCmdSetSampleMaskEXT(_n: VkSampleCountFlagBits, v: *const VkSampleMask) s => s.campioni = v.as_ref().copied().unwrap_or(!0);
    fn vkCmdSetAlphaToCoverageEnableEXT(v: VkBool32) s => s.alfa = v != 0;
    fn vkCmdSetAlphaToOneEnableEXT(v: VkBool32) s => s.piena = v != 0;
    fn vkCmdSetLogicOpEnableEXT(v: VkBool32) s => s.bit.0 = v != 0;
    fn vkCmdSetLogicOpEXT(v: VkLogicOp) s => s.bit.1 = v;
    fn vkCmdSetColorBlendEnableEXT(da: u32, n: u32, v: *const VkBool32) s => s.colori(da, fila(v, n), |c, v| c.sfuma = *v != 0);
    fn vkCmdSetColorWriteMaskEXT(da: u32, n: u32, v: *const VkColorComponentFlags) s => s.colori(da, fila(v, n), |c, v| c.maschera = *v as u8);
    fn vkCmdSetColorBlendEquationEXT(da: u32, n: u32, v: *const VkColorBlendEquationEXT) s => s.colori(da, fila(v, n), |c, v| match voci(v) {
        Ok(v) => c.voci = v,
        Err(e) => crate::dire(|| format!("{e:?}")),
    });
}
/// Lo stampo delle facce scelte.
unsafe fn stampi(c: VkCommandBuffer, facce: VkStencilFaceFlags, f: impl Fn(&mut Stampo)) {
    comandi(c).stato.stampo.iter_mut().enumerate().filter(|(k, _)| facce & [VK_STENCIL_FACE_FRONT_BIT, VK_STENCIL_FACE_BACK_BIT][*k] != 0).for_each(|(_, s)| f(s));
}
pub unsafe extern "system" fn vkCmdSetStencilCompareMask(c: VkCommandBuffer, facce: VkStencilFaceFlags, v: u32) {
    stampi(c, facce, |s| s.guarda = v);
}
pub unsafe extern "system" fn vkCmdSetStencilWriteMask(c: VkCommandBuffer, facce: VkStencilFaceFlags, v: u32) {
    stampi(c, facce, |s| s.scrive = v);
}
pub unsafe extern "system" fn vkCmdSetStencilReference(c: VkCommandBuffer, facce: VkStencilFaceFlags, v: u32) {
    stampi(c, facce, |s| s.valore = v);
}
pub unsafe extern "system" fn vkCmdSetStencilOp(c: VkCommandBuffer, facce: VkStencilFaceFlags, no: VkStencilOp, si: VkStencilOp, dietro: VkStencilOp, passa: VkCompareOp) {
    stampi(c, facce, |s| (s.passa, s.mosse) = (passa as u32, [no, dietro, si].map(|m| m as u32)));
}
pub unsafe extern "system" fn vkCmdBindVertexBuffers(c: VkCommandBuffer, da: u32, n: u32, b: *const VkBuffer, a: *const VkDeviceSize) {
    vkCmdBindVertexBuffers2(c, da, n, b, a, std::ptr::null(), std::ptr::null());
}
pub unsafe extern "system" fn vkCmdBindVertexBuffers2(c: VkCommandBuffer, da: u32, n: u32, b: *const VkBuffer, a: *const VkDeviceSize, lunghe: *const VkDeviceSize, passi: *const VkDeviceSize) {
    let (c, da) = (comandi(c), da as usize);
    c.stato.passi[da..].iter_mut().zip(fila(passi, n)).for_each(|(p, v)| *p = *v as u32);
    for (k, (&b, &a)) in fila(b, n).iter().zip(fila(a, n)).enumerate() {
        let lunga = fila(lunghe, n).get(k).copied().unwrap_or(!0);
        c.vertici(da + k, if b == 0 { [0; 2] } else { [(di::<Buffer>(b).da + a) as u32, di::<Buffer>(b).resto(a, lunga) as u32] });
    }
}
pub unsafe extern "system" fn vkCmdBindIndexBuffer(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize, tipo: VkIndexType) {
    vkCmdBindIndexBuffer2KHR(c, b, da, VK_WHOLE_SIZE, tipo);
}
pub unsafe extern "system" fn vkCmdBindIndexBuffer2KHR(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize, lunga: VkDeviceSize, tipo: VkIndexType) {
    let larghi = match tipo {
        VK_INDEX_TYPE_UINT16 => 2,
        VK_INDEX_TYPE_UINT8_EXT => 1,
        _ => 4,
    };
    // Una memoria che non c'è: gli indici sono tutti zero.
    let (inizio, lunga) = if b == 0 { (0, 0) } else { (di::<Buffer>(b).da + da, di::<Buffer>(b).resto(da, lunga)) };
    comandi(c).indici = [inizio as u32, larghi, (lunga / larghi as u64) as u32];
}

// ---- Disegnare.

impl Comandi {
    /// Un disegno con tutto ciò che è legato adesso; mancano solo i numeri dei vertici.
    fn modello(&mut self) -> Option<(&'static quadro::Programma, quadro::Disegno, Intorno)> {
        let g = self.grafica()?;
        let i = Intorno { letture: g.letture.as_ref(), ..self.intorno };
        let p = self.versione(0, |d, s, gruppi| g.scegli(d, s, &i, gruppi))?;
        let costanti = self.tavola(0);
        let s = &self.stato;
        let d = quadro::Disegno {
            fila: s.fila,
            riempi: s.riempi,
            largo: if s.si_vede(&g.sorgente) == Forma::Punti { 0.0 } else { s.larga },
            costanti,
            riquadro: if s.nulla { Riquadro::default() } else { s.riquadri[0] },
            altri: if p.riquadri() && !s.nulla { s.riquadri[1..s.quanti.max(1) as usize].to_vec() } else { Vec::new() },
            facce: facce(s.butta & VK_CULL_MODE_FRONT_BIT != 0, s.butta & VK_CULL_MODE_BACK_BIT != 0, s.orario),
            riparte: s.riparte,
            passa: if s.prova { s.confronto } else { 7 },
            scrive: s.prova && s.scrive,
            ferma: s.ferma,
            intera: !s.taglia.unwrap_or(!s.ferma),
            tratti: s.tratti,
            spinta: if s.spinge { s.spinta } else { [0.0; 3] },
            stampo: s.timbra.then_some(s.stampo),
            fisso: s.fisso,
            ..Default::default()
        };
        crate::racconta(3, || {
            let v = self.stato.veste(&g.sorgente, i.salva.memorie.is_some());
            format!("{:?} {:?} {d:?}", v.modo, v.uscite)
        });
        Some((p, d, i))
    }
}
/// Ciò che dice un comando di disegno, nell'ordine in cui sta in memoria.
fn con_vertici(d: &quadro::Disegno, [quanti, istanze, primo, prima]: [u32; 4]) -> quadro::Disegno {
    quadro::Disegno { vertici: quanti, istanze, prima_istanza: prima, vertice: primo as i32, ..d.clone() }
}
fn con_indici(d: &quadro::Disegno, [da, larghi, ci_sono]: [u32; 3], [quanti, istanze, primo, piu, prima]: [u32; 5]) -> quadro::Disegno {
    let indici = Some([da.wrapping_add(primo.wrapping_mul(larghi)), larghi, ci_sono.saturating_sub(primo)]);
    quadro::Disegno { indici, ..con_vertici(d, [quanti, istanze, piu, prima]) }
}
pub unsafe extern "system" fn vkCmdDraw(c: VkCommandBuffer, quanti: u32, istanze: u32, primo: u32, prima: u32) {
    let c = comandi(c);
    if let Some((p, d, i)) = c.modello() {
        let d = con_vertici(&d, [quanti, istanze, primo, prima]);
        c.dentro(move |c| c.disegna(p, &d, i));
    }
}
pub unsafe extern "system" fn vkCmdDrawIndexed(c: VkCommandBuffer, quanti: u32, istanze: u32, primo: u32, piu: i32, prima: u32) {
    let c = comandi(c);
    if let Some((p, d, i)) = c.modello() {
        let d = con_indici(&d, c.indici, [quanti, istanze, primo, piu as u32, prima]);
        c.dentro(move |c| c.disegna(p, &d, i));
    }
}
/// I numeri li dice la memoria, quando tocca a loro: `quali` chiede i disegni uno per uno.
unsafe fn piu_tardi(c: VkCommandBuffer, quali: impl Fn(&Dispositivo, &quadro::Disegno, &mut dyn FnMut(quadro::Disegno)) + Send + Sync + 'static) {
    let (c, quali) = (comandi(c), Arc::new(quali));
    let Some((p, modello, i)) = c.modello() else { return };
    c.dentro(move |c| {
        let (Some(tela), modello, quali) = (c.corso.as_ref().map(|c| c.tela(p)), modello.clone(), quali.clone()) else { return };
        let disegna = move |d: &Dispositivo| {
            let mut r = Registro::nuovo(tela.clone(), Misure::default());
            r.conta(i.pixel);
            r.salva(i.salva);
            quali(d, &modello, &mut |d| r.disegna(p, &d));
            r.chiudi();
            d.disegna(&r);
        };
        c.solo_se(i.se, |c| c.ospite(disegna));
    });
}
/// `n` disegni, o quanti ne dice un'altra parola.
unsafe fn da_memoria(c: VkCommandBuffer, b: VkBuffer, da: u64, n: u32, conta: Option<(VkBuffer, u64)>, passo: u32, indici: bool) {
    let (da, conta, indici) = (((di::<Buffer>(b).da + da) / 4) as u32, conta.map(|(b, a)| ((di::<Buffer>(b).da + a) / 4) as u32), indici.then_some(comandi(c).indici));
    piu_tardi(c, move |d, modello, disegna| {
        let numeri = |k: u32| *(d.parole(da + k * (passo / 4), 5).as_ptr() as *const [u32; 5]);
        for k in 0..conta.map_or(n, |q| d.parole(q, 1)[0].min(n)) {
            let [a, b, c, e, _] = numeri(k);
            let dis = indici.map_or_else(|| con_vertici(modello, [a, b, c, e]), |i| con_indici(modello, i, numeri(k)));
            disegna(quadro::Disegno { numero: k, ..dis });
        }
    });
}
/// Tanti vertici quanti ne sono stati salvati.
pub unsafe extern "system" fn vkCmdDrawIndirectByteCountEXT(c: VkCommandBuffer, istanze: u32, prima: u32, b: VkBuffer, da: VkDeviceSize, meno: u32, passo: u32) {
    let conto = ((di::<Buffer>(b).da + da) / 4) as u32;
    piu_tardi(c, move |d, modello, disegna| disegna(con_vertici(modello, [d.parole(conto, 1)[0].saturating_sub(meno) / passo.max(1), istanze, 0, prima])));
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
