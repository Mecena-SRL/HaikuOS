//! I programmi dell'app: moduli SPIR-V letti una volta, e tradotti quando si sa come verranno usati e che immagini leggono.
use crate::disegni::Grafica;
use crate::istanza::Dispositivo;
use crate::legami::Disposizione;
use crate::vk::*;
use crate::{attaccata, butta, di, dire, fila, nuovo, Ali};
use h3d::immagini::{vera, COME};
use haiku_gpu::hal::{Gpu, Pipe};
use haiku_gpu::typed::Shader;
use hvk::calcolo::{calcolo, Legami, Note, DESCRITTORE, GRUPPI};
use hvk::modulo::{Errore, Modulo};
use hvk::programma::Programma;
use std::ffi::{c_void, CStr};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

/// Un modulo letto, o perché non va: lo si dice quando qualcuno lo usa.
struct Letto(Result<Arc<Modulo>, Errore>);
pub unsafe extern "system" fn vkCreateShaderModule(_: VkDevice, i: *const VkShaderModuleCreateInfo, _: Ali, m: *mut VkShaderModule) -> VkResult {
    *m = nuovo(leggi(&*i));
    VK_SUCCESS
}
unsafe fn leggi(i: &VkShaderModuleCreateInfo) -> Letto {
    let parole = fila(i.pCode, (i.codeSize / 4) as u32);
    // `HVK_SALVA` nell'ambiente: la cartella dove tenere ogni programma dell'app, per guardarlo da solo.
    if let Some(dove) = std::env::var_os("HVK_SALVA") {
        let mut chi = DefaultHasher::new();
        parole.hash(&mut chi);
        let byte: Vec<u8> = parole.iter().flat_map(|p| p.to_le_bytes()).collect();
        _ = std::fs::write(std::path::Path::new(&dove).join(format!("{:016x}.spv", chi.finish())), byte);
    }
    Letto(Modulo::leggi(parole.to_vec()).map(Arc::new))
}
pub unsafe extern "system" fn vkDestroyShaderModule(_: VkDevice, m: VkShaderModule, _: Ali) {
    butta::<Letto>(m);
}

/// Un programma col suo modulo: l'app può buttarlo appena ha la pipeline, a noi serve finché c'è da tradurre.
pub struct Tenuto {
    p: Programma<'static>,
    _modulo: Arc<Modulo>,
}
impl Tenuto {
    pub fn p(&self) -> &Programma<'_> {
        &self.p
    }
}
/// Un passo di una pipeline: il programma con le sue costanti.
pub unsafe fn passo(s: &VkPipelineShaderStageCreateInfo) -> Result<Tenuto, Errore> {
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
    let modulo = letto.0.as_ref().map_err(|e| *e)?.clone();
    // SAFETY: il modulo sta fermo dove è nato, e chi lo guarda muore prima di lui.
    let m: &'static Modulo = &*Arc::as_ptr(&modulo);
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
    Ok(Tenuto { p: Programma::nuovo(m, ingresso, &costanti)?, _modulo: modulo })
}

/// Le versioni di un programma: una per ogni modo in cui sono fatte le immagini che legge, tradotta la prima volta che serve.
pub struct Versioni<T> {
    /// Le parole dei gruppi che dicono dove sta scritto.
    servono: Vec<(u32, u32)>,
    fatte: Mutex<Vec<Versione<T>>>,
}
/// Come sono fatte le immagini, e il programma: niente se non si traduce.
type Versione<T> = (Vec<u32>, Option<Box<T>>);
/// Un'immagine di cui non si sa niente.
const IGNOTA: u32 = !0;
/// Di più non se ne fanno: chi viene dopo usa quella che va bene per tutti.
const MASSIMO: usize = 32;
impl<T> Versioni<T> {
    /// `note` ha visto passare il programma. Se non legge immagini la versione è una sola: si fa subito.
    pub fn nuove(note: Note, fai: impl FnOnce() -> Result<T, Errore>) -> Result<Versioni<T>, Errore> {
        let servono: Vec<_> = note.servono.into_inner().into_iter().collect();
        let fatte = if servono.is_empty() { vec![(Vec::new(), Some(Box::new(fai()?)))] } else { Vec::new() };
        Ok(Versioni { servono, fatte: Mutex::new(fatte) })
    }
    /// Un altro modo di tradurre lo stesso programma, che forse non servirà mai.
    pub fn altre(&self) -> Versioni<T> {
        Versioni { servono: self.servono.clone(), fatte: Mutex::default() }
    }
    /// Quella per le immagini legate adesso.
    pub fn scegli(&self, d: &Dispositivo, gruppi: &[u32; GRUPPI as usize], fai: impl FnOnce(&Note) -> Result<T, Errore>) -> Option<&T> {
        let mut come: Vec<u32> = self.servono.iter().map(|&(g, p)| d.come(gruppi[g as usize] + p, p % DESCRITTORE != 0)).collect();
        let mut fatte = self.fatte.lock().unwrap();
        let mut k = fatte.iter().position(|v| v.0 == come);
        if k.is_none() && fatte.len() >= MASSIMO {
            come.fill(IGNOTA);
            k = fatte.iter().position(|v| v.0 == come);
        }
        let k = k.unwrap_or_else(|| {
            let valori = self.servono.iter().copied().zip(come.iter().copied()).filter(|v| v.1 != IGNOTA).collect();
            let t = fai(&Note { valori, ..Default::default() }).inspect_err(|e| dire(|| format!("programma non tradotto: {e:?}"))).ok();
            fatte.push((come, t.map(Box::new)));
            fatte.len() - 1
        });
        // SAFETY: una versione sta ferma nella sua scatola finché c'è la pipeline.
        fatte[k].1.as_deref().map(|t| unsafe { &*(t as *const T) })
    }
    pub fn libera(self, f: impl FnMut(T)) {
        self.fatte.into_inner().unwrap().into_iter().filter_map(|v| v.1.map(|t| *t)).for_each(f);
    }
}
impl Dispositivo {
    /// Com'è fatta un'immagine, o come la si legge: la parola `p` di un descrittore dice dove sta scritto.
    fn come(&self, p: u32, lettore: bool) -> u32 {
        // SAFETY: parole della nostra memoria. Chi usa un descrittore non può cambiarlo finché non ha finito.
        let leggi = |p: u32| if (p as u64) < self.lunga / 4 { unsafe { self.parole(p, 1)[0] } } else { IGNOTA };
        match leggi(p) {
            // Mai scritto: forse il programma non lo guarda.
            0 | IGNOTA => IGNOTA,
            posto if lettore => leggi(posto),
            posto => Some(leggi(posto.saturating_add(COME))).filter(|v| vera(*v)).unwrap_or(IGNOTA),
        }
    }
}
impl Dispositivo {
    pub fn traduci(&self, s: &Shader) -> Result<Pipe, Errore> {
        let c = s.code().map_err(|_| Errore::Grande)?;
        self.gpu.clone().pipeline(c).map_err(|_| Errore::Grande)
    }
}

pub enum Pipeline {
    Calcolo(Calcolo),
    Disegno(Grafica),
}
pub struct Calcolo {
    programma: Tenuto,
    legami: Arc<Legami>,
    versioni: Versioni<Pipe>,
    /// Quanti fili ha un suo blocco.
    pub blocco: u32,
}
impl Calcolo {
    unsafe fn nuovo(d: &Dispositivo, i: &VkComputePipelineCreateInfo) -> Result<Calcolo, Errore> {
        let (programma, legami, note) = (passo(&i.stage)?, di::<Disposizione>(i.layout).legami.clone(), Note::default());
        let s = calcolo(programma.p(), &legami, &note)?;
        let blocco = s.code().map_err(|_| Errore::Grande)?.block();
        Ok(Calcolo { programma, legami, versioni: Versioni::nuove(note, || d.traduci(&s))?, blocco })
    }
    pub fn pipe(&self, d: &Dispositivo, gruppi: &[u32; GRUPPI as usize]) -> Option<&Pipe> {
        self.versioni.scegli(d, gruppi, |note| d.traduci(&calcolo(self.programma.p(), &self.legami, note)?))
    }
}
/// Fa le pipeline di un elenco. Chi non riesce resta a zero, e chi la voleva solo già pronta la richiede: di pronte non ne teniamo.
pub unsafe fn tutte<T>(i: *const T, n: u32, p: *mut VkPipeline, come: impl Fn(&T) -> VkPipelineCreateFlags, f: impl Fn(&T) -> Result<Pipeline, Errore>) -> VkResult {
    let mut esito = VK_SUCCESS;
    for (k, i) in fila(i, n).iter().enumerate() {
        if come(i) & VK_PIPELINE_CREATE_FAIL_ON_PIPELINE_COMPILE_REQUIRED_BIT != 0 {
            (*p.add(k), esito) = (0, VK_PIPELINE_COMPILE_REQUIRED);
            continue;
        }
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
    tutte(i, n, p, |i| i.flags, |i| Calcolo::nuovo(d, i).map(Pipeline::Calcolo))
}
pub unsafe extern "system" fn vkDestroyPipeline(d: VkDevice, p: VkPipeline, _: Ali) {
    if p != 0 {
        let mut gpu = di::<Dispositivo>(d as u64).gpu.clone();
        match *Box::from_raw(p as *mut Pipeline) {
            Pipeline::Calcolo(c) => c.versioni.libera(|p| _ = gpu.drop_pipeline(p)),
            Pipeline::Disegno(g) => g.libera(&mut gpu),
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
