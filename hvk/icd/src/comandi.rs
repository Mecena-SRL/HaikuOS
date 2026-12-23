//! I comandi: ciò che l'app registra diventa subito un elenco di lanci e copie per la scheda, pronto da rifare ogni volta che lo manda.
use crate::coda::{Domande, Evento};
use crate::istanza::Dispositivo;
use crate::legami::{Disposizione, Gruppo};
use crate::memoria::Buffer;
use crate::programmi::Pipeline;
use crate::vk::*;
use crate::{butta, di, fila, nuovo, Ali, CARICATORE};
use haiku_gpu::hal::Pipe;
use hvk::calcolo::{COSTANTI, GRUPPI, MOBILI, TAVOLA};
use std::ffi::c_void;

/// Un passo fatto dal processore, quando i comandi prima sono finiti.
pub type Ospite = Box<dyn Fn(&Dispositivo) + Send + Sync>;
pub enum Passo {
    Lancio { pipe: Pipe, params: [u32; 16], fili: u32 },
    /// Quanti blocchi sono lo dice la memoria, al momento di partire.
    LancioDa { pipe: Pipe, tavola: u32, blocco: u32, da: u64 },
    Copia { da: u64, a: u64, n: u64 },
    Riempi { a: u64, n: u64, v: u32 },
    Aspetta,
    Orologio { a: u64 },
    Ospite(Ospite),
}

/// Ciò che è legato per i calcoli, o per i disegni.
#[derive(Clone, Copy)]
struct Legato {
    pipeline: *const Pipeline,
    gruppi: [u32; GRUPPI as usize],
    mobili: [u32; MOBILI as usize],
    /// La tavola già scritta, se niente è cambiato.
    tavola: Option<u32>,
}
const LEGATO: Legato = Legato { pipeline: std::ptr::null(), gruppi: [0; GRUPPI as usize], mobili: [0; MOBILI as usize], tavola: None };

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
        let v = Comandi { caricatore: CARICATORE, d: d.cast(), raccolta, passi: Vec::new(), pezzi: Vec::new(), usate: 0, legato: [LEGATO; 2], costanti: [0; COSTANTI as usize / 4] };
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
pub unsafe extern "system" fn vkEndCommandBuffer(_: VkCommandBuffer) -> VkResult {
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
        (self.usate, self.legato) = (PEZZO, [LEGATO; 2]);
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
    /// La tavola di ciò che è legato adesso.
    fn tavola(&mut self, quale: usize) -> u32 {
        let l = self.legato[quale];
        if let Some(t) = l.tavola {
            return t;
        }
        let mut v = [0; TAVOLA as usize];
        let (gruppi, resto) = v.split_at_mut(GRUPPI as usize);
        let (mobili, resto) = resto.split_at_mut(MOBILI as usize);
        gruppi.copy_from_slice(&l.gruppi);
        mobili.copy_from_slice(&l.mobili);
        resto[..self.costanti.len()].copy_from_slice(&self.costanti);
        let t = self.scrivi(&v);
        self.legato[quale].tavola = Some(t);
        t
    }
    pub fn ospite(&mut self, f: impl Fn(&Dispositivo) + Send + Sync + 'static) {
        self.passi.push(Passo::Ospite(Box::new(f)));
    }
    /// Copia dei byte. La scheda lo fa a parole; gli avanzi, di rado, il processore.
    pub fn copia(&mut self, da: u64, a: u64, n: u64) {
        if n == 0 {
        } else if (da | a | n).is_multiple_of(4) {
            self.passi.push(Passo::Copia { da, a, n });
        } else {
            // SAFETY: tratti di memorie dell'app, che non si toccano.
            self.ospite(move |d| unsafe { d.posto(da).copy_to_nonoverlapping(d.posto(a), n as usize) });
        }
    }
}

// ---- Legare.

pub unsafe extern "system" fn vkCmdBindPipeline(c: VkCommandBuffer, quale: VkPipelineBindPoint, p: VkPipeline) {
    if let Some(l) = comandi(c).legato.get_mut(quale as usize) {
        l.pipeline = p as *const Pipeline;
    }
}
pub unsafe extern "system" fn vkCmdBindDescriptorSets(c: VkCommandBuffer, quale: VkPipelineBindPoint, p: VkPipelineLayout, da: u32, n: u32, g: *const VkDescriptorSet, m: u32, mobili: *const u32) {
    let (p, Some(l)) = (di::<Disposizione>(p), comandi(c).legato.get_mut(quale as usize)) else { return };
    let mut mobili = fila(mobili, m).iter();
    for (k, &g) in (da as usize..).zip(fila(g, n)) {
        if g != 0 {
            l.gruppi[k] = di::<Gruppo>(g).da;
        }
        for i in p.mobili[k]..p.mobili[k + 1] {
            l.mobili[i as usize] = mobili.next().copied().unwrap_or(0);
        }
    }
    l.tavola = None;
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
    let (tavola, p) = (c.tavola(1), &*c.legato[1].pipeline);
    lanci(p.blocco, [bx, by, bz], [x, y, z], &mut |[bx, by, bz], [x, y, z], fili| c.passi.push(Passo::Lancio { pipe: p.pipe, params: [tavola, x, y, z, bx, by, bz, 0, 0, 0, 0, 0, 0, 0, 0, 0], fili }));
}
pub unsafe extern "system" fn vkCmdDispatchIndirect(c: VkCommandBuffer, b: VkBuffer, da: VkDeviceSize) {
    let c = comandi(c);
    let (tavola, p) = (c.tavola(1), &*c.legato[1].pipeline);
    c.passi.push(Passo::LancioDa { pipe: p.pipe, tavola, blocco: p.blocco, da: di::<Buffer>(b).da + da });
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
        comandi(c).passi.push(Passo::Riempi { a: b.da + a, n, v });
    }
}

// ---- Aspettare.

pub unsafe extern "system" fn vkCmdPipelineBarrier(c: VkCommandBuffer, _: VkPipelineStageFlags, _: VkPipelineStageFlags, _: VkDependencyFlags, _: u32, _: *const VkMemoryBarrier, _: u32, _: *const VkBufferMemoryBarrier, _: u32, _: *const VkImageMemoryBarrier) {
    comandi(c).passi.push(Passo::Aspetta);
}
pub unsafe extern "system" fn vkCmdPipelineBarrier2(c: VkCommandBuffer, _: *const VkDependencyInfo) {
    comandi(c).passi.push(Passo::Aspetta);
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

// ---- Domande.

pub unsafe extern "system" fn vkCmdResetQueryPool(c: VkCommandBuffer, p: VkQueryPool, da: u32, n: u32) {
    let (a, n) = (di::<Domande>(p).posto(da), n as u64 * 16);
    comandi(c).passi.push(Passo::Riempi { a, n, v: 0 });
}
pub unsafe extern "system" fn vkCmdWriteTimestamp(c: VkCommandBuffer, _: VkPipelineStageFlagBits, p: VkQueryPool, k: u32) {
    let a = di::<Domande>(p).posto(k);
    comandi(c).passi.extend([Passo::Aspetta, Passo::Orologio { a }, Passo::Riempi { a: a + 8, n: 4, v: 1 }]);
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
    for &a in fila(altri, n) {
        let a = a as u64;
        comandi(c).passi.push(Passo::Ospite(Box::new(move |d| crate::coda::esegui(d, di::<Comandi>(a)))));
    }
    comandi(c).legato = [LEGATO; 2];
}
