//! Menu dell'app attiva (F10 o clic sull'icona del titolo): voci con scorciatoia.
//! Le voci di finestra (riduci, massimizza, chiudi) valgono per tutte le app.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    NewDir,
    Rename,
    Copy,
    Cut,
    Paste,
    Delete,
    ToggleView,
    Clear,
    Save,
    Minimize,
    Maximize,
    Close,
}

/// Voce: etichetta, scorciatoia (testo), azione.
pub type Item = (&'static str, &'static str, Act);

const WINDOW: [Item; 3] = [("Riduci", "", Act::Minimize), ("Massimizza", "", Act::Maximize), ("Chiudi", "Ctrl+W", Act::Close)];

const FILE: [Item; 10] = [
    ("Nuova cartella", "Ctrl+N", Act::NewDir),
    ("Rinomina", "F2", Act::Rename),
    ("Copia", "Ctrl+C", Act::Copy),
    ("Taglia", "Ctrl+X", Act::Cut),
    ("Incolla", "Ctrl+V", Act::Paste),
    ("Elimina", "Canc", Act::Delete),
    ("Lista/griglia", "Ctrl+G", Act::ToggleView),
    WINDOW[0],
    WINDOW[1],
    WINDOW[2],
];
const TERM: [Item; 4] = [("Pulisci", "Ctrl+L", Act::Clear), WINDOW[0], WINDOW[1], WINDOW[2]];
const SET: [Item; 4] = [("Salva", "Ctrl+S", Act::Save), WINDOW[0], WINDOW[1], WINDOW[2]];

/// Voci del menu dell'app.
pub fn items(app: u8) -> &'static [Item] {
    match app {
        crate::shell::APP_FILE => &FILE,
        crate::shell::APP_TERM => &TERM,
        crate::shell::APP_SET => &SET,
        _ => &WINDOW,
    }
}
