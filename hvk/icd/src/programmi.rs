//! I programmi dell'app: moduli SPIR-V letti una volta, e tradotti quando si sa come verranno usati.
use crate::disegni::Grafica;
use crate::istanza::Dispositivo;
use crate::legami::Disposizione;
use crate::vk::*;
use crate::{attaccata, butta, di, dire, fila, nuovo, Ali};
use haiku_gpu::hal::{Gpu, Pipe};
use haiku_gpu::typed::Shader;
use hvk::modulo::{Errore, Modulo};
use hvk::programma::Programma;
use std::ffi::{c_void, CStr};

/// Un modulo letto, o perché non va: lo si dice quando qualcuno lo usa.
struct Letto(Result<Modulo, Errore>);
pub unsafe extern "system" fn vkCreateShaderModule(_: VkDevice, i: *const VkShaderModuleCreateInfo, _: Ali, m: *mut VkShaderModule) -> VkResult {
    *m = nuovo(leggi(&*i));
    VK_SUCCESS
}
unsafe fn leggi(i: &VkShaderModuleCreateInfo) -> Letto {
    Letto(Modulo::leggi(fila(i.pCode, (i.codeSize / 4) as u32).to_vec()))
}
pub unsafe extern "system" fn vkDestroyShaderModule(_: VkDevice, m: VkShaderModule, _: Ali) {
    butta::<Letto>(m);
}

/// Un passo di una pipeline: il programma con le sue costanti, passato a `f`.
pub unsafe fn passo<T>(s: &VkPipelineShaderStageCreateInfo, f: impl FnOnce(&Programma) -> Result<T, Errore>) -> Result<T, Errore> {
    // Il modulo può non esserci: allora il programma è attaccato alla richiesta.
    let suo;
    let letto = match attaccata::<VkShaderModuleCreateInfo>(s.pNext, VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO) {
        Some(i) if s.module == 0 => {
            suo = leggi(i);
            &suo
        }
        _ if s.module == 0 => return Err(Errore::Rotto("un passo senza programma")),
        _ => di::<Letto>(s.module),
    };
    let m = letto.0.as_ref().map_err(|e| *e)?;
    let (nome, modello) = (CStr::from_ptr(s.pName).to_bytes(), s.stage.trailing_zeros());
    let ingresso = m.ingressi.iter().find(|i| i.nome.as_bytes() == nome && i.modello == modello).ok_or(Errore::Rotto("ingresso sconosciuto"))?;
    let mut costanti = Vec::new();
    if let Some(i) = s.pSpecializationInfo.as_ref() {
        for e in fila(i.pMapEntries, i.mapEntryCount) {
            let mut v = [0u8; 4];
            let p = (i.pData as *const u8).add(e.offset as usize);
            p.copy_to_nonoverlapping(v.as_mut_ptr(), e.size.min(4));
            costanti.push((e.constantID, u32::from_le_bytes(v)));
        }
    }
    f(&Programma::nuovo(m, ingresso, &costanti)?)
}
impl Dispositivo {
    pub fn traduci(&self, s: &Shader) -> Result<Pipe, Errore> {
        let c = s.code().map_err(|_| Errore::Grande)?;
        self.gpu.clone().pipeline(c).map_err(|_| Errore::Grande)
    }
}

pub enum Pipeline {
    /// Un calcolo, e quanti fili ha un suo blocco.
    Calcolo { pipe: Pipe, blocco: u32 },
    Disegno(Grafica),
}
/// Fa le pipeline di un elenco. Chi non riesce resta a zero.
pub unsafe fn tutte<T>(i: *const T, n: u32, p: *mut VkPipeline, f: impl Fn(&T) -> Result<Pipeline, Errore>) -> VkResult {
    let mut esito = VK_SUCCESS;
    for (k, i) in fila(i, n).iter().enumerate() {
        *p.add(k) = f(i).map(nuovo).unwrap_or_else(|e| {
            dire(|| format!("programma non tradotto: {e:?}"));
            esito = VK_ERROR_UNKNOWN;
            0
        });
    }
    esito
}
pub unsafe extern "system" fn vkCreateComputePipelines(d: VkDevice, _: VkPipelineCache, n: u32, i: *const VkComputePipelineCreateInfo, _: Ali, p: *mut VkPipeline) -> VkResult {
    let d = di::<Dispositivo>(d as u64);
    tutte(i, n, p, |i| {
        let s = passo(&i.stage, |p| hvk::calcolo::calcolo(p, &di::<Disposizione>(i.layout).legami))?;
        Ok(Pipeline::Calcolo { pipe: d.traduci(&s)?, blocco: s.code().map_or(1, |c| c.block()) })
    })
}
pub unsafe extern "system" fn vkDestroyPipeline(d: VkDevice, p: VkPipeline, _: Ali) {
    if p != 0 {
        let mut gpu = di::<Dispositivo>(d as u64).gpu.clone();
        match *Box::from_raw(p as *mut Pipeline) {
            Pipeline::Calcolo { pipe, .. } => _ = gpu.drop_pipeline(pipe),
            Pipeline::Disegno(g) => g.programma.libera(&mut gpu),
        }
    }
}

// Una riserva di programmi tradotti: per ora vuota, ma con l'intestazione giusta.
pub unsafe extern "system" fn vkCreatePipelineCache(_: VkDevice, _: *const VkPipelineCacheCreateInfo, _: Ali, c: *mut VkPipelineCache) -> VkResult {
    *c = nuovo(0u32);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyPipelineCache(_: VkDevice, c: VkPipelineCache, _: Ali) {
    butta::<u32>(c);
}
pub unsafe extern "system" fn vkMergePipelineCaches(_: VkDevice, _: VkPipelineCache, _: u32, _: *const VkPipelineCache) -> VkResult {
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetPipelineCacheData(_: VkDevice, _: VkPipelineCache, n: *mut usize, p: *mut c_void) -> VkResult {
    let mut v = [32, 1, crate::istanza::MARCA, crate::istanza::MODELLO, 0, 0, 0, 0];
    v[4..].copy_from_slice(&crate::istanza::IMPRONTA);
    if p.is_null() {
        *n = 32;
        return VK_SUCCESS;
    }
    let k = if *n < 32 { 0 } else { 32 };
    (v.as_ptr() as *const u8).copy_to_nonoverlapping(p.cast(), k);
    *n = k;
    if k == 0 { VK_INCOMPLETE } else { VK_SUCCESS }
}
