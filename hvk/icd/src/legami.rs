//! Descrittori: come sono fatti i gruppi, dove stanno, che cosa indicano. Un gruppo è un pezzo di memoria che i programmi leggono da sé:
//! scriverci un descrittore è scrivere quattro parole.
use crate::comandi::{ambiti, comandi};
use crate::immagini::Vista;
use crate::istanza::Dispositivo;
use crate::memoria::Buffer;
use crate::vk::*;
use crate::{butta, di, fila, nuovo, Ali};
use hvk::calcolo::{Legami, COSTANTI, DESCRITTORE, GRUPPI, MOBILI};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Arc;

pub struct Legame {
    /// Da che parola del gruppo comincia.
    pub da: u32,
    /// Quale spostamento, fra quelli del gruppo.
    pub mobile: Option<u32>,
    /// I lettori scelti una volta per tutte: da che parola comincia ognuno.
    fissi: Vec<u32>,
}
/// Com'è fatto un gruppo.
pub struct Strato {
    pub legami: BTreeMap<u32, Legame>,
    pub parole: u32,
    pub mobili: u32,
}
pub unsafe extern "system" fn vkCreateDescriptorSetLayout(_: VkDevice, i: *const VkDescriptorSetLayoutCreateInfo, _: Ali, s: *mut VkDescriptorSetLayout) -> VkResult {
    *s = nuovo(Arc::new(strato(&*i)));
    VK_SUCCESS
}
unsafe fn strato(i: &VkDescriptorSetLayoutCreateInfo) -> Strato {
    let mut s = Strato { legami: BTreeMap::new(), parole: 0, mobili: 0 };
    let mut tutti: Vec<_> = fila(i.pBindings, i.bindingCount).iter().collect();
    tutti.sort_by_key(|b| b.binding);
    for b in tutti {
        let mobile = matches!(b.descriptorType, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC | VK_DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC);
        let legge = matches!(b.descriptorType, VK_DESCRIPTOR_TYPE_SAMPLER | VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER);
        let fissi = if legge { fila(b.pImmutableSamplers, b.descriptorCount) } else { &[] };
        let l = Legame { da: s.parole, mobile: mobile.then_some(s.mobili), fissi: fissi.iter().map(|s| *di::<u32>(*s)).collect() };
        s.parole += b.descriptorCount * DESCRITTORE;
        s.mobili += if mobile { b.descriptorCount } else { 0 };
        s.legami.insert(b.binding, l);
    }
    s
}
pub unsafe extern "system" fn vkDestroyDescriptorSetLayout(_: VkDevice, s: VkDescriptorSetLayout, _: Ali) {
    butta::<Arc<Strato>>(s);
}
pub unsafe extern "system" fn vkGetDescriptorSetLayoutSupport(_: VkDevice, i: *const VkDescriptorSetLayoutCreateInfo, r: *mut VkDescriptorSetLayoutSupport) {
    (*r).supported = (fila((*i).pBindings, (*i).bindingCount).iter().map(|b| b.descriptorCount as u64).sum::<u64>() < 1 << 24) as u32;
}

/// Che gruppi vuole un programma, e quanti spostamenti ci sono prima di quelli di ogni gruppo.
pub struct Disposizione {
    strati: Vec<Option<Arc<Strato>>>,
    pub mobili: Vec<u32>,
    pub legami: Arc<Legami>,
}
pub unsafe extern "system" fn vkCreatePipelineLayout(d: VkDevice, i: *const VkPipelineLayoutCreateInfo, _: Ali, p: *mut VkPipelineLayout) -> VkResult {
    let strati: Vec<Option<Arc<Strato>>> = fila((*i).pSetLayouts, (*i).setLayoutCount).iter().map(|&s| (s != 0).then(|| di::<Arc<Strato>>(s).clone())).collect();
    let (mut mobili, mut legami) = (vec![0], Legami { posti: BTreeMap::new(), robusta: di::<Dispositivo>(d as u64).robusta });
    for (k, s) in strati.iter().enumerate() {
        let primo = mobili[k];
        let l = s.iter().flat_map(|s| &s.legami);
        legami.posti.extend(l.map(|(n, l)| ((k as u32, *n), (l.da, l.mobile.map(|m| primo + m)))));
        mobili.push(primo + s.as_ref().map_or(0, |s| s.mobili));
    }
    debug_assert!(mobili.len() <= GRUPPI as usize + 1 && *mobili.last().unwrap() <= MOBILI && COSTANTI == 256);
    *p = nuovo(Disposizione { strati, mobili, legami: Arc::new(legami) });
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyPipelineLayout(_: VkDevice, p: VkPipelineLayout, _: Ali) {
    butta::<Disposizione>(p);
}

/// Un gruppo: da che parola della memoria comincia.
pub struct Gruppo {
    pub da: u32,
    parole: u32,
    strato: Arc<Strato>,
}
impl Strato {
    /// Un gruppo in cui nessuno ha ancora scritto. Un descrittore vuoto non porta da nessuna parte.
    fn vuoto(&self, parole: &mut [u32]) {
        parole.fill(0);
        for l in self.legami.values() {
            l.fissi.iter().enumerate().for_each(|(k, s)| parole[l.da as usize + k * DESCRITTORE as usize + 2] = *s);
        }
    }
}
/// Dove nascono i gruppi: un pezzo di memoria, e i gruppi in ordine di posto.
struct Riserva {
    da: u64,
    parole: u32,
    gruppi: Vec<u64>,
    massimo: usize,
}
pub unsafe extern "system" fn vkCreateDescriptorPool(d: VkDevice, i: *const VkDescriptorPoolCreateInfo, _: Ali, p: *mut VkDescriptorPool) -> VkResult {
    let parole = fila((*i).pPoolSizes, (*i).poolSizeCount).iter().map(|s| s.descriptorCount * DESCRITTORE).sum::<u32>().max(DESCRITTORE);
    let Some(da) = di::<Dispositivo>(d as u64).prendi(parole as u64 * 4) else { return VK_ERROR_OUT_OF_DEVICE_MEMORY };
    *p = nuovo(Riserva { da, parole, gruppi: Vec::new(), massimo: (*i).maxSets as usize });
    VK_SUCCESS
}
pub unsafe extern "system" fn vkResetDescriptorPool(_: VkDevice, p: VkDescriptorPool, _: VkDescriptorPoolResetFlags) -> VkResult {
    di::<Riserva>(p).gruppi.drain(..).for_each(|g| butta::<Gruppo>(g));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyDescriptorPool(d: VkDevice, p: VkDescriptorPool, _: Ali) {
    if p != 0 {
        vkResetDescriptorPool(d, p, 0);
        let r = di::<Riserva>(p);
        di::<Dispositivo>(d as u64).rendi(r.da, r.parole as u64 * 4);
        butta::<Riserva>(p);
    }
}
impl Riserva {
    unsafe fn dai(&mut self, strato: &Arc<Strato>) -> Option<u64> {
        let (primo, parole) = ((self.da / 4) as u32, strato.parole);
        if self.gruppi.len() >= self.massimo {
            return None;
        }
        // In fondo, o nel primo buco che basta.
        let fine = |g: &u64| di::<Gruppo>(*g).da + di::<Gruppo>(*g).parole;
        let coda = self.gruppi.last().map_or(primo, fine);
        let (k, da) = if coda + parole <= primo + self.parole {
            (self.gruppi.len(), coda)
        } else {
            (0..self.gruppi.len()).map(|k| (k, if k == 0 { primo } else { fine(&self.gruppi[k - 1]) })).find(|(k, da)| da + parole <= di::<Gruppo>(self.gruppi[*k]).da)?
        };
        let g = nuovo(Gruppo { da, parole, strato: strato.clone() });
        self.gruppi.insert(k, g);
        Some(g)
    }
}
pub unsafe extern "system" fn vkAllocateDescriptorSets(d: VkDevice, i: *const VkDescriptorSetAllocateInfo, g: *mut VkDescriptorSet) -> VkResult {
    let r = di::<Riserva>((*i).descriptorPool);
    for (k, s) in fila((*i).pSetLayouts, (*i).descriptorSetCount).iter().enumerate() {
        let Some(v) = r.dai(di::<Arc<Strato>>(*s)) else {
            vkFreeDescriptorSets(d, (*i).descriptorPool, k as u32, g);
            (0..(*i).descriptorSetCount as usize).for_each(|k| *g.add(k) = 0);
            return VK_ERROR_OUT_OF_POOL_MEMORY;
        };
        let v2 = di::<Gruppo>(v);
        v2.strato.vuoto(di::<Dispositivo>(d as u64).parole(v2.da, v2.parole));
        *g.add(k) = v;
    }
    VK_SUCCESS
}
pub unsafe extern "system" fn vkFreeDescriptorSets(_: VkDevice, p: VkDescriptorPool, n: u32, g: *const VkDescriptorSet) -> VkResult {
    let r = di::<Riserva>(p);
    for &g in fila(g, n).iter().filter(|g| **g != 0) {
        r.gruppi.retain(|x| *x != g);
        butta::<Gruppo>(g);
    }
    VK_SUCCESS
}

/// Scrive `n` descrittori di un gruppo, da uno in poi. `quale` dà ciò che l'app mette in ognuno: chi va oltre la fine di un legame passa
/// a quello dopo.
unsafe fn scrivi(d: &Dispositivo, g: &Gruppo, legame: u32, da: u32, n: u32, tipo: VkDescriptorType, quale: impl Fn(u32) -> *const c_void) {
    let Some(l) = g.strato.legami.get(&legame) else { return };
    let parole = d.parole(g.da + l.da + da * DESCRITTORE, n * DESCRITTORE);
    for (k, p) in parole.chunks_exact_mut(DESCRITTORE as usize).enumerate() {
        let q = quale(k as u32);
        match tipo {
            VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER | VK_DESCRIPTOR_TYPE_STORAGE_BUFFER | VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC | VK_DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC => {
                let i = &*(q as *const VkDescriptorBufferInfo);
                let (da, lungo) = if i.buffer == 0 { (0, 0) } else { (di::<Buffer>(i.buffer).da + i.offset, di::<Buffer>(i.buffer).resto(i.offset, i.range)) };
                p[..2].copy_from_slice(&[da as u32, lungo as u32]);
            }
            VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER | VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER => p[0] = (q as *const VkBufferView).as_ref().filter(|v| **v != 0).map_or(d.nulla, |v| *di::<u32>(*v)),
            VK_DESCRIPTOR_TYPE_SAMPLER | VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER | VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE | VK_DESCRIPTOR_TYPE_STORAGE_IMAGE | VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT => {
                let i = &*(q as *const VkDescriptorImageInfo);
                if tipo != VK_DESCRIPTOR_TYPE_SAMPLER {
                    p[0] = if i.imageView == 0 { d.nulla } else { di::<Vista>(i.imageView).posto };
                }
                if matches!(tipo, VK_DESCRIPTOR_TYPE_SAMPLER | VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER) && l.fissi.is_empty() {
                    p[2] = if i.sampler == 0 { 0 } else { *di::<u32>(i.sampler) };
                }
            }
            _ => crate::dire(|| format!("descrittore di tipo {tipo}")),
        }
    }
}
unsafe fn scrivi_uno(d: &Dispositivo, g: &Gruppo, w: &VkWriteDescriptorSet) {
    scrivi(d, g, w.dstBinding, w.dstArrayElement, w.descriptorCount, w.descriptorType, |k| match w.descriptorType {
        VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER | VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER => w.pTexelBufferView.add(k as usize).cast(),
        VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER | VK_DESCRIPTOR_TYPE_STORAGE_BUFFER | VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC | VK_DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC => {
            w.pBufferInfo.add(k as usize).cast()
        }
        _ => w.pImageInfo.add(k as usize).cast(),
    });
}
pub unsafe extern "system" fn vkUpdateDescriptorSets(d: VkDevice, n: u32, w: *const VkWriteDescriptorSet, m: u32, c: *const VkCopyDescriptorSet) {
    let d = di::<Dispositivo>(d as u64);
    fila(w, n).iter().for_each(|w| scrivi_uno(d, di(w.dstSet), w));
    for c in fila(c, m) {
        let posto = |g: u64, legame: u32, k: u32| {
            let g = di::<Gruppo>(g);
            g.strato.legami.get(&legame).map(|l| g.da + l.da + k * DESCRITTORE)
        };
        if let (Some(da), Some(a)) = (posto(c.srcSet, c.srcBinding, c.srcArrayElement), posto(c.dstSet, c.dstBinding, c.dstArrayElement)) {
            let n = c.descriptorCount * DESCRITTORE;
            d.parole(a, n).copy_from_slice(d.parole(da, n));
        }
    }
}

/// Un modello: che cosa scrivere, e dove l'app lo tiene. Poi se serve ai calcoli o ai disegni, quando lo dice un comando.
struct Modello(Vec<VkDescriptorUpdateTemplateEntry>, VkPipelineBindPoint);
impl Modello {
    unsafe fn scrivi(&self, d: &Dispositivo, g: &Gruppo, dati: *const c_void) {
        for e in &self.0 {
            scrivi(d, g, e.dstBinding, e.dstArrayElement, e.descriptorCount, e.descriptorType, |k| dati.byte_add(e.offset + k as usize * e.stride));
        }
    }
}
pub unsafe extern "system" fn vkCreateDescriptorUpdateTemplate(_: VkDevice, i: *const VkDescriptorUpdateTemplateCreateInfo, _: Ali, m: *mut VkDescriptorUpdateTemplate) -> VkResult {
    *m = nuovo(Modello(fila((*i).pDescriptorUpdateEntries, (*i).descriptorUpdateEntryCount).to_vec(), (*i).pipelineBindPoint));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyDescriptorUpdateTemplate(_: VkDevice, m: VkDescriptorUpdateTemplate, _: Ali) {
    butta::<Modello>(m);
}
pub unsafe extern "system" fn vkUpdateDescriptorSetWithTemplate(d: VkDevice, g: VkDescriptorSet, m: VkDescriptorUpdateTemplate, dati: *const c_void) {
    di::<Modello>(m).scrivi(di(d as u64), di(g), dati);
}

/// Un gruppo che nasce dai comandi: ciò che non si dice resta com'era nell'ultimo uguale.
unsafe fn spingi(c: VkCommandBuffer, quale: VkPipelineBindPoint, p: VkPipelineLayout, k: u32, f: impl FnOnce(&Dispositivo, &Gruppo)) {
    let (c, Some(strato)) = (comandi(c), di::<Disposizione>(p).strati[k as usize].clone()) else { return };
    let (d, mut parole) = (c.d(), vec![0; strato.parole as usize]);
    match c.spinto(quale, k, &strato) {
        Some(da) => parole.copy_from_slice(d.parole(da, strato.parole)),
        None => strato.vuoto(&mut parole),
    }
    let g = Gruppo { da: c.scrivi(&parole), parole: strato.parole, strato };
    f(d, &g);
    c.lega(quale, k, g.da, Arc::as_ptr(&g.strato));
}
pub unsafe extern "system" fn vkCmdPushDescriptorSetKHR(c: VkCommandBuffer, quale: VkPipelineBindPoint, p: VkPipelineLayout, k: u32, n: u32, w: *const VkWriteDescriptorSet) {
    spingi(c, quale, p, k, |d, g| fila(w, n).iter().for_each(|w| scrivi_uno(d, g, w)));
}
pub unsafe extern "system" fn vkCmdPushDescriptorSetWithTemplateKHR(c: VkCommandBuffer, m: VkDescriptorUpdateTemplate, p: VkPipelineLayout, k: u32, dati: *const c_void) {
    let m = di::<Modello>(m);
    spingi(c, m.1, p, k, |d, g| m.scrivi(d, g, dati));
}
pub unsafe extern "system" fn vkCmdPushDescriptorSet2KHR(c: VkCommandBuffer, i: *const VkPushDescriptorSetInfoKHR) {
    let i = &*i;
    ambiti(i.stageFlags).for_each(|quale| vkCmdPushDescriptorSetKHR(c, quale, i.layout, i.set, i.descriptorWriteCount, i.pDescriptorWrites));
}
pub unsafe extern "system" fn vkCmdPushDescriptorSetWithTemplate2KHR(c: VkCommandBuffer, i: *const VkPushDescriptorSetWithTemplateInfoKHR) {
    let i = &*i;
    vkCmdPushDescriptorSetWithTemplateKHR(c, i.descriptorUpdateTemplate, i.layout, i.set, i.pData);
}
