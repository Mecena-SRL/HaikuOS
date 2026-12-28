//! Un programma finto che ospita gli effetti: passa per la stessa porta di quelli veri.
use crate::comandi::{Comando, Muove};
use crate::{clap_entry, voci, Voce};
use clap_sys::{audio_buffer::*, events::*, ext::configurable_audio_ports::*, ext::latency::*, ext::params::*, ext::state::*, factory::plugin_factory::*, host::*, plugin::*, process::*, stream::*, version::CLAP_VERSION};
use core::ffi::{c_char, c_void};
use prisma::audio::{dsp::Effect, fx::*};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

struct Conta;
thread_local!(static MEMORIA: Cell<usize> = const { Cell::new(0) });
unsafe impl GlobalAlloc for Conta {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MEMORIA.with(|c| c.set(c.get() + 1));
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        MEMORIA.with(|c| c.set(c.get() + 1));
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Conta = Conta;

/// Quante volte l'effetto ha chiesto di essere richiamato, e di ripartire.
#[derive(Default)]
struct Chieste {
    richiama: AtomicU32,
    riparti: AtomicU32,
    /// Ciò che il plugin racconta: di che tipo, quale comando, quanto. Posto già pronto, chi suona non ne chiede.
    detti: RefCell<Vec<(u16, u32, f64)>>,
}

struct Ospite {
    p: *const clap_plugin,
    c: Box<Chieste>,
    _h: Box<clap_host>,
}

unsafe extern "C" fn niente(_: *const clap_host, _: *const c_char) -> *const c_void {
    core::ptr::null()
}
unsafe extern "C" fn nulla(_: *const clap_host) {}
unsafe extern "C" fn riparti(h: *const clap_host) {
    (*((*h).host_data as *const Chieste)).riparti.fetch_add(1, Relaxed);
}
unsafe extern "C" fn richiama(h: *const clap_host) {
    (*((*h).host_data as *const Chieste)).richiama.fetch_add(1, Relaxed);
}

unsafe extern "C" fn sente(l: *const clap_output_events, h: *const clap_event_header) -> bool {
    let v = if (*h).type_ == CLAP_EVENT_PARAM_VALUE { (*(h as *const clap_event_param_value)).value } else { 0.0 };
    // Il gesto e il valore hanno il comando in posti diversi.
    let id = if (*h).type_ == CLAP_EVENT_PARAM_VALUE { (*(h as *const clap_event_param_value)).param_id } else { (*(h as *const clap_event_param_gesture)).param_id };
    (*((*l).ctx as *const Chieste)).detti.borrow_mut().push(((*h).type_, id, v));
    true
}

unsafe extern "C" fn quanti(l: *const clap_input_events) -> u32 {
    (*((*l).ctx as *const Vec<clap_event_param_value>)).len() as u32
}
unsafe extern "C" fn uno(l: *const clap_input_events, i: u32) -> *const clap_event_header {
    &(&(*((*l).ctx as *const Vec<clap_event_param_value>)))[i as usize].header
}

const RATE: f32 = 48_000.0;

impl Ospite {
    fn nuovo(v: &Voce) -> Ospite {
        unsafe {
            let c = Box::new(Chieste { detti: RefCell::new(Vec::with_capacity(4096)), ..Chieste::default() });
            let h = Box::new(clap_host { clap_version: CLAP_VERSION, host_data: &*c as *const _ as _, name: c"prova".as_ptr(), vendor: c"".as_ptr(), url: c"".as_ptr(), version: c"1".as_ptr(), get_extension: Some(niente), request_restart: Some(riparti), request_process: Some(nulla), request_callback: Some(richiama) });
            let f = clap_entry.get_factory.unwrap()(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory;
            let i = voci().iter().position(|x| x.info.id == v.info.id).unwrap() as u32;
            let p = (*f).create_plugin.unwrap()(f, &*h, (*(*f).get_plugin_descriptor.unwrap()(f, i)).id);
            assert!((*p).init.unwrap()(p));
            Ospite { p, c, _h: h }
        }
    }
    fn accendi(&self) {
        assert!(unsafe { (*self.p).activate.unwrap()(self.p, RATE as f64, 1, 4096) });
    }
    fn spegni(&self) {
        unsafe { (*self.p).deactivate.unwrap()(self.p) };
    }
    fn parte<T>(&self, id: &core::ffi::CStr) -> &T {
        unsafe { &*((*self.p).get_extension.unwrap()(self.p, id.as_ptr()) as *const T) }
    }
    fn ritardo(&self) -> u32 {
        unsafe { self.parte::<clap_plugin_latency>(CLAP_EXT_LATENCY).get.unwrap()(self.p) }
    }
    /// Un blocco sul posto; i comandi arrivano al loro istante. Mentre suona non deve chiedere memoria.
    fn suona(&self, x: &mut [Vec<f32>], cambi: &[(usize, &Comando, f32)]) {
        let ev: Vec<clap_event_param_value> = cambi.iter().map(|(t, c, v)| clap_event_param_value { header: clap_event_header { size: size_of::<clap_event_param_value>() as u32, time: *t as u32, space_id: 0, type_: CLAP_EVENT_PARAM_VALUE, flags: 0 }, param_id: c.id, cookie: core::ptr::null_mut(), note_id: -1, port_index: -1, channel: -1, key: -1, value: c.fuori(*v) }).collect();
        let l = clap_input_events { ctx: &ev as *const _ as _, size: Some(quanti), get: Some(uno) };
        let mut c: Vec<*mut f32> = x.iter_mut().map(|x| x.as_mut_ptr()).collect();
        let b = clap_audio_buffer { data32: c.as_mut_ptr(), data64: core::ptr::null_mut(), channel_count: x.len() as u32, latency: 0, constant_mask: 0 };
        let mut o = b;
        let fuori = clap_output_events { ctx: &*self.c as *const _ as _, try_push: Some(sente) };
        let pr = clap_process { steady_time: -1, frames_count: x[0].len() as u32, transport: core::ptr::null(), audio_inputs: &b, audio_outputs: &mut o, audio_inputs_count: 1, audio_outputs_count: 1, in_events: &l, out_events: &fuori };
        let prima = MEMORIA.with(Cell::get);
        assert_ne!(unsafe { (*self.p).process.unwrap()(self.p, &pr) }, CLAP_PROCESS_ERROR);
        assert_eq!(MEMORIA.with(Cell::get), prima, "chiede memoria mentre suona");
    }
}
impl Drop for Ospite {
    fn drop(&mut self) {
        unsafe { (*self.p).destroy.unwrap()(self.p) };
    }
}

struct Dado(u32);
impl Dado {
    fn tira(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
}

fn rumore(n: usize, seme: u32) -> [Vec<f32>; 2] {
    let mut d = Dado(seme);
    [0, 1].map(|_| (0..n).map(|_| d.tira() * 0.5 - 0.25).collect())
}

#[test]
fn suona_come_in_diapason() {
    for v in voci() {
        let o = Ospite::nuovo(v);
        o.accendi();
        let mut f = Fx::new(v.info, RATE);
        assert_eq!(o.ritardo() as usize, f.delay(), "{}", v.info.id);
        let ([mut l, mut r], mut x) = (rumore(3000, 7), rumore(3000, 7).to_vec());
        o.suona(&mut x, &[]);
        f.process(&mut l, &mut r, None, Time::default());
        let scarto = l.iter().zip(&x[0]).chain(r.iter().zip(&x[1])).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(scarto < 1e-4, "{}: {scarto}", v.info.id);
        o.spegni();
    }
}

/// Chi suona gira da sé solo ciò che non allunga il giro del suono: girato tutto a caso, la forma resta quella.
#[test]
fn i_comandi_leggeri_sono_leggeri() {
    let (mut d, mut storti) = (Dado(99), std::collections::BTreeSet::new());
    for v in voci() {
        let mut f = Fx::new(v.info, RATE);
        let forma = |f: &Fx| f.knobs().map(|k| k.shape);
        for _ in 0..500 {
            let mut caso = |c: &Comando| c.dentro(c.limiti().0 + (c.limiti().1 - c.limiti().0) * d.tira() as f64);
            let di = |pesa: bool, caso: &mut dyn FnMut(&Comando) -> f32| -> Vec<(usize, f32)> { v.comandi.iter().filter_map(|c| if let (Muove::Valore(i), true) = (c.muove, c.pesa == pesa) { Some((i, caso(c))) } else { None }).collect() };
            f.load(&di(true, &mut caso));
            let prima = forma(&f);
            let leggeri = di(false, &mut caso);
            let m = MEMORIA.with(Cell::get);
            for (i, x) in leggeri {
                f.set(i, x);
                if forma(&f) != prima || MEMORIA.with(Cell::get) != m {
                    storti.insert((v.info.id, v.info.param(i).id));
                    break;
                }
            }
        }
    }
    assert!(storti.is_empty(), "{storti:?}");
}

/// Un comando pesante girato mentre suona: arriva, senza schiocchi, senza memoria chiesta da chi suona.
#[test]
fn si_cambia_mentre_suona() {
    let v = voci().iter().find(|v| v.info.id == "saturazione").unwrap();
    let di = |k: &str| v.comandi.iter().find(|c| c.chiave == k).unwrap();
    let o = Ospite::nuovo(v);
    o.accendi();
    let seno = |da: usize| -> Vec<Vec<f32>> { vec![(da..da + 480).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect(); 2] };
    let mut tutto = Vec::new();
    for b in 0..40 {
        let mut x = seno(b * 480);
        o.suona(&mut x, if b == 10 { vec![(100, di("tipo"), 3.0)] } else { vec![] }.as_slice());
        tutto.extend_from_slice(&x[0]);
        if o.c.richiama.swap(0, Relaxed) > 0 {
            unsafe { (*o.p).on_main_thread.unwrap()(o.p) };
        }
    }
    let mut f = Fx::new(v.info, RATE);
    f.set(v.info.index("tipo").unwrap(), 3.0);
    let salto = |y: &[f32]| y.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(salto(&tutto[4000..]) < 1.3 * salto(&tutto[2000..4000]).max(salto(&tutto[15_000..])), "schiocca");
    if f.delay() as u32 == o.ritardo() {
        let mut y: Vec<f32> = (0..40).flat_map(|b| seno(b * 480).remove(0)).collect();
        let mut z = y.clone();
        f.process(&mut y, &mut z, None, Time::default());
        let scarto = y[17_000..].iter().zip(&tutto[17_000..]).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(scarto < 2e-3, "{scarto}");
    }
    // Un ritardo nuovo vuole che il programma riparta.
    let mut x = seno(0);
    o.suona(&mut x, &[(0, di("precisione"), 1.0)]);
    unsafe { (*o.p).on_main_thread.unwrap()(o.p) };
    assert_eq!(o.c.riparti.load(Relaxed), 1);
    let prima = o.ritardo();
    o.spegni();
    o.accendi();
    assert_ne!(o.ritardo(), prima);
    o.spegni();
}

unsafe extern "C" fn scrivi(s: *const clap_ostream, b: *const c_void, n: u64) -> i64 {
    (*((*s).ctx as *mut Vec<u8>)).extend_from_slice(core::slice::from_raw_parts(b as *const u8, n as usize));
    n as i64
}
unsafe extern "C" fn leggi(s: *const clap_istream, b: *mut c_void, n: u64) -> i64 {
    let v = &mut *((*s).ctx as *mut Vec<u8>);
    let n = v.len().min(n as usize);
    core::ptr::copy_nonoverlapping(v.as_ptr(), b as *mut u8, n);
    v.drain(..n);
    n as i64
}

#[test]
fn progetti_nomi_e_canali() {
    let mut d = Dado(5);
    for v in voci() {
        // Numeri tutti diversi, e parole che si rileggono.
        let mut id: Vec<u32> = v.comandi.iter().map(|c| c.id).collect();
        id.sort();
        id.dedup();
        assert_eq!(id.len(), v.comandi.len(), "{}", v.info.id);
        for c in &v.comandi {
            for x in [c.p.min, c.p.def, c.p.max] {
                assert!((c.dentro(c.fuori(x)) - x).abs() <= 1e-4 * x.abs().max(1.0), "{}", c.chiave);
                let y = c.letto(&c.scritto(x)).unwrap();
                assert!((y - x).abs() <= 0.051f32.max(x.abs() * 0.01), "{}: {x} {y}", c.chiave);
            }
        }
        // Un progetto salvato si riapre uguale in un altro effetto dello stesso tipo, e non in uno diverso.
        let (a, b) = (Ospite::nuovo(v), Ospite::nuovo(v));
        let par: &clap_plugin_params = a.parte(CLAP_EXT_PARAMS);
        let cambi: Vec<(usize, &Comando, f32)> = v.comandi.iter().map(|c| (0, c, c.dentro(c.limiti().0 + (c.limiti().1 - c.limiti().0) * d.tira() as f64))).collect();
        a.accendi();
        a.suona(&mut rumore(64, 3).to_vec(), &cambi);
        a.spegni();
        let mut s: Vec<u8> = Vec::new();
        let stato: &clap_plugin_state = a.parte(CLAP_EXT_STATE);
        assert!(unsafe { stato.save.unwrap()(a.p, &clap_ostream { ctx: &mut s as *mut _ as _, write: Some(scrivi) }) });
        let mut s2 = s.clone();
        assert!(unsafe { stato.load.unwrap()(b.p, &clap_istream { ctx: &mut s as *mut _ as _, read: Some(leggi) }) });
        for c in &v.comandi {
            let (mut x, mut y) = (0.0, 1.0);
            assert!(unsafe { par.get_value.unwrap()(a.p, c.id, &mut x) && par.get_value.unwrap()(b.p, c.id, &mut y) });
            assert_eq!(x, y, "{}", c.chiave);
        }
        let altro = Ospite::nuovo(voci().iter().find(|w| w.info.id != v.info.id).unwrap());
        assert!(!unsafe { stato.load.unwrap()(altro.p, &clap_istream { ctx: &mut s2 as *mut _ as _, read: Some(leggi) }) });
        // Su una traccia mono.
        let chiede = |input, n| clap_audio_port_configuration_request { is_input: input, port_index: 0, channel_count: n, port_type: core::ptr::null(), port_details: core::ptr::null() };
        let can: &clap_plugin_configurable_audio_ports = b.parte(CLAP_EXT_CONFIGURABLE_AUDIO_PORTS);
        assert!(!unsafe { can.can_apply_configuration.unwrap()(b.p, [chiede(false, 1)].as_ptr(), 1) }, "due che entrano e uno che esce");
        assert!(unsafe { can.apply_configuration.unwrap()(b.p, [chiede(true, 1), chiede(false, 1)].as_ptr(), 2) });
        b.accendi();
        let mut x = vec![rumore(2000, 11)[0].clone()];
        b.suona(&mut x, &[]);
        assert!(x[0].iter().all(|x| x.is_finite()));
        b.spegni();
    }
}

/// Una mano che prova dappertutto, in ogni finestra: niente si rompe, ogni gesto cominciato finisce, i valori
/// restano nei limiti e il programma sente gli stessi che si vedono.
#[cfg(feature = "finestra")]
#[test]
fn la_finestra_muove_i_comandi() {
    use crate::vista::{Tocco, Vista};
    let mut d = Dado(std::env::var("SEME").ok().and_then(|s| s.parse().ok()).unwrap_or(31));
    for v in voci() {
        let o = Ospite::nuovo(v);
        o.accendi();
        let p = unsafe { crate::plugin::io(o.p) };
        let mut w = Vista::nuova(p, 1.5);
        let mut detto: Vec<f64> = v.comandi.iter().map(|c| c.fuori(c.p.def)).collect();
        let mut girati = std::collections::BTreeSet::new();
        assert!(w.passo(p) && !w.passo(p), "{}: si ridipinge senza motivo", v.info.id);
        for giro in 0..120 {
            let r = w.zone[(d.tira() * w.zone.len() as f32) as usize % w.zone.len()].0;
            let mut punto = |r: haiku_desk::geom::Rect, largo: i32| {
                let t = |a: i32, n: i32, x: f32| ((a - largo + (x * (n + 2 * largo) as f32) as i32) as f64 * 1.5) as i32;
                (t(r.x, r.w, d.tira()), t(r.y, r.h, d.tira()))
            };
            let ((x, y), (x1, y1)) = (punto(r, 0), punto(r, 60));
            for t in [Tocco::Passa(x, y), Tocco::Giu(x, y), Tocco::Passa(x1, y1), Tocco::Su, Tocco::Rotella(giro % 3 - 1), Tocco::Via] {
                w.tocco(p, t);
                w.passo(p);
            }
            o.suona(&mut rumore(256, giro as u32 + 1), &[]);
            if o.c.riparti.swap(0, Relaxed) > 0 {
                o.spegni();
                o.accendi();
            }
            let mut aperti = std::collections::BTreeSet::new();
            for (tipo, id, x) in o.c.detti.take() {
                let k = v.comandi.iter().position(|c| c.id == id).unwrap();
                match tipo {
                    CLAP_EVENT_PARAM_GESTURE_BEGIN => assert!(aperti.insert(k)),
                    CLAP_EVENT_PARAM_GESTURE_END => assert!(aperti.remove(&k)),
                    _ => {
                        let (a, z) = v.comandi[k].limiti();
                        assert!(aperti.contains(&k) && (a..=z).contains(&x), "{}: {} = {x}", v.info.id, v.comandi[k].chiave);
                        detto[k] = x;
                        girati.insert(k);
                    }
                }
            }
            assert!(aperti.is_empty());
            o.c.detti.borrow_mut().reserve(4096);
        }
        for (k, c) in v.comandi.iter().enumerate() {
            assert!((detto[k] - c.fuori(p.valore(k))).abs() < 1e-6, "{}: {}", v.info.id, c.chiave);
        }
        assert!(girati.len() > 3, "{}: la mano non muove niente", v.info.id);
        o.spegni();
    }
}
