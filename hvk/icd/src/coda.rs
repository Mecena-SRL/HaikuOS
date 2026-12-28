//! La coda: un filo a parte che fa ciò che l'app manda, un lavoro dopo l'altro, e ciò su cui si aspetta. Con una coda sola i lavori vanno in
//! ordine: un semaforo semplice non deve fare niente, contano solo quelli con un numero.
use crate::comandi::{lanci, Comandi, Passo, Se};
use crate::istanza::Dispositivo;
use crate::schermo::Catena;
use crate::vk::*;
use crate::{attaccata, butta, di, elenca, fila, nuovo, Ali, CARICATORE};
use h3d::quadro::Registro;
use haiku_gpu::hal::{Cmd, Gpu, Span, Work};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Nanosecondi di un orologio che va sempre avanti, lo stesso di `CLOCK_MONOTONIC`.
pub fn adesso() -> u64 {
    extern "C" {
        fn clock_gettime(quale: i32, t: *mut [i64; 2]) -> i32;
    }
    let mut t = [0i64; 2];
    // SAFETY: secondi e nanosecondi, a 64 bit.
    unsafe { clock_gettime(1, &mut t) };
    t[0] as u64 * 1_000_000_000 + t[1] as u64
}

/// L'orologio della scheda e quello del processore sono lo stesso.
pub unsafe extern "system" fn vkGetPhysicalDeviceCalibrateableTimeDomainsKHR(_: VkPhysicalDevice, n: *mut u32, p: *mut VkTimeDomainKHR) -> VkResult {
    elenca(&[VK_TIME_DOMAIN_DEVICE_KHR, VK_TIME_DOMAIN_CLOCK_MONOTONIC_KHR], n, p)
}
pub unsafe extern "system" fn vkGetCalibratedTimestampsKHR(_: VkDevice, n: u32, _: *const VkCalibratedTimestampInfoKHR, t: *mut u64, scarto: *mut u64) -> VkResult {
    std::slice::from_raw_parts_mut(t, n as usize).fill(adesso());
    *scarto = 1;
    VK_SUCCESS
}

/// Chi aspetta che qualcosa cambi, e chi lo dice. Una campana sola per tutti: chi si sveglia guarda se tocca a lui.
static CAMPANA: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
pub fn cambia<T>(f: impl FnOnce() -> T) -> T {
    let _g = CAMPANA.0.lock().unwrap();
    let r = f();
    CAMPANA.1.notify_all();
    r
}
/// Aspetta al massimo `ns` nanosecondi.
pub fn aspetta(ns: u64, pronto: impl Fn() -> bool) -> VkResult {
    if pronto() {
        return VK_SUCCESS;
    }
    // Un numero enorme vuol dire per sempre.
    let fine = Instant::now().checked_add(Duration::from_nanos(ns.min(1 << 60)));
    let mut g = CAMPANA.0.lock().unwrap();
    while !pronto() {
        let resta = fine.map_or(Duration::from_secs(3600), |f| f.saturating_duration_since(Instant::now()));
        if resta.is_zero() {
            return VK_TIMEOUT;
        }
        g = CAMPANA.1.wait_timeout(g, resta).unwrap().0;
    }
    VK_SUCCESS
}

pub struct Recinto(AtomicBool);
pub unsafe fn accendi(r: VkFence) {
    cambia(|| di::<Recinto>(r).0.store(true, Release));
}
/// Il numero di un semaforo; quelli semplici non ne hanno.
pub struct Semaforo(Option<AtomicU64>);
impl Semaforo {
    fn arrivato(&self, v: u64) -> bool {
        self.0.as_ref().is_none_or(|n| n.load(Acquire) >= v)
    }
    fn segnala(&self, v: u64) {
        if let Some(n) = &self.0 {
            n.fetch_max(v, Release);
        }
    }
}
pub struct Evento(AtomicBool);
impl Evento {
    pub fn segna(&self, v: bool) {
        cambia(|| self.0.store(v, Release));
    }
    pub fn aspetta(&self) {
        aspetta(!0, || self.0.load(Acquire));
    }
}

/// Un invio.
#[derive(Default)]
struct Lavoro {
    aspetta: Vec<(u64, u64)>,
    comandi: Vec<u64>,
    /// Da che catena si mostra, e quale immagine.
    mostra: Vec<(VkSwapchainKHR, u32)>,
    segnala: Vec<(u64, u64)>,
    recinto: u64,
}
#[repr(C)]
pub struct Coda {
    caricatore: usize,
    fila: Mutex<(VecDeque<Lavoro>, bool)>,
    nuovo: Condvar,
    /// Quanti lavori sono stati dati, e quanti sono finiti.
    dati: AtomicU64,
    finiti: AtomicU64,
}
impl Default for Coda {
    fn default() -> Self {
        Coda { caricatore: CARICATORE, fila: Mutex::default(), nuovo: Condvar::new(), dati: AtomicU64::new(0), finiti: AtomicU64::new(0) }
    }
}
impl Coda {
    fn manda(&self, l: Lavoro) {
        self.dati.fetch_add(1, Relaxed);
        self.fila.lock().unwrap().0.push_back(l);
        self.nuovo.notify_one();
    }
    pub fn mostra(&self, mostra: Vec<(VkSwapchainKHR, u32)>) {
        self.manda(Lavoro { mostra, ..Default::default() });
    }
    pub fn fine(&self) {
        self.fila.lock().unwrap().1 = true;
        self.nuovo.notify_one();
    }
    pub fn finita(&self) {
        let n = self.dati.load(Relaxed);
        aspetta(!0, || self.finiti.load(Acquire) >= n);
    }
    /// Ciò che fa il filo della coda, fino alla fine del dispositivo.
    pub fn gira(&self, d: &Dispositivo) {
        loop {
            let mut f = self.fila.lock().unwrap();
            let l = loop {
                match f.0.pop_front() {
                    Some(l) => break l,
                    None if f.1 => return,
                    None => f = self.nuovo.wait(f).unwrap(),
                }
            };
            drop(f);
            // SAFETY: gli oggetti di un invio vivono finché non è finito.
            unsafe {
                for (s, v) in l.aspetta {
                    let s = di::<Semaforo>(s);
                    aspetta(!0, || s.arrivato(v));
                }
                l.comandi.iter().for_each(|c| esegui(d, di(*c)));
                l.mostra.iter().for_each(|(c, k)| di::<Catena>(*c).mostra(d, *k));
                cambia(|| {
                    l.segnala.iter().for_each(|(s, v)| di::<Semaforo>(*s).segnala(*v));
                    if l.recinto != 0 {
                        di::<Recinto>(l.recinto).0.store(true, Release);
                    }
                    self.finiti.fetch_add(1, Release);
                });
            }
        }
    }
}

/// Fa i comandi di un elenco: quelli per la scheda insieme, fino a uno che tocca al processore.
pub fn esegui(d: &Dispositivo, c: &Comandi) {
    let mut gpu = d.gpu.clone();
    let tutta = Span { mem: d.tutta, off: 0, len: d.lunga };
    let bufs = [tutta; 2];
    let tutto = Work::COMPUTE.or(Work::COPY);
    let span = |off, len| Span { mem: d.tutta, off, len };
    let mut salta = 0;
    let mut pronti: Vec<Cmd> = Vec::new();
    let mut manda = |v: &mut Vec<Cmd>| {
        if !v.is_empty() {
            let punto = gpu.linee().next(0);
            if let Err(e) = gpu.submit(0, v, &[], punto).and_then(|_| gpu.poll()) {
                crate::dire(|| format!("lancio: {e:?}"));
            }
            v.clear();
        }
    };
    for p in &c.passi {
        if salta > 0 {
            salta -= 1;
            continue;
        }
        match p {
            Passo::Lancio { pipe, params, fili } => pronti.push(Cmd::Dispatch { pipe: *pipe, params, bufs: &bufs, first: 0, threads: *fili }),
            Passo::Copia { da, a, n } => pronti.push(Cmd::Copy { src: span(*da, *n), dst: span(*a, *n) }),
            Passo::Riempi { a, n, v } => pronti.push(Cmd::Fill { dst: span(*a, *n), value: *v }),
            Passo::Aspetta => pronti.push(Cmd::Barrier { after: tutto, before: tutto }),
            Passo::Orologio { a } => pronti.push(Cmd::Timestamp { dst: span(*a, 8) }),
            Passo::LancioDa { pipe, tavola, blocco, da } => {
                manda(&mut pronti);
                // SAFETY: tre parole di un buffer dell'app.
                let n: [u32; 3] = unsafe { d.parole((da / 4) as u32, 3) }.try_into().unwrap();
                let mut tutti = Vec::new();
                lanci(*blocco, [0; 3], n, &mut |[bx, by, bz], [x, y, z], fili| tutti.push(([*tavola, x, y, z, bx, by, bz], fili)));
                manda(&mut tutti.iter().map(|(params, fili)| Cmd::Dispatch { pipe: *pipe, params, bufs: &bufs, first: 0, threads: *fili }).collect());
            }
            Passo::Ospite(f) => {
                manda(&mut pronti);
                f(d);
            }
            Passo::Se { se: Se { dove, inverso }, passi } => {
                manda(&mut pronti);
                // SAFETY: una parola di un buffer dell'app.
                if (unsafe { d.parole(*dove, 1) }[0] != 0) == *inverso {
                    salta = *passi;
                }
            }
            Passo::Quadro(r) => {
                manda(&mut pronti);
                d.disegna(r);
            }
            // Un secondario non si manda da solo.
            Passo::Dentro(_) => {}
        }
    }
    manda(&mut pronti);
}

impl Dispositivo {
    /// Manda dei disegni. Le memorie di lavoro sono una per tutti: lo fa solo il filo della coda.
    pub fn disegna(&self, r: &Registro) {
        let (mut gpu, mut motore) = (self.gpu.clone(), self.motore.lock().unwrap());
        let mut manda = || {
            let (tutta, punto) = (Span { mem: self.tutta, off: 0, len: self.lunga }, gpu.linee().next(0));
            motore.manda(&mut gpu, r, tutta, 0, &[], punto)?;
            gpu.poll()
        };
        if let Err(e) = manda() {
            crate::dire(|| format!("disegno: {e:?}"));
        }
    }
}

// ---- Invii.

pub unsafe extern "system" fn vkQueueSubmit(q: VkQueue, n: u32, i: *const VkSubmitInfo, r: VkFence) -> VkResult {
    let q = di::<Coda>(q as u64);
    for i in fila(i, n) {
        let t = attaccata::<VkTimelineSemaphoreSubmitInfo>(i.pNext, VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO);
        let (a, s) = t.map_or((&[][..], &[][..]), |t| (fila(t.pWaitSemaphoreValues, t.waitSemaphoreValueCount), fila(t.pSignalSemaphoreValues, t.signalSemaphoreValueCount)));
        let coppie = |s: &[VkSemaphore], v: &[u64]| s.iter().enumerate().map(|(k, s)| (*s, v.get(k).copied().unwrap_or(0))).collect();
        q.manda(Lavoro {
            aspetta: coppie(fila(i.pWaitSemaphores, i.waitSemaphoreCount), a),
            comandi: fila(i.pCommandBuffers, i.commandBufferCount).iter().map(|c| *c as u64).collect(),
            segnala: coppie(fila(i.pSignalSemaphores, i.signalSemaphoreCount), s),
            ..Default::default()
        });
    }
    if r != 0 {
        q.manda(Lavoro { recinto: r, ..Default::default() });
    }
    VK_SUCCESS
}
pub unsafe extern "system" fn vkQueueSubmit2(q: VkQueue, n: u32, i: *const VkSubmitInfo2, r: VkFence) -> VkResult {
    let q = di::<Coda>(q as u64);
    for i in fila(i, n) {
        let coppie = |s: &[VkSemaphoreSubmitInfo]| s.iter().map(|s| (s.semaphore, s.value)).collect();
        q.manda(Lavoro {
            aspetta: coppie(fila(i.pWaitSemaphoreInfos, i.waitSemaphoreInfoCount)),
            comandi: fila(i.pCommandBufferInfos, i.commandBufferInfoCount).iter().map(|c| c.commandBuffer as u64).collect(),
            segnala: coppie(fila(i.pSignalSemaphoreInfos, i.signalSemaphoreInfoCount)),
            ..Default::default()
        });
    }
    if r != 0 {
        q.manda(Lavoro { recinto: r, ..Default::default() });
    }
    VK_SUCCESS
}
/// Un'immagine con una memoria per ogni suo pezzo: non le offriamo, e senza nessuno può chiamarla.
pub unsafe extern "system" fn vkQueueBindSparse(_: VkQueue, _: u32, _: *const VkBindSparseInfo, _: VkFence) -> VkResult {
    VK_ERROR_FEATURE_NOT_PRESENT
}
pub unsafe extern "system" fn vkQueueWaitIdle(q: VkQueue) -> VkResult {
    di::<Coda>(q as u64).finita();
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDeviceWaitIdle(d: VkDevice) -> VkResult {
    di::<Dispositivo>(d as u64).coda.finita();
    VK_SUCCESS
}

// ---- Recinti, semafori, eventi.

pub unsafe extern "system" fn vkCreateFence(_: VkDevice, i: *const VkFenceCreateInfo, _: Ali, r: *mut VkFence) -> VkResult {
    *r = nuovo(Recinto(AtomicBool::new((*i).flags & VK_FENCE_CREATE_SIGNALED_BIT != 0)));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyFence(_: VkDevice, r: VkFence, _: Ali) {
    butta::<Recinto>(r);
}
pub unsafe extern "system" fn vkResetFences(_: VkDevice, n: u32, r: *const VkFence) -> VkResult {
    fila(r, n).iter().for_each(|r| di::<Recinto>(*r).0.store(false, Release));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetFenceStatus(_: VkDevice, r: VkFence) -> VkResult {
    if di::<Recinto>(r).0.load(Acquire) { VK_SUCCESS } else { VK_NOT_READY }
}
pub unsafe extern "system" fn vkWaitForFences(_: VkDevice, n: u32, r: *const VkFence, tutti: VkBool32, ns: u64) -> VkResult {
    let r = fila(r, n);
    let vero = |r: &VkFence| di::<Recinto>(*r).0.load(Acquire);
    aspetta(ns, || if tutti != 0 { r.iter().all(vero) } else { r.iter().any(vero) })
}
pub unsafe extern "system" fn vkCreateSemaphore(_: VkDevice, i: *const VkSemaphoreCreateInfo, _: Ali, s: *mut VkSemaphore) -> VkResult {
    let t = attaccata::<VkSemaphoreTypeCreateInfo>((*i).pNext, VK_STRUCTURE_TYPE_SEMAPHORE_TYPE_CREATE_INFO);
    *s = nuovo(Semaforo(t.filter(|t| t.semaphoreType == VK_SEMAPHORE_TYPE_TIMELINE).map(|t| AtomicU64::new(t.initialValue))));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroySemaphore(_: VkDevice, s: VkSemaphore, _: Ali) {
    butta::<Semaforo>(s);
}
pub unsafe extern "system" fn vkGetSemaphoreCounterValue(_: VkDevice, s: VkSemaphore, v: *mut u64) -> VkResult {
    *v = di::<Semaforo>(s).0.as_ref().map_or(0, |n| n.load(Acquire));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkSignalSemaphore(_: VkDevice, i: *const VkSemaphoreSignalInfo) -> VkResult {
    cambia(|| di::<Semaforo>((*i).semaphore).segnala((*i).value));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkWaitSemaphores(_: VkDevice, i: *const VkSemaphoreWaitInfo, ns: u64) -> VkResult {
    let (s, v) = (fila((*i).pSemaphores, (*i).semaphoreCount), fila((*i).pValues, (*i).semaphoreCount));
    let vero = |(s, v): (&VkSemaphore, &u64)| di::<Semaforo>(*s).arrivato(*v);
    aspetta(ns, || if (*i).flags & VK_SEMAPHORE_WAIT_ANY_BIT != 0 { s.iter().zip(v).any(vero) } else { s.iter().zip(v).all(vero) })
}
pub unsafe extern "system" fn vkCreateEvent(_: VkDevice, _: *const VkEventCreateInfo, _: Ali, e: *mut VkEvent) -> VkResult {
    *e = nuovo(Evento(AtomicBool::new(false)));
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyEvent(_: VkDevice, e: VkEvent, _: Ali) {
    butta::<Evento>(e);
}
pub unsafe extern "system" fn vkGetEventStatus(_: VkDevice, e: VkEvent) -> VkResult {
    if di::<Evento>(e).0.load(Acquire) { VK_EVENT_SET } else { VK_EVENT_RESET }
}
pub unsafe extern "system" fn vkSetEvent(_: VkDevice, e: VkEvent) -> VkResult {
    di::<Evento>(e).segna(true);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkResetEvent(_: VkDevice, e: VkEvent) -> VkResult {
    di::<Evento>(e).segna(false);
    VK_SUCCESS
}

// ---- Domande: nella memoria del dispositivo ognuna ha i suoi valori, a 64 bit, e dopo se ci sono.

pub struct Domande {
    pub tipo: VkQueryType,
    da: u64,
    quante: u32,
}
impl Domande {
    fn valori(&self) -> usize {
        if self.tipo == VK_QUERY_TYPE_TRANSFORM_FEEDBACK_STREAM_EXT { 2 } else { 1 }
    }
    /// Byte di una domanda.
    pub fn lunga(&self) -> u64 {
        self.valori() as u64 * 8 + 8
    }
    pub fn posto(&self, k: u32) -> u64 {
        self.da + k as u64 * self.lunga()
    }
    /// Dove si dice che ci sono.
    pub fn pronta(&self, k: u32) -> u64 {
        self.posto(k + 1) - 8
    }
    /// Copia le risposte dove l'app le vuole.
    pub unsafe fn leggi(&self, d: &Dispositivo, da: u32, n: u32, a: *mut u8, passo: u64, come: VkQueryResultFlags) -> VkResult {
        let (mut esito, valori) = (VK_SUCCESS, self.valori());
        for k in 0..n {
            let q = d.posto(self.posto(da + k)) as *const AtomicU64;
            let ce = || (*q.add(valori)).load(Acquire) != 0;
            if come & VK_QUERY_RESULT_WAIT_BIT != 0 {
                aspetta(!0, ce);
            }
            let (ce, a) = (ce(), a.add((k as u64 * passo) as usize));
            let metti = |posto: usize, v: u64| if come & VK_QUERY_RESULT_64_BIT != 0 { (a as *mut u64).add(posto).write_unaligned(v) } else { (a as *mut u32).add(posto).write_unaligned(v as u32) };
            if ce || come & VK_QUERY_RESULT_PARTIAL_BIT != 0 {
                (0..valori).for_each(|i| metti(i, (*q.add(i)).load(Acquire)));
            } else {
                esito = VK_NOT_READY;
            }
            if come & VK_QUERY_RESULT_WITH_AVAILABILITY_BIT != 0 {
                metti(valori, ce as u64);
            }
        }
        esito
    }
}
pub unsafe extern "system" fn vkCreateQueryPool(d: VkDevice, i: *const VkQueryPoolCreateInfo, _: Ali, p: *mut VkQueryPool) -> VkResult {
    let mut v = Domande { tipo: (*i).queryType, da: 0, quante: (*i).queryCount };
    let Some(da) = di::<Dispositivo>(d as u64).prendi(v.posto(v.quante)) else { return VK_ERROR_OUT_OF_DEVICE_MEMORY };
    v.da = da;
    *p = nuovo(v);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyQueryPool(d: VkDevice, p: VkQueryPool, _: Ali) {
    if p != 0 {
        let v = di::<Domande>(p);
        di::<Dispositivo>(d as u64).rendi(v.da, v.quante as u64 * v.lunga());
        butta::<Domande>(p);
    }
}
pub unsafe extern "system" fn vkResetQueryPool(d: VkDevice, p: VkQueryPool, da: u32, n: u32) {
    let p = di::<Domande>(p);
    di::<Dispositivo>(d as u64).parole((p.posto(da) / 4) as u32, n * (p.lunga() / 4) as u32).fill(0);
}
pub unsafe extern "system" fn vkGetQueryPoolResults(d: VkDevice, p: VkQueryPool, da: u32, n: u32, _: usize, a: *mut c_void, passo: VkDeviceSize, come: VkQueryResultFlags) -> VkResult {
    di::<Domande>(p).leggi(di(d as u64), da, n, a.cast(), passo, come)
}
