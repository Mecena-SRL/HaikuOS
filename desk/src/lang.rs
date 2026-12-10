//! Lingua dell'interfaccia. Il testo nel codice è in italiano; `tr` dà la traduzione nella
//! lingua scelta, o il testo stesso se manca. Nuova lingua = nuova tabella come `EN`.
use core::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    It,
    En,
}

static CUR: AtomicU8 = AtomicU8::new(0);

pub fn set(l: Lang) {
    CUR.store(l as u8, Ordering::Relaxed);
}
pub fn get() -> Lang {
    if CUR.load(Ordering::Relaxed) == 1 { Lang::En } else { Lang::It }
}

/// Traduzione di `s` nella lingua attiva.
pub fn tr(s: &str) -> &str {
    match get() {
        Lang::It => s,
        Lang::En => EN.binary_search_by(|(k, _)| (*k).cmp(s)).map(|i| EN[i].1).unwrap_or(s),
    }
}

/// Italiano → inglese, in ordine alfabetico (lo controlla il test).
const EN: &[(&str, &str)] = &[
    ("Affianca a destra", "Tile right"),
    ("Affianca a sinistra", "Tile left"),
    ("Aggiornamenti", "Updates"),
    ("Aiuto", "Help"),
    ("Amministratore", "Administrator"),
    ("Anteprima", "Preview"),
    ("App isolata non disponibile", "Isolated app not available"),
    ("Applicazioni", "Applications"),
    ("Archivio", "File"),
    ("Aspetto", "Appearance"),
    ("Automatico", "Automatic"),
    ("Barra, dock, menu e pannelli", "Bar, dock, menus and panels"),
    ("Barra, pannello, finestre e panoramica", "Bar, panel, windows and overview"),
    ("Blocca schermo", "Lock screen"),
    ("Calcolatrice", "Calculator"),
    ("Calendario", "Calendar"),
    ("Caratteri", "Fonts"),
    ("Carta", "Paper"),
    ("Chiaro", "Light"),
    ("Colore d'accento", "Accent colour"),
    ("Configuratore", "Configurator"),
    ("Consenti", "Allow"),
    ("Contatti", "Contacts"),
    ("Dischi", "Disks"),
    ("Disposizione", "Layout"),
    ("Dizionario", "Dictionary"),
    ("Esci", "Quit"),
    ("Finestra", "Window"),
    ("Finestre", "Windows"),
    ("Finestre e pannelli", "Windows and panels"),
    ("Foto", "Photos"),
    ("Griglia", "Grid"),
    ("Impostazioni", "Settings"),
    ("Impostazioni di sistema…", "System Settings…"),
    ("Informazioni", "About"),
    ("Informazioni su", "About"),
    ("Informazioni su HaikuOS", "About HaikuOS"),
    ("Leggimi", "Read me"),
    ("Lingua", "Language"),
    ("Materiale sfocato", "Blurred material"),
    ("Modifica", "Edit"),
    ("Musica", "Music"),
    ("Nascondi", "Hide"),
    ("Nessuna app ha chiesto permessi", "No app has asked for permissions"),
    ("Non consentire", "Don't allow"),
    ("Nuova cartella", "New folder"),
    ("Nuova finestra", "New window"),
    ("Nuova finestra File", "New Files window"),
    ("Orologio", "Clock"),
    ("Password e sicurezza", "Password & security"),
    ("Posta", "Mail"),
    ("Privacy e permessi", "Privacy and permissions"),
    ("Punto", "Dot"),
    ("Punto (app isolata)", "Dot (isolated app)"),
    ("Raggio degli angoli", "Corner radius"),
    ("Riavvia", "Restart"),
    ("Riduci", "Minimise"),
    ("Scena", "Slides"),
    ("Schermo e tastiera sono liberi per ogni app", "Screen and keyboard are free for every app"),
    ("Schermo e testo", "Display & text"),
    ("Schermo intero", "Full screen"),
    ("Scorciatoie da tastiera", "Keyboard shortcuts"),
    ("Scrivania e Dock", "Desktop & Dock"),
    ("Scrivanie virtuali", "Virtual desktops"),
    ("Scuro", "Dark"),
    ("Spegni", "Shut down"),
    ("Sposta sulla scrivania successiva", "Move to next desktop"),
    ("Strumenti", "Tools"),
    ("Tastiera e scorciatoie", "Keyboard & shortcuts"),
    ("Telefono", "Phone"),
    ("Terminale", "Terminal"),
    ("Testo", "Text"),
    ("Un permesso tolto vale subito; senza background l'app ridotta si ferma.", "A removed permission applies at once; without background a minimised app pauses."),
    ("Utente standard", "Standard user"),
    ("Vista", "View"),
    ("avviare altre app", "start other apps"),
    ("chiede di:", "wants to:"),
    ("leggere i file", "read files"),
    ("restare attiva in background", "keep running in the background"),
    ("scrivere i file", "write files"),
    ("suonare", "play sound"),
    ("usare la rete", "use the network"),
    ("usare la tastiera", "use the keyboard"),
    ("usare lo schermo", "use the screen"),
];

#[cfg(test)]
mod tests {
    #[test]
    fn ordinata_e_tradotta() {
        assert!(super::EN.windows(2).all(|w| w[0].0 < w[1].0));
        super::set(super::Lang::En);
        assert_eq!(super::tr("Spegni"), "Shut down");
        assert_eq!(super::tr("Ciao"), "Ciao");
        super::set(super::Lang::It);
        assert_eq!(super::tr("Spegni"), "Spegni");
    }
}
