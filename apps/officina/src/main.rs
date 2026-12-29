//! L'officina: da un pacchetto Debian (`.deb`, o il suo nome), da uno Fedora (`.rpm`) dal link di un progetto GitHub o da un installer `.sh` fa un'app HaikuOS in un file solo (`.hlw`), con
//! dentro tutte le librerie che le servono, prese da Ubuntu 24.04. Da un programma per Windows (`.exe`, `.msi`, `.zip`, o il loro link) un `.hwin`; da uno per Mac (`.dmg`, `.pkg`, `.zip`) un `.hmac`. È un programma Linux e gira nel layer
//! `cushion`, isolato: i pacchetti arrivano da fuori, e se uno è fatto male si ferma lui, non il sistema.
//!
//! `officina [--chiedi] nome|file.deb|file.rpm|file.sh|file.exe|https://github.com/chi/cosa|https://…exe`. Sull'uscita il pacchetto senza la coda (la firma è del sistema);
//! sugli errori, una riga alla volta: `@percento testo` a che punto è, `#nome⇥versione⇥pezzi⇥byte⇥da dove⇥compilato in⇥descrizione`
//! cosa installerebbe, `|riga` quello che dice chi compila, `!motivo` perché no. Con `--chiedi`, dopo `#` aspetta una riga: `s` per andare avanti.
mod anteprime;
mod app;
mod appimage;
mod cantiere;
mod catalogo;
mod flatpak;
mod progetto;
mod rete;
mod rpm;
mod script;
mod sito;
mod steam;
mod windows;

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub type Res<T> = Result<T, String>;

/// Quanto era già fatto quando è cominciata questa parte: chi compila prima fa il cantiere, poi l'app.
pub static GIA: AtomicU64 = AtomicU64::new(0);

/// A che punto è, per chi guarda.
pub fn passo(percento: u64, testo: &str) {
    let g = GIA.load(Relaxed);
    let riga = format!("@{} {testo}", g + percento.min(100) * (100 - g) / 100);
    // Si dice solo se è cambiato qualcosa.
    static PRIMA: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let Ok(mut prima) = PRIMA.lock() else { return };
    if *prima != riga {
        let _ = writeln!(std::io::stderr(), "{riga}");
        *prima = riga;
    }
}

pub fn no<E>(testo: &str) -> impl FnOnce(E) -> String + '_ {
    move |_| testo.into()
}

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let chiedi = a.first().is_some_and(|x| x == "--chiedi");
    if chiedi {
        a.remove(0);
    }
    let r = match &a[..] {
        [cosa] if sito::suo(cosa) => sito::fai(chiedi),
        [cosa] if windows::suo(cosa) => windows::fai(cosa, chiedi),
        [cosa] => app::fai(cosa, chiedi),
        _ => Err("si usa così: officina nome, officina file.deb, oppure officina link".into()),
    };
    if let Err(e) = r {
        let _ = writeln!(std::io::stderr(), "!{e}");
        std::process::exit(1);
    }
}
