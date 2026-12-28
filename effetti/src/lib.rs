//! Gli effetti di sistema dentro gli altri programmi: ogni voce di `prisma::audio::fx::EFFECTS` è un plugin
//! CLAP, e clap-wrapper ne fa VST3 e Audio Unit. Qui c'è solo la traduzione: il suono è quello di Diapason.
//!
//! Chi suona non chiede memoria. Un comando che allunga il giro del suono (`pesa`) lo prepara il filo della
//! finestra, e chi suona passa da un effetto all'altro in dissolvenza; se cambia il ritardo, che un programma
//! rilegge solo da fermo, si chiede di ripartire.
mod comandi;
mod plugin;
#[cfg(feature = "finestra")]
mod vetro;
#[cfg(feature = "finestra")]
mod vista;
#[cfg(test)]
mod prove;

use clap_sys::{entry::clap_plugin_entry, factory::plugin_factory::*, host::clap_host, plugin::*, plugin_features::*, version::CLAP_VERSION};
use comandi::{comandi, Comando};
use core::ffi::{c_char, c_void, CStr};
use prisma::audio::fx::{Family, Info, EFFECTS};
use std::sync::OnceLock;

#[cfg(feature = "fuori")]
clap_wrapper::export_vst3!();
#[cfg(feature = "fuori")]
clap_wrapper::export_auv2!();

/// Un effetto come lo vede chi lo ospita.
pub(crate) struct Voce {
    pub info: &'static Info,
    pub comandi: Vec<Comando>,
    desc: clap_plugin_descriptor,
}

/// Una parola del C che vive quanto il programma.
fn parola(s: &str) -> *const c_char {
    std::ffi::CString::new(s).unwrap_or_default().into_raw()
}

/// Che cosa fa, nelle parole di CLAP: decide in quale cartella del programma si trova.
fn genere(id: &str) -> &'static CStr {
    match id {
        "equalizzatore" => CLAP_PLUGIN_FEATURE_EQUALIZER,
        "saturazione" | "ampli" => CLAP_PLUGIN_FEATURE_DISTORTION,
        "compressore" => CLAP_PLUGIN_FEATURE_COMPRESSOR,
        "transitori" => CLAP_PLUGIN_FEATURE_TRANSIENT_SHAPER,
        "limitatore" => CLAP_PLUGIN_FEATURE_LIMITER,
        "intonazione" => CLAP_PLUGIN_FEATURE_PITCH_CORRECTION,
        "sibilanti" => CLAP_PLUGIN_FEATURE_DEESSER,
        "pulizia" => CLAP_PLUGIN_FEATURE_RESTORATION,
        "riverbero" => CLAP_PLUGIN_FEATURE_REVERB,
        "eco" => CLAP_PLUGIN_FEATURE_DELAY,
        "movimento" => CLAP_PLUGIN_FEATURE_CHORUS,
        "porta" => CLAP_PLUGIN_FEATURE_GATE,
        _ => CLAP_PLUGIN_FEATURE_UTILITY,
    }
}

pub fn famiglia(i: &Info) -> &'static str {
    match i.family {
        Family::Tone => "Tono",
        Family::Volume => "Volume",
        Family::Voice => "Voce",
        Family::Space => "Spazio",
        Family::Order => "Ordine",
    }
}

/// Audio Unit tiene al più quattro effetti per file, quindi ogni famiglia ha il suo. Il programma dentro è lo
/// stesso: che famiglia è lo dice la cartella in cui sta, «Diapason Voce.component».
#[cfg(target_os = "macos")]
fn famiglia_del_file() -> Option<String> {
    #[repr(C)]
    struct Dove(*const c_char, *const c_void, *const c_char, *const c_void);
    extern "C" {
        fn dladdr(a: *const c_void, d: *mut Dove) -> i32;
    }
    let mut d = Dove(core::ptr::null(), core::ptr::null(), core::ptr::null(), core::ptr::null());
    let file = unsafe {
        if dladdr(famiglia_del_file as *const c_void, &mut d) == 0 || d.0.is_null() {
            return None;
        }
        CStr::from_ptr(d.0).to_string_lossy()
    };
    Some(file.split_once(".component/")?.0.rsplit(' ').next()?.into())
}
#[cfg(not(target_os = "macos"))]
fn famiglia_del_file() -> Option<String> {
    None
}

pub(crate) fn voci() -> &'static [Voce] {
    static V: OnceLock<Vec<Voce>> = OnceLock::new();
    V.get_or_init(|| {
        let nessuna = c"".as_ptr();
        let casa = parola("https://github.com/Mecena-SRL/HaikuOS");
        let sola = famiglia_del_file();
        EFFECTS
            .iter()
            .filter(|i| sola.as_ref().is_none_or(|f| f == famiglia(i)))
            .map(|&info| {
                let gusti = [CLAP_PLUGIN_FEATURE_AUDIO_EFFECT, genere(info.id), CLAP_PLUGIN_FEATURE_STEREO, CLAP_PLUGIN_FEATURE_MONO].map(CStr::as_ptr);
                let features = Box::leak(Box::new([gusti[0], gusti[1], gusti[2], gusti[3], core::ptr::null()])).as_ptr();
                let desc = clap_plugin_descriptor {
                    clap_version: CLAP_VERSION,
                    id: parola(&format!("os.haiku.{}", info.id)),
                    name: parola(info.name),
                    vendor: c"HaikuOS".as_ptr(),
                    url: casa,
                    manual_url: nessuna,
                    support_url: nessuna,
                    version: parola(env!("CARGO_PKG_VERSION")),
                    description: parola(&format!("{}, lo stesso di Diapason", info.name)),
                    features,
                };
                Voce { info, comandi: comandi(info), desc }
            })
            .collect()
    })
}

unsafe extern "C" fn quanti(_: *const clap_plugin_factory) -> u32 {
    voci().len() as u32
}
unsafe extern "C" fn quale(_: *const clap_plugin_factory, i: u32) -> *const clap_plugin_descriptor {
    voci().get(i as usize).map_or(core::ptr::null(), |v| &v.desc)
}
unsafe extern "C" fn crea(_: *const clap_plugin_factory, host: *const clap_host, id: *const c_char) -> *const clap_plugin {
    if host.is_null() || id.is_null() {
        return core::ptr::null();
    }
    voci().iter().find(|v| CStr::from_ptr(v.desc.id) == CStr::from_ptr(id)).map_or(core::ptr::null(), |v| plugin::nuovo(v, &v.desc, host))
}

unsafe extern "C" fn accendi(_: *const c_char) -> bool {
    true
}
unsafe extern "C" fn spegni() {}
unsafe extern "C" fn fabbrica(id: *const c_char) -> *const c_void {
    static F: clap_plugin_factory = clap_plugin_factory { get_plugin_count: Some(quanti), get_plugin_descriptor: Some(quale), create_plugin: Some(crea) };
    if !id.is_null() && CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID { &raw const F as _ } else { core::ptr::null() }
}

#[allow(non_upper_case_globals)]
#[no_mangle]
pub static clap_entry: clap_plugin_entry = clap_plugin_entry { clap_version: CLAP_VERSION, init: Some(accendi), deinit: Some(spegni), get_factory: Some(fabbrica) };
