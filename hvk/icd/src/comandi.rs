//! I comandi: ciò che l'app registra diventa subito un elenco di lanci e copie per la scheda, pronto da rifare ogni volta che lo manda.
use crate::coda::{Domande, Evento};
use crate::davanti::{tratto, Letture};
use crate::disegni::{Grafica, Stato, FILE};
use crate::istanza::Dispositivo;
use crate::legami::{Disposizione, Gruppo, Strato};
use crate::memoria::Buffer;
use crate::passate::Corso;
use crate::programmi::Pipeline;
use crate::vk::*;
use crate::{butta, di, fila, nuovo, Ali, CARICATORE};
use h3d::programmi::SALVATE;
use h3d::quadro::{Registro, Salva};
use haiku_gpu::hal::Pipe;
use hvk::calcolo::{COSTANTI, GRUPPI, MOBILI, TAVOLA};
use hvk::disegno::FILA;
use std::ffi::c_void;
use std::sync::Arc;

#[derive(Clone)]
pub enum Passo {
    Lancio { pipe: Pipe, params: [u32; 16], fili: u32 },
    /// Quanti blocchi sono lo dice la memoria, al momento di partire.
    LancioDa { pipe: Pipe, tavola: u32, blocco: u32, da: u64 },
    Copia { da: u64, a: u64, n: u64 },
    Riempi { a: u64, n: u64, v: u32 },
    Aspetta,
    Orologio { a: u64 },
    /// I passi dopo, tanti così, si fanno solo se la condizione è vera.
    Se { se: Se, passi: usize },
    /// Un passo fatto dal processore, quando i comandi prima sono finiti.
    Ospite(Arc<dyn Fn(&Dispositivo) + Send + Sync>),
    /// Dei disegni.
    Quadro(Arc<Registro>),
    /// In un comando secondario, ciò che si farà in quello che lo chiama.
    Dentro(Arc<dyn Fn(&mut Comandi) + Send + Sync>),
}

/// È vero se quella parola non è zero; `inverso`, se lo è.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Se {
    pub dove: u32,
    pub inverso: bool,
}
/// Che cosa si conta dei prossimi disegni e se ne salva, e a che condizione si fanno.
#[derive(Clone, Copy, Default)]
pub struct Intorno {
    /// A che parola si sommano i pixel che passano.
    pub pixel: Option<u32>,
    pub salva: Salva,
    pub se: Option<Se>,
    /// Che cosa leggono i programmi, se si sa.
    pub letture: Option<&'static Letture>,
}

/// Ciò che è legato per i calcoli, o per i disegni.
#[derive(Clone, Copy)]
struct Legato {
    pipeline: *const Pipeline,
    gruppi: [u32; GRUPPI as usize],
    /// Com'è fatto un gruppo nato dai comandi.
    spinti: [*const Strato; GRUPPI as usize],
    mobili: [u32; MOBILI as usize],
    /// La tavola già scritta e la versione del programma già scelta, se niente è cambiato.
    tavola: Option<u32>,
    versione: *const c_void,
}
const LEGATO: Legato = Legato { pipeline: std::ptr::null(), gruppi: [0; GRUPPI as usize], spinti: [std::ptr::null(); GRUPPI as usize], mobili: [0; MOBILI as usize], tavola: None, versione: std::ptr::null() };

#[repr(C)]
pub struct Comandi {
    caricatore: usize,
    d: *const Dispositivo,
    raccolta: u64,
    pub passi: Vec<Passo>,
    /// Memoria per tavole e dati: pezzi, e quante parole sono usate dell'ultimo.
    pezzi: Vec<u64>,
    usate: u32,
    legato: [Legato; 2],
    costanti: [u32; COSTANTI as usize / 4],
    pub stato: Stato,
    /// Dove stanno i vertici (da che byte, quanti) e gli indici (da che byte, di quanti byte, quanti), e su che cosa si sta disegnando.
    file: Vec<[u32; 2]>,
    pub indici: [u32; 3],
    pub corso: Option<Corso>,
    /// Dove si possono salvare i vertici: da che parola, e quanti byte.
    salvate: [[u32; 2]; SALVATE],
    pub intorno: Intorno,
    /// Le risposte che saranno pronte quando finiscono i disegni di adesso.
    pub pronte: Vec<Passo>,
}
const PEZZO: u32 = 1 << 14;

struct Raccolta(Vec<u64>);

pub unsafe extern "system" fn vkCreateCommandPool(_: VkDevice, _: *const VkCommandPoolCreateInfo, _: Ali, r: *mut VkCommandPool) -> VkResult {
    *r = nuovo(Raccolta(Vec::new()));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyCommandPool(d: VkDevice, r: VkCommandPool, _: Ali) {
    if r != 0 {
        let v = std::mem::take(&mut di::<Raccolta>(r).0);
        vkFreeCommandBuffers(d, r, v.len() as u32, v.as_ptr().cast());
        butta::<Raccolta>(r);
    }
}
pub unsafe extern "system" fn vkResetCommandPool(_: VkDevice, r: VkCommandPool, _: VkCommandPoolResetFlags) -> VkResult {
    di::<Raccolta>(r).0.iter().for_each(|c| di::<Comandi>(*c).vuota());
    VK_SUCCESS
}
pub unsafe extern "system" fn vkTrimCommandPool(_: VkDevice, _: VkCommandPool, _: VkCommandPoolTrimFlags) {}
pub unsafe extern "system" fn vkAllocateCommandBuffers(d: VkDevice, i: *const VkCommandBufferAllocateInfo, c: *mut VkCommandBuffer) -> VkResult {
    let raccolta = (*i).commandPool;
    for k in 0..(*i).commandBufferCount as usize {
        let v = Comandi {
            caricatore: CARICATORE,
            d: d.cast(),
            raccolta,
            passi: Vec::new(),
            pezzi: Vec::new(),
            usate: 0,
            legato: [LEGATO; 2],
            costanti: [0; COSTANTI as usize / 4],
            stato: Stato::default(),
            file: Vec::new(),
            indici: [0, 4, 0],
            corso: None,
            salvate: [[0; 2]; SALVATE],
            intorno: Intorno::default(),
            pronte: Vec::new(),
        };
        let h = nuovo(v);
        di::<Raccolta>(raccolta).0.push(h);
        *c.add(k) = h as VkCommandBuffer;
    }
    VK_SUCCESS
}
pub unsafe extern "system" fn vkFreeCommandBuffers(_: VkDevice, r: VkCommandPool, n: u32, c: *const VkCommandBuffer) {
    for &c in fila(c, n).iter().filter(|c| !c.is_null()) {
        di::<Comandi>(c as u64).vuota();
        di::<Raccolta>(r).0.retain(|x| *x != c as u64);
        butta::<Comandi>(c as u64);
    }
}
pub unsafe extern "system" fn vkBeginCommandBuffer(c: VkCommandBuffer, _: *const VkCommandBufferBeginInfo) -> VkResult {
    comandi(c).vuota();
    VK_SUCCESS
}
pub unsafe extern "system" fn vkEndCommandBuffer(c: VkCommandBuffer) -> VkResult {
    comandi(c).chiudi();
    VK_SUCCESS
}
pub unsafe extern "system" fn vkResetCommandBuffer(c: VkCommandBuffer, _: VkCommandBufferResetFlags) -> VkResult {
    comandi(c).vuota();
    VK_SUCCESS
}
pub unsafe fn comandi<'a>(c: VkCommandBuffer) -> &'a mut Comandi {
    di(c as u64)
}

impl Comandi {
    pub fn d(&self) -> &'static Dispositivo {
        // SAFETY: il dispositivo vive più dei suoi comandi.
        unsafe { &*self.d }
    }
    fn vuota(&mut self) {
        self.passi.clear();
        let pezzi = std::mem::take(&mut self.pezzi);
        pezzi.into_iter().for_each(|p| self.d().rendi(p, PEZZO as u64 * 4));
        (self.usate, self.legato, self.corso, self.intorno) = (PEZZO, [LEGATO; 2], None, Intorno::default());
        self.pronte.clear();
        self.file.clear();
        debug_assert!(self.raccolta != 0);
    }
    /// `n` parole che vivono quanto i comandi: da che parola, e dove scriverle.
    pub fn scrivi(&mut self, v: &[u32]) -> u32 {
        let n = v.len() as u32;
        if self.usate + n > PEZZO {
            match self.d().prendi(PEZZO as u64 * 4) {
                Some(p) => self.pezzi.push(p),
                // Senza memoria si ricomincia dal pezzo di prima: i disegni saranno sbagliati, ma l'app va avanti.
                None if self.pezzi.is_empty() => return 0,
                None => crate::dire(|| "memoria finita".into()),
            }
            self.usate = 0;
        }
        let da = (self.pezzi[self.pezzi.len() - 1] / 4) as u32 + self.usate;
        // SAFETY: parole del nostro pezzo.
        unsafe { self.d().parole(da, n) }.copy_from_slice(v);
        self.usate += n;
        da
    }
    /// La tavola di ciò che è legato adesso: per i disegni (0) o per i calcoli (1).
    pub fn tavola(&mut self, quale: usize) -> u32 {
        let l = self.legato[quale];
        if let Some(t) = l.tavola {
            return t;
        }
        let mut v = [0; TAVOLA as usize + FILA as usize * FILE];
        let (file, passi) = (if quale == 0 { &self.file[..] } else { &[] }, &self.stato.passi);
        let lunga = TAVOLA as usize + file.len() * FILA as usize;
        for (k, p) in v[TAVOLA as usize..lunga].chunks_exact_mut(FILA as usize).enumerate() {
            p.copy_from_slice(&[file[k][0], file[k][1], passi[k]]);
        }
        let (gruppi, resto) = v.split_at_mut(GRUPPI as usize);
        let (mobili, resto) = resto.split_at_mut(MOBILI as usize);
        gruppi.copy_from_slice(&l.gruppi);
        mobili.copy_from_slice(&l.mobili);
        resto[..self.costanti.len()].copy_from_slice(&self.costanti);
        let t = self.scrivi(&v[..lunga]);
        self.legato[quale].tavola = Some(t);
        t
    }
    /// Dove sta una fila di dati dei vertici.
    pub fn vertici(&mut self, quale: usize, dove: [u32; 2]) {
        if self.file.len() <= quale {
            self.file.resize(quale + 1, [0; 2]);
        }
        self.file[quale] = dove;
        self.legato[0].tavola = None;
    }
    pub fn grafica(&self) -> Option<&'static Grafica> {
        // SAFETY: una pipeline vive più dei comandi che la usano.
        unsafe { self.legato[0].pipeline.as_ref() }.and_then(|p| if let Pipeline::Disegno(g) = p { Some(g) } else { None })
    }
    /// Il programma di calcolo legato, e quanti fili ha un suo blocco.
    fn calcolo(&mut self) -> Option<(Pipe, u32)> {
        // SAFETY: come sopra.
        let c = unsafe { self.legato[1].pipeline.as_ref() }.and_then(|p| if let Pipeline::Calcolo(c) = p { Some(c) } else { None })?;
        self.versione(1, |d, _, gruppi| c.pipe(d, gruppi)).map(|p| (*p, c.blocco))
    }
    /// La versione di un programma per ciò che è legato adesso: si cerca di nuovo solo se cambia qualcosa.
    pub fn versione<T: 'static>(&mut self, quale: usize, cerca: impl FnOnce(&'static Dispositivo, &Stato, &[u32; GRUPPI as usize]) -> Option<&'static T>) -> Option<&'static T> {
        let (d, l) = (self.d(), &mut self.legato[quale]);
        if l.versione.is_null() {
            l.versione = cerca(d, &self.stato, &l.gruppi).map_or(std::ptr::null(), |t| (t as *const T).cast());
        }
        // SAFETY: l'ha messa qui la stessa funzione; vive quanto la pipeline.
        unsafe { (l.versione as *const T).as_ref() }
    }
    /// Dove sta il gruppo `k`, se è nato dai comandi ed è fatto così.
    pub fn spinto(&self, quale: VkPipelineBindPoint, k: u32, strato: &Arc<Strato>) -> Option<u32> {
        let l = self.legato.get(quale as usize)?;
        (l.spinti[k as usize] == Arc::as_ptr(strato)).then_some(l.gruppi[k as usize])
    }
    pub fn lega(&mut self, quale: VkPipelineBindPoint, k: u32, da: u32, spinto: *const Strato) {
        if let Some(l) = self.legato.get_mut(quale as usize) {
            (l.gruppi[k as usize], l.spinti[k as usize]) = (da, spinto);
            (l.tavola, l.versione) = (None, std::ptr::null());
        }
    }
    /// Il prossimo disegno può volere un altro programma.
    pub fn altra_veste(&mut self) {
        self.legato[0].versione = std::ptr::null();
    }
    /// Da qui le risposte a quel tipo di domanda, per quella fila di vertici, si contano in quella parola.
    fn conta(&mut self, tipo: VkQueryType, fila: u32, dove: Option<u32>) {
        let i = &mut self.intorno;
        *match tipo {
            VK_QUERY_TYPE_TRANSFORM_FEEDBACK_STREAM_EXT => &mut i.salva.salvate[fila as usize],
            VK_QUERY_TYPE_PRIMITIVES_GENERATED_EXT => &mut i.salva.uscite[fila as usize],
            _ => &mut i.pixel,
        } = dove;
        self.altra_veste();
    }
    pub fn ospite(&mut self, f: impl Fn(&Dispositivo) + Send + Sync + 'static) {
        self.passo(Passo::Ospite(Arc::new(f)));
    }
    /// Copia dei byte. La scheda lo fa a parole; gli avanzi, di rado, il processore.
    pub fn copia(&mut self, da: u64, a: u64, n: u64) {
        if n > 0 {
            // SAFETY: tratti di memorie dell'app, che non si toccano.
            let a_mano = move |d: &Dispositivo| unsafe { d.posto(da).copy_to_nonoverlapping(d.posto(a), n as usize) };
            let p = if (da | a | n).is_multiple_of(4) { Passo::Copia { da, a, n } } else { Passo::Ospite(Arc::new(a_mano)) };
            self.passa_davanti(p, tratto(da, n), tratto(a, n));
        }
    }
}

// ---- Legare.

pub unsafe extern "system" fn vkCmdBindPipeline(c: VkCommandBuffer, quale: VkPipelineBindPoint, p: VkPipeline) {
    let c = comandi(c);
    let Some(l) = c.legato.get_mut(quale as usize) else { return };
    (l.pipeline, l.versione) = (p as *const Pipeline, std::ptr::null());
    if let (0, Some(g)) = (quale, c.grafica()) {
        let passi = c.stato.passi;
        c.stato.prendi(g);
        if c.stato.passi != passi {
            c.legato[0].tavola = None;
        }
    }
}
pub unsafe extern "system" fn vkCmdBindDescriptorSets(c: VkCommandBuffer, quale: VkPipelineBindPoint, p: VkPipelineLayout, da: u32, n: u32, g: *const VkDescriptorSet, m: u32, mobili: *const u32) {
    let (p, Some(l)) = (di::<Disposizione>(p), comandi(c).legato.get_mut(quale as usize)) else { return };
    let mut mobili = fila(mobili, m).iter();
    for (k, &g) in (da as usize..).zip(fila(g, n)) {
        if g != 0 {
            (l.gruppi[k], l.spinti[k]) = (di::<Gruppo>(g).da, std::ptr::null());
        }
        for i in p.mobili[k]..p.mobili[k + 1] {
            l.mobili[i as usize] = mobili.next().copied().unwrap_or(0);
        }
    }
    (l.tavola, l.versione) = (None, std::ptr::null());
}
/// I calcoli, i disegni, o tutti e due: secondo i passi a cui serve ciò che si lega.
pub fn ambiti(fasi: VkShaderStageFlags) -> impl Iterator<Item = VkPipelineBindPoint> {
    let serve = [(VK_PIPELINE_BIND_POINT_GRAPHICS, VK_SHADER_STAGE_ALL_GRAPHICS), (VK_PIPELINE_BIND_POINT_COMPUTE, VK_SHADER_STAGE_COMPUTE_BIT)];
    serve.into_iter().filter(move |s| fasi & s.1 != 0).map(|s| s.0)
}
pub unsafe extern "system" fn vkCmdBindDescriptorSets2KHR(c: VkCommandBuffer, i: *const VkBindDescriptorSetsInfoKHR) {
    let i = &*i;
    ambiti(i.stageFlags).for_each(|quale| vkCmdBindDescriptorSets(c, quale, i.layout, i.firstSet, i.descriptorSetCount, i.pDescriptorSets, i.dynamicOffsetCount, i.pDynamicOffsets));
}
pub unsafe extern "system" fn vkCmdPushConstants2KHR(c: VkCommandBuffer, i: *const VkPushConstantsInfoKHR) {
    vkCmdPushConstants(c, (*i).layout, (*i).stageFlags, (*i).offset, (*i).size, (*i).pValues);
}
pub unsafe extern "system" fn vkCmdPushConstants(c: VkCommandBuffer, _: VkPipelineLayout, _: VkShaderStageFlags, da: u32, n: u32, p: *const c_void) {
    let c = comandi(c);
    (p as *const u8).copy_to_nonoverlapping((c.costanti.as_mut_ptr() as *mut u8).add(da as usize), n as usize);
    c.legato.iter_mut().for_each(|l| l.tavola = None);
}

// ---- Calcoli.

/// Divide un lancio finché i suoi fili stanno in una parola.
pub fn lanci(blocco: u32, primo: [u32; 3], n: [u32; 3], f: &mut dyn FnMut([u32; 3], [u32; 3], u32)) {
    let tutti = n.iter().fold(blocco as u64, |a, n| a.saturating_mul(*n as u64));
    if tutti <= 1 << 31 {
        return if tutti > 0 { f(primo, n, tutti as u32) };
    }
    let k = (0..3).max_by_key(|k| n[*k]).unwrap();
    let (mut a, mut b, mut dopo) = (n, n, primo);
    a[k] /= 2;
    b[k] -= a[k];
    dopo[k] += a[k];
    lanci(blocco, primo, a, f);
    lanci(blocco, dopo, b, f);
}
pub unsafe extern "system" fn vkCmdDispatch(c: VkCommandBuffer, x: u32, y: u32, z: u32) {
    vkCmdDispatchBase(c, 0, 0, 0, x, y, z);
}
pub unsafe extern "system" fn vkCmdDispatchBase(c: VkCommandBuffer, bx: u32, by: u32, bz: u32, x: u32, y: u32, z: u32) {
    let c = comandi(c);
    let (tavola, Some((pipe, blocco))) = (c.tavola(1), c.calcolo()) else { return };
    c.solo_se(c.intorno.se, |c| lanci(blocco, [bx, by, bz], [x, y, z], &mut |[bx, by, bz], [x, y, z], fili| c.passo(Passo::Lancio { pipe, params: [tavola, x, y, z, bx, by, bz, 0, 0, 0, 0, 0, 0, 0, 0, 0], fili })));
}
pub unsafe extern "system" fn vkCmdDispatchIndirect(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize) {
    let c = comandi(c);
    let (tavola, Some((pipe, blocco))) = (c.tavola(1), c.calcolo()) else { return };
    c.solo_se(c.intorno.se, |c| c.passo(Passo::LancioDa { pipe, tavola, blocco, da: di::<Buffer>(b).da + da }));
}

// ---- Copie.

pub unsafe extern "system" fn vkCmdCopyBuffer(c: VkCommandBuffer, da: VkBuffer, a: VkBuffer, n: u32, r: *const VkBufferCopy) {
    let (da, a) = (di::<Buffer>(da).da, di::<Buffer>(a).da);
    fila(r, n).iter().for_each(|r| comandi(c).copia(da + r.srcOffset, a + r.dstOffset, r.size));
}
pub unsafe extern "system" fn vkCmdCopyBuffer2(c: VkCommandBuffer, i: *const VkCopyBufferInfo2) {
    let (da, a) = (di::<Buffer>((*i).srcBuffer).da, di::<Buffer>((*i).dstBuffer).da);
    fila((*i).pRegions, (*i).regionCount).iter().for_each(|r| comandi(c).copia(da + r.srcOffset, a + r.dstOffset, r.size));
}
pub unsafe extern "system" fn vkCmdUpdateBuffer(c: VkCommandBuffer, b: VkBuffer, a: VkDeviceSize, n: VkDeviceSize, p: *const c_void) {
    let c = comandi(c);
    let da = c.scrivi(fila(p as *const u32, (n / 4) as u32)) as u64 * 4;
    c.copia(da, di::<Buffer>(b).da + a, n);
}
pub unsafe extern "system" fn vkCmdFillBuffer(c: VkCommandBuffer, b: VkBuffer, a: VkDeviceSize, n: VkDeviceSize, v: u32) {
    let b = di::<Buffer>(b);
    let n = b.resto(a, n) & !3;
    if n > 0 {
        comandi(c).passa_davanti(Passo::Riempi { a: b.da + a, n, v }, [0; 2], tratto(b.da + a, n));
    }
}

// ---- Aspettare.

pub unsafe extern "system" fn vkCmdPipelineBarrier(c: VkCommandBuffer, _: VkPipelineStageFlags, _: VkPipelineStageFlags, _: VkDependencyFlags, _: u32, _: *const VkMemoryBarrier, _: u32, _: *const VkBufferMemoryBarrier, _: u32, _: *const VkImageMemoryBarrier) {
    comandi(c).passa_davanti(Passo::Aspetta, [0; 2], [0; 2]);
}
pub unsafe extern "system" fn vkCmdPipelineBarrier2(c: VkCommandBuffer, _: *const VkDependencyInfo) {
    comandi(c).passa_davanti(Passo::Aspetta, [0; 2], [0; 2]);
}
pub unsafe extern "system" fn vkCmdSetEvent(c: VkCommandBuffer, e: VkEvent, _: VkPipelineStageFlags) {
    comandi(c).ospite(move |_| di::<Evento>(e).segna(true));
}
pub unsafe extern "system" fn vkCmdSetEvent2(c: VkCommandBuffer, e: VkEvent, _: *const VkDependencyInfo) {
    vkCmdSetEvent(c, e, 0);
}
pub unsafe extern "system" fn vkCmdResetEvent(c: VkCommandBuffer, e: VkEvent, _: VkPipelineStageFlags) {
    comandi(c).ospite(move |_| di::<Evento>(e).segna(false));
}
pub unsafe extern "system" fn vkCmdResetEvent2(c: VkCommandBuffer, e: VkEvent, _: VkPipelineStageFlags2) {
    vkCmdResetEvent(c, e, 0);
}
pub unsafe extern "system" fn vkCmdWaitEvents(c: VkCommandBuffer, n: u32, e: *const VkEvent, _: VkPipelineStageFlags, _: VkPipelineStageFlags, _: u32, _: *const VkMemoryBarrier, _: u32, _: *const VkBufferMemoryBarrier, _: u32, _: *const VkImageMemoryBarrier) {
    vkCmdWaitEvents2(c, n, e, std::ptr::null());
}
pub unsafe extern "system" fn vkCmdWaitEvents2(c: VkCommandBuffer, n: u32, e: *const VkEvent, _: *const VkDependencyInfo) {
    for &e in fila(e, n) {
        comandi(c).ospite(move |_| di::<Evento>(e).aspetta());
    }
}

// ---- Salvare i vertici.

pub unsafe extern "system" fn vkCmdBindTransformFeedbackBuffersEXT(c: VkCommandBuffer, da: u32, n: u32, b: *const VkBuffer, a: *const VkDeviceSize, lunghe: *const VkDeviceSize) {
    for (k, (&b, &a)) in fila(b, n).iter().zip(fila(a, n)).enumerate() {
        let (b, lunga) = (di::<Buffer>(b), fila(lunghe, n).get(k).copied().unwrap_or(VK_WHOLE_SIZE));
        comandi(c).salvate[da as usize + k] = [((b.da + a) / 4) as u32, b.resto(a, lunga) as u32];
    }
}
/// Quanti byte di ogni memoria sono pieni: dove lo tiene l'app, se vuole saperlo.
unsafe fn contatori(da: u32, n: u32, b: *const VkBuffer, a: *const VkDeviceSize) -> [Option<u64>; SALVATE] {
    let mut v = [None; SALVATE];
    for (k, &b) in fila(b, n).iter().enumerate().filter(|b| *b.1 != 0) {
        v[da as usize + k] = Some(di::<Buffer>(b).da + fila(a, n).get(k).copied().unwrap_or(0));
    }
    v
}
/// Da che byte sta il conto di una memoria, fra le parole che vuole [`Salva::memorie`].
fn pieni(memorie: u32, k: usize) -> u64 {
    (memorie as u64 + 8 + k as u64) * 4
}
pub unsafe extern "system" fn vkCmdBeginTransformFeedbackEXT(c: VkCommandBuffer, da: u32, n: u32, b: *const VkBuffer, a: *const VkDeviceSize) {
    let c = comandi(c);
    let s = c.salvate;
    let memorie = c.scrivi([s.map(|s| s[0]), s.map(|s| s[1]), [0; SALVATE]].as_flattened());
    // Si continua da dove si era, o si ricomincia: ogni volta che si rifanno i comandi.
    for (k, conto) in contatori(da, n, b, a).into_iter().enumerate() {
        let a = pieni(memorie, k);
        c.passo(conto.map_or(Passo::Riempi { a, n: 4, v: 0 }, |da| Passo::Copia { da, a, n: 4 }));
    }
    c.passo(Passo::Aspetta);
    c.intorno.salva.memorie = Some(memorie);
    c.altra_veste();
}
pub unsafe extern "system" fn vkCmdEndTransformFeedbackEXT(c: VkCommandBuffer, da: u32, n: u32, b: *const VkBuffer, a: *const VkDeviceSize) {
    let c = comandi(c);
    let Some(memorie) = c.intorno.salva.memorie.take() else { return };
    c.passo(Passo::Aspetta);
    for (k, a) in contatori(da, n, b, a).into_iter().enumerate().filter_map(|(k, a)| Some((k, a?))) {
        c.passo(Passo::Copia { da: pieni(memorie, k), a, n: 4 });
    }
    c.altra_veste();
}

// ---- Fare solo se.

pub unsafe extern "system" fn vkCmdBeginConditionalRenderingEXT(c: VkCommandBuffer, i: *const VkConditionalRenderingBeginInfoEXT) {
    let i = &*i;
    comandi(c).intorno.se = Some(Se { dove: ((di::<Buffer>(i.buffer).da + i.offset) / 4) as u32, inverso: i.flags & VK_CONDITIONAL_RENDERING_INVERTED_BIT_EXT != 0 });
}
pub unsafe extern "system" fn vkCmdEndConditionalRenderingEXT(c: VkCommandBuffer) {
    comandi(c).intorno.se = None;
}

// ---- Domande.

pub unsafe extern "system" fn vkCmdResetQueryPool(c: VkCommandBuffer, p: VkQueryPool, da: u32, n: u32) {
    let (a, n) = (di::<Domande>(p).posto(da), n as u64 * di::<Domande>(p).lunga());
    comandi(c).passo(Passo::Riempi { a, n, v: 0 });
}
pub unsafe extern "system" fn vkCmdBeginQuery(c: VkCommandBuffer, p: VkQueryPool, k: u32, come: VkQueryControlFlags) {
    vkCmdBeginQueryIndexedEXT(c, p, k, come, 0);
}
pub unsafe extern "system" fn vkCmdBeginQueryIndexedEXT(c: VkCommandBuffer, p: VkQueryPool, k: u32, _: VkQueryControlFlags, fila: u32) {
    let p = di::<Domande>(p);
    comandi(c).conta(p.tipo, fila, Some((p.posto(k) / 4) as u32));
}
pub unsafe extern "system" fn vkCmdEndQuery(c: VkCommandBuffer, p: VkQueryPool, k: u32) {
    vkCmdEndQueryIndexedEXT(c, p, k, 0);
}
pub unsafe extern "system" fn vkCmdEndQueryIndexedEXT(c: VkCommandBuffer, p: VkQueryPool, k: u32, fila: u32) {
    let (c, p) = (comandi(c), di::<Domande>(p));
    c.conta(p.tipo, fila, None);
    // I disegni in corso restano aperti: la risposta c'è quando sono finiti.
    c.pronte.push(Passo::Riempi { a: p.pronta(k), n: 4, v: 1 });
    if !c.corso.as_ref().is_some_and(|c| c.aperto()) {
        c.chiudi();
    }
}
pub unsafe extern "system" fn vkCmdWriteTimestamp(c: VkCommandBuffer, _: VkPipelineStageFlagBits, p: VkQueryPool, k: u32) {
    let p = di::<Domande>(p);
    [Passo::Aspetta, Passo::Orologio { a: p.posto(k) }, Passo::Riempi { a: p.pronta(k), n: 4, v: 1 }].into_iter().for_each(|p| comandi(c).passo(p));
}
pub unsafe extern "system" fn vkCmdWriteTimestamp2(c: VkCommandBuffer, _: VkPipelineStageFlags2, p: VkQueryPool, k: u32) {
    vkCmdWriteTimestamp(c, 0, p, k);
}
pub unsafe extern "system" fn vkCmdCopyQueryPoolResults(c: VkCommandBuffer, p: VkQueryPool, da: u32, n: u32, b: VkBuffer, a: VkDeviceSize, passo: VkDeviceSize, come: VkQueryResultFlags) {
    let a = di::<Buffer>(b).da + a;
    comandi(c).ospite(move |d| {
        di::<Domande>(p).leggi(d, da, n, d.posto(a), passo, come);
    });
}
pub unsafe extern "system" fn vkCmdExecuteCommands(c: VkCommandBuffer, n: u32, altri: *const VkCommandBuffer) {
    // Le tavole dei secondari vivono con loro: basta rifare i loro passi.
    let c = comandi(c);
    for &a in fila(altri, n) {
        for p in &comandi(a).passi {
            if let Passo::Dentro(f) = p { f(c) } else { c.passo(p.clone()) }
        }
    }
    c.legato = [LEGATO; 2];
}
