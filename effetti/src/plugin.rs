//! Un effetto al lavoro dentro un altro programma. Due fili: quello che suona (`process`, `flush`) e quello
//! della finestra (tutto il resto). In comune hanno i valori voluti, che sono numeri atomici, due posti dove
//! passarsi un effetto (`nuovo` da montare, `vecchio` da buttare), i segni di ciò che muove la nostra finestra e
//! le misure di ciò che passa.
use crate::comandi::{con_orecchio, Comando, Muove};
use crate::Voce;
use clap_sys::{audio_buffer::*, events::*, ext::audio_ports::*, ext::configurable_audio_ports::*, ext::latency::*, ext::params::*, ext::state::*, ext::tail::*, fixedpoint::*, host::*, id::*, plugin::*, process::*, stream::*};
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU8, Ordering::*};
use prisma::audio::dsp::{Effect, Knobs, Probe};
use prisma::audio::fx::{Fx, Hear, Time};

/// Quanti campioni si lavorano per volta.
const PEZZO: usize = 1024;

/// Che cosa dire al programma di un comando mosso dalla nostra finestra.
pub const INIZIO: u8 = 1;
pub const VALE: u8 = 2;
pub const FINE: u8 = 4;

pub struct Plugin {
    clap: clap_plugin,
    pub host: *const clap_host,
    pub voce: &'static Voce,
    /// I valori voluti, nell'ordine di `Voce::comandi`.
    voluti: Vec<AtomicU32>,
    /// Canali che entrano, che escono e dell'altra traccia.
    canali: [AtomicU32; 3],
    ritardo: AtomicU32,
    frequenza: AtomicU32,
    da_rifare: AtomicBool,
    /// Ci siamo ancora: lo guarda chi è stato chiamato per dopo.
    #[cfg(target_os = "macos")]
    vivo: std::sync::Arc<std::sync::Mutex<bool>>,
    nuovo: AtomicPtr<Fx>,
    vecchio: AtomicPtr<Fx>,
    /// Per ogni comando, ciò che il programma non sa ancora; `mossi` dice se c'è qualcosa.
    segni: Vec<AtomicU8>,
    mossi: AtomicBool,
    pub misure: Misure,
    battito: AtomicU32,
    /// Del filo della finestra.
    #[cfg(feature = "finestra")]
    pub aperta: UnsafeCell<Option<crate::vetro::Aperta>>,
    /// Di chi suona; da fermo, di chi accende e spegne.
    suono: UnsafeCell<Option<Suono>>,
}

/// Le ultime misure di ciò che entra ed esce, sessanta al secondo: le scrive chi suona, le legge la finestra.
/// Una riscritta mentre si legge è un pixel storto per un attimo.
pub struct Misure {
    v: [[AtomicU32; 5]; 64],
    n: AtomicU32,
}

impl Misure {
    pub fn scritte(&self) -> u32 {
        self.n.load(Acquire)
    }
    fn scrivi(&self, m: Probe) {
        let n = self.n.load(Relaxed);
        for (a, v) in self.v[n as usize % 64].iter().zip([m.input[0], m.input[1], m.output[0], m.output[1], m.gain]) {
            a.store(v.to_bits(), Relaxed);
        }
        self.n.store(n.wrapping_add(1), Release);
    }
    /// La prossima dopo le `lette`; chi è rimasto indietro salta avanti.
    pub fn leggi(&self, lette: &mut u32) -> Option<Probe> {
        let n = self.scritte();
        if *lette == n {
            return None;
        }
        if n.wrapping_sub(*lette) > 60 {
            *lette = n.wrapping_sub(60);
        }
        let v = [0, 1, 2, 3, 4].map(|k| f32::from_bits(self.v[*lette as usize % 64][k].load(Relaxed)));
        *lette = lette.wrapping_add(1);
        Some(Probe { input: [v[0], v[1]], output: [v[2], v[3]], gain: v[4] })
    }
}

struct Suono {
    fx: Box<Fx>,
    /// Quello che lo sostituisce: prima si riempie in silenzio, poi entra in dissolvenza. Quanti campioni mancano.
    dopo: Option<(Box<Fx>, usize)>,
    sfuma: usize,
    /// Campioni dall'ultima misura.
    conta: usize,
    valori: Vec<f32>,
    /// Entra ed esce, l'altra traccia, e la copia per quello che arriva.
    b: [[f32; PEZZO]; 6],
}

pub fn nuovo(voce: &'static Voce, desc: *const clap_plugin_descriptor, host: *const clap_host) -> *const clap_plugin {
    let p = Box::new(Plugin {
        clap: clap_plugin {
            desc,
            plugin_data: null_mut(),
            init: Some(init),
            destroy: Some(destroy),
            activate: Some(activate),
            deactivate: Some(deactivate),
            start_processing: Some(start),
            stop_processing: Some(stop),
            reset: Some(reset),
            process: Some(process),
            get_extension: Some(extension),
            on_main_thread: Some(on_main_thread),
        },
        host,
        voce,
        voluti: voce.comandi.iter().map(|c| AtomicU32::new(c.p.def.to_bits())).collect(),
        canali: [2, 2, 2].map(AtomicU32::new),
        ritardo: AtomicU32::new(0),
        frequenza: AtomicU32::new(48_000f32.to_bits()),
        da_rifare: AtomicBool::new(false),
        #[cfg(target_os = "macos")]
        vivo: std::sync::Arc::new(std::sync::Mutex::new(true)),
        nuovo: AtomicPtr::new(null_mut()),
        vecchio: AtomicPtr::new(null_mut()),
        segni: voce.comandi.iter().map(|_| AtomicU8::new(0)).collect(),
        mossi: AtomicBool::new(false),
        misure: Misure { v: [const { [const { AtomicU32::new(0) }; 5] }; 64], n: AtomicU32::new(0) },
        battito: AtomicU32::new(120f32.to_bits()),
        #[cfg(feature = "finestra")]
        aperta: UnsafeCell::new(None),
        suono: UnsafeCell::new(None),
    });
    let p = Box::into_raw(p);
    unsafe {
        (*p).clap.plugin_data = p as _;
        &(*p).clap
    }
}

pub unsafe fn io<'a>(p: *const clap_plugin) -> &'a Plugin {
    &*((*p).plugin_data as *const Plugin)
}

impl Plugin {
    pub fn valore(&self, i: usize) -> f32 {
        f32::from_bits(self.voluti[i].load(Relaxed))
    }

    #[cfg(feature = "finestra")]
    pub fn bpm(&self) -> f32 {
        f32::from_bits(self.battito.load(Relaxed))
    }

    pub unsafe fn parte<T>(&self, id: &CStr) -> Option<&T> {
        ((*self.host).get_extension?(self.host, id.as_ptr()) as *const T).as_ref()
    }

    /// Dalla nostra finestra: un valore nuovo, e se la mano comincia o finisce. `manda` lo fa partire.
    #[cfg(feature = "finestra")]
    pub fn muovi(&self, k: usize, v: Option<f32>, segni: u8) {
        if let Some(v) = v {
            self.voluti[k].store(v.to_bits(), Relaxed);
            self.da_rifare.fetch_or(self.voce.comandi[k].pesa, Release);
        }
        self.segni[k].fetch_or(segni, Release);
        self.mossi.store(true, Release);
    }

    /// Ciò che si è mosso va a chi suona; al programma lo dice lui, o `flush` se è fermo.
    #[cfg(feature = "finestra")]
    pub fn manda(&self) {
        if self.mossi.load(Acquire) {
            self.sistema();
            unsafe { self.parte::<clap_host_params>(CLAP_EXT_PARAMS).and_then(|h| h.request_flush).map(|f| f(self.host)) };
        }
    }

    /// Porta a chi suona, e racconta al programma, ciò che ha mosso la nostra finestra.
    unsafe fn racconta(&self, s: Option<&mut Suono>, o: *const clap_output_events) {
        if !self.mossi.swap(false, AcqRel) {
            return;
        }
        let di = o.as_ref().and_then(|o| o.try_push).map(|f| move |h: *const clap_event_header| f(o, h));
        let testa = |size: usize, type_| clap_event_header { size: size as u32, time: 0, space_id: CLAP_CORE_EVENT_SPACE_ID, type_, flags: 0 };
        let mut s = s;
        for ((k, c), m) in self.voce.comandi.iter().enumerate().zip(&self.segni) {
            let m = m.swap(0, AcqRel);
            if m == 0 {
                continue;
            }
            let v = self.valore(k);
            if let (Muove::Valore(i), false, Some(s)) = (c.muove, c.pesa, &mut s) {
                s.valori[i] = v;
            }
            let Some(di) = &di else { continue };
            let mano = |t| di(&clap_event_param_gesture { header: testa(size_of::<clap_event_param_gesture>(), t), param_id: c.id } as *const _ as _);
            if m & INIZIO != 0 {
                mano(CLAP_EVENT_PARAM_GESTURE_BEGIN);
            }
            if m & VALE != 0 {
                let e = clap_event_param_value { header: testa(size_of::<clap_event_param_value>(), CLAP_EVENT_PARAM_VALUE), param_id: c.id, cookie: (k + 1) as _, note_id: -1, port_index: -1, channel: -1, key: -1, value: c.fuori(v) };
                di(&e as *const _ as _);
            }
            if m & FINE != 0 {
                mano(CLAP_EVENT_PARAM_GESTURE_END);
            }
        }
        if let Some(s) = s {
            self.gira(s);
        }
    }

    fn trova(&self, id: u32) -> Option<(usize, &'static Comando)> {
        self.voce.comandi.iter().enumerate().find(|(_, c)| c.id == id)
    }

    /// Un effetto coi valori voluti. Chiede memoria: mai mentre si suona.
    fn monta(&self) -> Fx {
        let mut f = Fx::new(self.voce.info, f32::from_bits(self.frequenza.load(Relaxed)));
        let v: Vec<(usize, f32)> = self.voce.comandi.iter().enumerate().filter_map(|(k, c)| if let Muove::Valore(i) = c.muove { Some((i, self.valore(k))) } else { None }).collect();
        f.load(&v);
        self.cornice(&mut f);
        f
    }

    fn cornice(&self, f: &mut Fx) {
        for (k, c) in self.voce.comandi.iter().take(6).enumerate() {
            let v = self.valore(k);
            match c.muove {
                Muove::Spento => f.on = v < 0.5,
                Muove::Quanto => f.mix = v / 100.0,
                Muove::Esce => f.out = 10f32.powf(v / 20.0),
                Muove::Sente => f.hear = [Hear::After, Hear::Before, Hear::Delta][v as usize],
                Muove::Pari => f.even = v > 0.5,
                Muove::Ascolta | Muove::Valore(_) => {}
            }
        }
    }

    /// I valori sono altri: il programma li rilegga.
    fn rilegga(&self) {
        unsafe { self.parte::<clap_host_params>(CLAP_EXT_PARAMS).and_then(|h| h.rescan).map(|f| f(self.host, CLAP_PARAM_RESCAN_VALUES)) };
    }

    fn sveglia(&self) {
        self.da_rifare.store(true, Release);
        unsafe { (*self.host).request_callback.map(|f| f(self.host)) };
    }

    /// Butta ciò che chi suona ha lasciato e, se serve, gli prepara l'effetto nuovo.
    fn sistema(&self) {
        drop(presa(&self.vecchio));
        if !self.da_rifare.swap(false, AcqRel) || unsafe { (*self.suono.get()).is_none() } {
            return;
        }
        let f = self.monta();
        if f.delay() as u32 != self.ritardo.load(Relaxed) {
            unsafe { (*self.host).request_restart.map(|f| f(self.host)) };
            return;
        }
        let prima = self.nuovo.swap(Box::into_raw(Box::new(f)), AcqRel);
        if !prima.is_null() {
            drop(unsafe { Box::from_raw(prima) });
        }
    }

    /// I comandi che arrivano: `fino` è il primo istante che non interessa ancora. Dà l'istante del prossimo.
    unsafe fn ascolta(&self, ev: *const clap_input_events, da: &mut u32, fino: u32, s: Option<&mut Suono>) -> u32 {
        let (Some(ev), mut gira, mut pesa) = (ev.as_ref(), false, false) else { return u32::MAX };
        let (Some(size), Some(get)) = (ev.size, ev.get) else { return u32::MAX };
        let (n, mut poi, mut s) = (size(ev), u32::MAX, s);
        while *da < n {
            let h = get(ev, *da);
            if let Some(h) = h.as_ref() {
                if h.time > fino {
                    poi = h.time;
                    break;
                }
                if h.space_id == CLAP_CORE_EVENT_SPACE_ID && h.type_ == CLAP_EVENT_PARAM_VALUE {
                    let e = &*(h as *const clap_event_header as *const clap_event_param_value);
                    // Il programma ridà il segno lasciato in `info`: il posto più uno.
                    let k = (e.cookie as usize).wrapping_sub(1);
                    let c = self.voce.comandi.get(k).filter(|c| c.id == e.param_id).map(|c| (k, c)).or_else(|| self.trova(e.param_id));
                    if let Some((k, c)) = c {
                        let v = c.dentro(e.value);
                        self.voluti[k].store(v.to_bits(), Relaxed);
                        match (c.muove, &mut s) {
                            (Muove::Valore(_), _) if c.pesa => pesa = true,
                            (Muove::Valore(i), Some(s)) => s.valori[i] = v,
                            _ => {}
                        }
                        gira = true;
                    }
                }
            }
            *da += 1;
        }
        if let (true, Some(s)) = (gira, s) {
            self.gira(s);
            if pesa {
                self.sveglia();
            }
        }
        poi
    }

    /// Porta i valori a chi suona: scivolano in venti millesimi di secondo.
    fn gira(&self, s: &mut Suono) {
        self.cornice(&mut s.fx);
        let f = match &mut s.dopo {
            Some((f, _)) => {
                self.cornice(f);
                f
            }
            None => &mut s.fx,
        };
        f.turn(&Knobs { id: self.voce.info.id, shape: 0, values: &s.valori, mix: [f.mix, f.out] });
    }

    /// Prende l'effetto preparato, se quello di prima ha finito di uscire.
    fn cambia(&self, s: &mut Suono) {
        if s.dopo.is_some() || !self.vecchio.load(Acquire).is_null() {
            return;
        }
        let Some(f) = presa(&self.nuovo) else { return };
        for (k, c) in self.voce.comandi.iter().enumerate() {
            if let Muove::Valore(i) = c.muove {
                s.valori[i] = if c.pesa { f.values()[i] } else { self.valore(k) };
            }
        }
        if f.knobs().map(|k| k.shape) == s.fx.knobs().map(|k| k.shape) {
            self.butta(f);
        } else {
            let n = f.delay() + 2 * s.sfuma;
            s.dopo = Some((f, n));
        }
        self.gira(s);
    }

    fn butta(&self, f: Box<Fx>) {
        self.vecchio.store(Box::into_raw(f), Release);
        unsafe { (*self.host).request_callback.map(|f| f(self.host)) };
    }

    fn pezzo(&self, s: &mut Suono, da: usize, a: usize, orecchio: bool, t: Time) {
        let [l, r, kl, kr, l2, r2] = &mut s.b;
        let (l, r, l2, r2) = (&mut l[da..a], &mut r[da..a], &mut l2[da..a], &mut r2[da..a]);
        let side = orecchio.then_some([&kl[da..a], &kr[da..a]]);
        if let Some((f, manca)) = &mut s.dopo {
            l2.copy_from_slice(l);
            r2.copy_from_slice(r);
            f.process(l2, r2, side, t);
            s.fx.process(l, r, side, t);
            for ((x, y), (x2, y2)) in l.iter_mut().zip(r.iter_mut()).zip(l2.iter().zip(r2.iter())) {
                let k = 1.0 - (*manca as f32 / s.sfuma as f32).min(1.0);
                (*x, *y) = (*x + (x2 - *x) * k, *y + (y2 - *y) * k);
                *manca = manca.saturating_sub(1);
            }
            if *manca == 0 {
                if let Some((f, _)) = s.dopo.take() {
                    self.butta(core::mem::replace(&mut s.fx, f));
                }
            }
        } else {
            s.fx.process(l, r, side, t);
        }
        s.conta += a - da;
        let ogni = s.sfuma * 5 / 3;
        while s.conta >= ogni.max(1) {
            s.conta -= ogni.max(1);
            s.fx.probe().into_iter().for_each(|m| self.misure.scrivi(m));
        }
    }

    fn scrive(&self) -> String {
        let mut s = format!("effetto {}\n", self.voce.info.id);
        for (k, c) in self.voce.comandi.iter().enumerate() {
            s += &format!("{}={}\n", c.chiave, self.valore(k));
        }
        s
    }

    fn legge(&self, t: &str) -> bool {
        let mut righe = t.lines();
        if righe.next().and_then(|r| r.strip_prefix("effetto ")) != Some(self.voce.info.id) {
            return false;
        }
        let scritti: Vec<(&str, f32)> = righe.filter_map(|r| r.split_once('=')).filter_map(|(k, v)| Some((k, v.parse::<f32>().ok().filter(|v| v.is_finite())?))).collect();
        for (k, c) in self.voce.comandi.iter().enumerate() {
            let v = scritti.iter().find(|(n, _)| *n == c.chiave).map_or(c.p.def, |(_, v)| v.clamp(c.p.min, c.p.max));
            self.voluti[k].store(v.to_bits(), Relaxed);
        }
        true
    }
}

fn presa(p: &AtomicPtr<Fx>) -> Option<Box<Fx>> {
    let f = p.swap(null_mut(), AcqRel);
    (!f.is_null()).then(|| unsafe { Box::from_raw(f) })
}

// ------------------------------------------------------------ la vita del plugin

unsafe extern "C" fn init(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn destroy(p: *const clap_plugin) {
    #[cfg(feature = "finestra")]
    crate::vetro::chiudi(p);
    let p = Box::from_raw((*p).plugin_data as *mut Plugin);
    #[cfg(target_os = "macos")]
    (*p.vivo.lock().unwrap_or_else(|e| e.into_inner()) = false);
    drop((presa(&p.nuovo), presa(&p.vecchio)));
}
unsafe extern "C" fn activate(p: *const clap_plugin, rate: f64, _: u32, _: u32) -> bool {
    let p = io(p);
    // Fuori di qui nessuna scheda lavora: meglio un suono storto che un effetto che non parte.
    let rate = (rate as f32).clamp(22_050.0, 768_000.0);
    p.frequenza.store(rate.to_bits(), Relaxed);
    p.da_rifare.store(false, Relaxed);
    let fx = Box::new(p.monta());
    p.ritardo.store(fx.delay() as u32, Relaxed);
    *p.suono.get() = Some(Suono { valori: fx.values().to_vec(), fx, dopo: None, sfuma: (rate * 0.01) as usize, conta: 0, b: [[0.0; PEZZO]; 6] });
    true
}
unsafe extern "C" fn deactivate(p: *const clap_plugin) {
    let p = io(p);
    *p.suono.get() = None;
    drop((presa(&p.nuovo), presa(&p.vecchio)));
}
unsafe extern "C" fn start(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn stop(_: *const clap_plugin) {}
unsafe extern "C" fn reset(p: *const clap_plugin) {
    if let Some(s) = &mut *io(p).suono.get() {
        s.fx.reset();
        if let Some((f, _)) = &mut s.dopo {
            f.reset();
        }
    }
}
unsafe extern "C" fn on_main_thread(p: *const clap_plugin) {
    io(p).sistema();
}

/// Finché vive, i numeri troppo piccoli per contare valgono zero: con quelli il processore va venti volte più piano.
struct Tondi(u64);

impl Tondi {
    fn nuovi() -> Tondi {
        let prima = Tondi::ora();
        Tondi::metti(prima | if cfg!(target_arch = "x86_64") { 0x8040 } else { 1 << 24 });
        Tondi(prima)
    }
    #[cfg(target_arch = "x86_64")]
    fn ora() -> u64 {
        let mut x = 0u32;
        unsafe { core::arch::asm!("stmxcsr [{}]", in(reg) &mut x, options(nostack, preserves_flags)) };
        x as u64
    }
    #[cfg(target_arch = "x86_64")]
    fn metti(x: u64) {
        let x = x as u32;
        unsafe { core::arch::asm!("ldmxcsr [{}]", in(reg) &x, options(nostack, preserves_flags, readonly)) };
    }
    #[cfg(target_arch = "aarch64")]
    fn ora() -> u64 {
        let x: u64;
        unsafe { core::arch::asm!("mrs {}, fpcr", out(reg) x, options(nomem, nostack, preserves_flags)) };
        x
    }
    #[cfg(target_arch = "aarch64")]
    fn metti(x: u64) {
        unsafe { core::arch::asm!("msr fpcr, {}", in(reg) x, options(nomem, nostack, preserves_flags)) };
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    fn ora() -> u64 {
        0
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    fn metti(_: u64) {}
}
impl Drop for Tondi {
    fn drop(&mut self) {
        Tondi::metti(self.0);
    }
}

/// Due canali da un ingresso: uno solo vale per tutti e due.
unsafe fn entra(b: &clap_audio_buffer, at: usize, n: usize, to: [&mut [f32; PEZZO]; 2]) -> bool {
    if b.data32.is_null() || b.channel_count == 0 {
        return false;
    }
    for (c, to) in to.into_iter().enumerate() {
        let from = *b.data32.add(c.min(b.channel_count as usize - 1));
        if from.is_null() {
            return false;
        }
        core::ptr::copy_nonoverlapping(from.add(at), to.as_mut_ptr(), n);
    }
    true
}

unsafe extern "C" fn process(p: *const clap_plugin, pr: *const clap_process) -> clap_process_status {
    let (p, pr) = (io(p), &*pr);
    let Some(s) = &mut *p.suono.get() else { return CLAP_PROCESS_ERROR };
    let (n, mut ev) = (pr.frames_count as usize, 0u32);
    if pr.audio_inputs_count == 0 || pr.audio_outputs_count == 0 || pr.audio_inputs.is_null() || pr.audio_outputs.is_null() {
        return CLAP_PROCESS_ERROR;
    }
    let (inp, out) = (&*pr.audio_inputs, &mut *pr.audio_outputs);
    let altra = (pr.audio_inputs_count > 1).then(|| &*pr.audio_inputs.add(1));
    if out.data32.is_null() || out.channel_count == 0 {
        return CLAP_PROCESS_ERROR;
    }
    let _tondi = Tondi::nuovi();
    p.cambia(s);
    let rate = f32::from_bits(p.frequenza.load(Relaxed)) as f64;
    let t0 = pr.transport.as_ref().map_or(Time::default(), |t| {
        let ha = |f| t.flags & f != 0;
        let beat = if ha(CLAP_TRANSPORT_HAS_BEATS_TIMELINE) { t.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64 } else { 0.0 };
        Time { bpm: if ha(CLAP_TRANSPORT_HAS_TEMPO) && t.tempo > 0.0 { t.tempo as f32 } else { 120.0 }, beat, rolling: ha(CLAP_TRANSPORT_IS_PLAYING) && ha(CLAP_TRANSPORT_HAS_BEATS_TIMELINE) }
    });
    p.battito.store(t0.bpm.to_bits(), Relaxed);
    let mut poi = p.ascolta(pr.in_events, &mut ev, 0, Some(s));
    p.racconta(Some(s), pr.out_events);
    let mut at = 0;
    while at < n {
        let len = (n - at).min(PEZZO);
        let [l, r, kl, kr, ..] = &mut s.b;
        if !entra(inp, at, len, [l, r]) {
            return CLAP_PROCESS_ERROR;
        }
        let vuole = p.voce.comandi.iter().take(6).position(|c| c.muove == Muove::Ascolta).is_some_and(|k| p.valore(k) > 0.5);
        let orecchio = vuole && altra.is_some_and(|b| entra(b, at, len, [kl, kr]));
        let mut da = 0;
        while da < len {
            let fino = (poi as usize).saturating_sub(at).clamp(da + 1, len).min(len);
            let fino = if poi as usize >= at + len { len } else { fino };
            let t = Time { beat: t0.beat + (at + da) as f64 / rate * t0.bpm as f64 / 60.0, ..t0 };
            p.pezzo(s, da, fino, orecchio, t);
            da = fino;
            if poi != u32::MAX && poi as usize <= at + da {
                poi = p.ascolta(pr.in_events, &mut ev, (at + da) as u32, Some(s));
            }
        }
        let uno = out.channel_count == 1;
        for c in 0..out.channel_count as usize {
            let to = *out.data32.add(c);
            if to.is_null() {
                continue;
            }
            for i in 0..len {
                *to.add(at + i) = if uno { 0.5 * (s.b[0][i] + s.b[1][i]) } else { s.b[c.min(1)][i] };
            }
        }
        at += len;
    }
    out.constant_mask = 0;
    CLAP_PROCESS_TAIL
}

// ------------------------------------------------------------ che cosa sa dire di sé

fn copia(s: &str, to: *mut c_char, posto: usize) -> bool {
    if to.is_null() || posto == 0 {
        return false;
    }
    let mut n = s.len().min(posto - 1);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, to, n);
        *to.add(n) = 0;
    }
    true
}

unsafe extern "C" fn extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    static PORTE: clap_plugin_audio_ports = clap_plugin_audio_ports { count: Some(porte), get: Some(porta) };
    static CANALI: clap_plugin_configurable_audio_ports = clap_plugin_configurable_audio_ports { can_apply_configuration: Some(puo), apply_configuration: Some(applica) };
    static COMANDI: clap_plugin_params = clap_plugin_params { count: Some(quanti), get_info: Some(info), get_value: Some(valore), value_to_text: Some(scritto), text_to_value: Some(letto), flush: Some(flush) };
    static STATO: clap_plugin_state = clap_plugin_state { save: Some(salva), load: Some(apre) };
    static RITARDO: clap_plugin_latency = clap_plugin_latency { get: Some(ritardo) };
    static CODA: clap_plugin_tail = clap_plugin_tail { get: Some(coda) };
    if id.is_null() {
        return null();
    }
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_AUDIO_PORTS {
        &raw const PORTE as _
    } else if id == CLAP_EXT_CONFIGURABLE_AUDIO_PORTS || id == CLAP_EXT_CONFIGURABLE_AUDIO_PORTS_COMPAT {
        &raw const CANALI as _
    } else if id == CLAP_EXT_PARAMS {
        &raw const COMANDI as _
    } else if id == CLAP_EXT_STATE {
        &raw const STATO as _
    } else if id == CLAP_EXT_LATENCY {
        &raw const RITARDO as _
    } else if id == CLAP_EXT_TAIL {
        &raw const CODA as _
    } else {
        #[cfg(feature = "finestra")]
        return crate::vetro::parte(id);
        #[cfg(not(feature = "finestra"))]
        null()
    }
}

unsafe extern "C" fn porte(p: *const clap_plugin, input: bool) -> u32 {
    1 + (input && con_orecchio(io(p).voce.info)) as u32
}
unsafe extern "C" fn porta(p: *const clap_plugin, i: u32, input: bool, o: *mut clap_audio_port_info) -> bool {
    if i >= porte(p, input) {
        return false;
    }
    let c = [0, 1, 2].map(|k| io(p).canali[k].load(Relaxed));
    let n = if i == 1 { c[2] } else { c[!input as usize] };
    let o = &mut *o;
    copia(if i == 1 { "Un'altra traccia" } else if input { "Entra" } else { "Esce" }, o.name.as_mut_ptr(), o.name.len());
    o.id = i;
    o.flags = if i == 0 { CLAP_AUDIO_PORT_IS_MAIN } else { 0 };
    o.channel_count = n;
    o.port_type = if n == 1 { CLAP_PORT_MONO } else { CLAP_PORT_STEREO }.as_ptr();
    o.in_place_pair = if i == 0 && c[0] == c[1] { 0 } else { CLAP_INVALID_ID };
    true
}

/// I canali chiesti, se si può: uno o due, e mai meno di quanti ne entrano.
unsafe fn chiesti(p: *const clap_plugin, r: *const clap_audio_port_configuration_request, n: u32) -> Option<[u32; 3]> {
    if io(p).suono.get().as_ref()?.is_some() || (r.is_null() && n > 0) {
        return None;
    }
    let mut c = [0, 1, 2].map(|k| io(p).canali[k].load(Relaxed));
    for i in 0..n as usize {
        let r = &*r.add(i);
        if r.port_index >= porte(p, r.is_input) || !(1..=2).contains(&r.channel_count) {
            return None;
        }
        c[if r.port_index == 1 { 2 } else { !r.is_input as usize }] = r.channel_count;
    }
    (c[0] <= c[1]).then_some(c)
}
unsafe extern "C" fn puo(p: *const clap_plugin, r: *const clap_audio_port_configuration_request, n: u32) -> bool {
    chiesti(p, r, n).is_some()
}
unsafe extern "C" fn applica(p: *const clap_plugin, r: *const clap_audio_port_configuration_request, n: u32) -> bool {
    chiesti(p, r, n).map(|c| c.iter().zip(&io(p).canali).for_each(|(n, c)| c.store(*n, Relaxed))).is_some()
}

unsafe extern "C" fn quanti(p: *const clap_plugin) -> u32 {
    io(p).voce.comandi.len() as u32
}
unsafe extern "C" fn info(p: *const clap_plugin, i: u32, o: *mut clap_param_info) -> bool {
    let Some(c) = io(p).voce.comandi.get(i as usize) else { return false };
    let o = &mut *o;
    o.id = c.id;
    o.cookie = (i as usize + 1) as _;
    o.flags = CLAP_PARAM_IS_AUTOMATABLE | if c.p.pick.is_empty() { 0 } else { CLAP_PARAM_IS_STEPPED | CLAP_PARAM_IS_ENUM } | if c.muove == Muove::Spento { CLAP_PARAM_IS_BYPASS } else { 0 };
    copia(&c.nome, o.name.as_mut_ptr(), o.name.len());
    copia(&c.gruppo, o.module.as_mut_ptr(), o.module.len());
    (o.min_value, o.max_value) = c.limiti();
    o.default_value = c.fuori(c.p.def);
    true
}
unsafe extern "C" fn valore(p: *const clap_plugin, id: clap_id, o: *mut f64) -> bool {
    io(p).trova(id).map(|(k, c)| *o = c.fuori(io(p).valore(k))).is_some()
}
unsafe extern "C" fn scritto(p: *const clap_plugin, id: clap_id, v: f64, o: *mut c_char, n: u32) -> bool {
    io(p).trova(id).is_some_and(|(_, c)| copia(&c.scritto(c.dentro(v)), o, n as usize))
}
unsafe extern "C" fn letto(p: *const clap_plugin, id: clap_id, s: *const c_char, o: *mut f64) -> bool {
    let (Some((_, c)), false) = (io(p).trova(id), s.is_null()) else { return false };
    CStr::from_ptr(s).to_str().ok().and_then(|s| c.letto(s)).map(|v| *o = c.fuori(v)).is_some()
}
unsafe extern "C" fn flush(p: *const clap_plugin, ev: *const clap_input_events, o: *const clap_output_events) {
    io(p).ascolta(ev, &mut 0, u32::MAX, (*io(p).suono.get()).as_mut());
    io(p).racconta((*io(p).suono.get()).as_mut(), o);
}

unsafe extern "C" fn salva(p: *const clap_plugin, o: *const clap_ostream) -> bool {
    let (s, mut at) = (io(p).scrive(), 0);
    let Some(write) = (*o).write else { return false };
    while at < s.len() {
        match write(o, s.as_ptr().add(at) as _, (s.len() - at) as u64) {
            n if n > 0 => at += n as usize,
            _ => return false,
        }
    }
    true
}
unsafe extern "C" fn apre(p: *const clap_plugin, i: *const clap_istream) -> bool {
    let (Some(read), mut s, mut b) = ((*i).read, Vec::new(), [0u8; 4096]) else { return false };
    loop {
        match read(i, b.as_mut_ptr() as _, b.len() as u64) {
            0 => break,
            n if n > 0 && s.len() < 1 << 20 => s.extend_from_slice(&b[..n as usize]),
            _ => return false,
        }
    }
    let p = io(p);
    if !core::str::from_utf8(&s).is_ok_and(|t| p.legge(t)) {
        return false;
    }
    p.da_rifare.store(true, Release);
    p.sistema();
    #[cfg(target_os = "macos")]
    if fuori_filo(p) {
        return true;
    }
    p.rilegga();
    true
}

/// Un Audio Unit si può riaprire da un filo qualsiasi, con la sua serratura chiusa. Raccontare lì i valori nuovi
/// aspetta il filo della finestra, che può essere fermo su quella serratura: li racconta lui, a serratura aperta.
#[cfg(target_os = "macos")]
fn fuori_filo(p: &Plugin) -> bool {
    use std::sync::{Arc, Mutex};
    type Dopo = (Arc<Mutex<bool>>, *const Plugin);
    extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(coda: *const c_void, x: *mut c_void, f: unsafe extern "C" fn(*mut c_void));
        fn pthread_main_np() -> i32;
    }
    unsafe extern "C" fn dopo(x: *mut c_void) {
        let (vivo, p) = *Box::from_raw(x as *mut Dopo);
        let vivo = vivo.lock().unwrap_or_else(|e| e.into_inner());
        if *vivo {
            (*p).rilegga();
        }
    }
    unsafe {
        let fuori = pthread_main_np() == 0;
        if fuori {
            let x: Dopo = (p.vivo.clone(), p);
            dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(Box::new(x)) as _, dopo);
        }
        fuori
    }
}

unsafe extern "C" fn ritardo(p: *const clap_plugin) -> u32 {
    io(p).ritardo.load(Relaxed)
}
/// Quanto può durare ancora dopo che il suono è finito: le code dell'eco e del riverbero, se no il ritardo.
unsafe extern "C" fn coda(p: *const clap_plugin) -> u32 {
    let p = io(p);
    p.ritardo.load(Relaxed) + if p.voce.info.adds { 20 * f32::from_bits(p.frequenza.load(Relaxed)) as u32 } else { 0 }
}
