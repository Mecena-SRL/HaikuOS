//! Fogli (Carta e luce, fase 6, docs/carta-e-luce.md §5): il lavoro si salva da solo dopo una
//! pausa, chiudere e Ctrl+S sigillano una versione, il glifo dell'intestazione apre il foglietto
//! del documento (nome, posto, sigilli, permessi). L'app dice solo il suo documento
//! (`App::autosave`); tempi, sigilli e foglietto sono del sistema.
use super::*;

/// Pausa dopo l'ultimo tasto o clic in un foglio, prima di salvarlo.
const PAUSE: u32 = 1500;
/// Voci del foglietto: torna al sigillo k (0 = il più recente).
pub(super) const UNSEAL: u16 = 45;

#[derive(Default)]
pub(super) struct Fogli {
    /// Foglio toccato per ultimo e quando: si salva dopo `PAUSE`.
    due: Option<(u32, u32)>,
}

impl Desk {
    /// Un tasto o un clic è arrivato al foglio `id`: si salverà alla prossima pausa. Se intanto si
    /// lavorava in un altro foglio, quello si salva subito.
    pub(super) fn touched(&mut self, id: u32) {
        if let Some((old, _)) = self.fogli.due.filter(|d| d.0 != id) {
            self.autosave(old);
        }
        self.fogli.due = Some((id, self.now));
    }

    /// Dal `tick`: salva il foglio toccato, passata la pausa.
    pub(super) fn save_due(&mut self) {
        if let Some((id, _)) = self.fogli.due.filter(|d| self.now.wrapping_sub(d.1) >= PAUSE) {
            self.fogli.due = None;
            self.autosave(id);
        }
    }

    /// Salva il lavoro del foglio e ne ricorda il documento (anche nei tavoli, per ritrovarlo
    /// dopo lo spegnimento). `None`: il foglio non ha documenti.
    pub(super) fn autosave(&mut self, id: u32) -> Option<Id> {
        let i = self.index(id)?;
        let f = {
            let mut cx = ctx!(self);
            self.wins[i].app.autosave(&mut cx)
        };
        if f.is_some() && self.wins[i].doc != f {
            self.wins[i].file = f;
            self.scene_ok = false;
        }
        self.wins[i].doc = f;
        self.process_reqs();
        f
    }

    /// Prima di spegnere, riavviare o bloccare: tutti i fogli salvati.
    pub(super) fn save_all(&mut self) {
        self.fogli.due = None;
        for id in self.wins.iter().map(|w| w.id).collect::<Vec<_>>() {
            self.autosave(id);
        }
    }

    /// Ctrl+S: salva e sigilla il documento del foglio. False se il foglio non ha documenti.
    pub(super) fn seal_win(&mut self, id: u32) -> bool {
        let Some(f) = self.autosave(id) else { return false };
        let new = self.fs.seal(f, self.now_min());
        let at = self.fs.seals_of(f).first().map_or(0, |s| s.1);
        let (.., h, m) = crate::fs::date_of(at);
        let what = crate::lang::tr(if new { "Sigillato alle" } else { "Già sigillato alle" });
        self.aiuto.echo = Some((id, format!("{} {:02}:{:02} · {}", what, h, m, crate::lang::tr("Ctrl S")), self.now));
        self.scene_ok = false;
        true
    }

    /// Chiudere sigilla: il lavoro è salvato e la versione resta tra i sigilli del documento.
    pub(super) fn seal_on_close(&mut self, id: u32) {
        if let Some(f) = self.autosave(id) {
            self.fs.seal(f, self.now_min());
        }
    }

    /// Glifo dell'app nell'intestazione: la maniglia del documento.
    pub(super) fn glyph_rect(&self, f: &Rect) -> Rect {
        let hh = self.th.head_h;
        Rect::new(f.x + hh * 3 / 4, f.y + hh / 4, hh / 2, hh / 2)
    }

    /// Foglietto del foglio (clic sul glifo, «Informazioni»): nome e posto del documento, i sigilli
    /// per tornare a una versione di prima, i permessi dell'app. Un menu come gli altri, a parole.
    pub(super) fn sheet_card(&mut self, id: u32) {
        let f = self.autosave(id);
        let Some(i) = self.index(id) else { return };
        let mut v = vec![MenuItem::new(&self.wins[i].app.title(&self.fs), "", 0).enabled(false)];
        if let Some(f) = f {
            let now = self.now_min();
            let dir = self.fs.display_name(self.fs.node(f).parent);
            v.push(MenuItem::new(&format!("{} {}", crate::lang::tr("In"), crate::lang::tr(&dir)), "", 27));
            v.push(MenuItem::sep());
            let s = self.fs.seals_of(f);
            v.push(MenuItem::new(if s.is_empty() { "Nessun sigillo" } else { "Torna a un sigillo" }, "", 0).enabled(false));
            for (k, &(_, at)) in s.iter().enumerate() {
                v.push(MenuItem::new(&crate::fs::date_str(at, now), "", UNSEAL + k as u16));
            }
            v.push(MenuItem::new("Sigilla una versione", "Ctrl S", 44));
        }
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Permessi dell'app", "", 28));
        let g = self.glyph_rect(&self.wins[i].frame);
        self.open_context(v, g.x, g.b() + 6, Some(id));
    }

    /// Torna al sigillo `k` (dal più recente) del documento del foglio. Com'era prima resta
    /// sigillato: si può sempre tornare indietro.
    pub(super) fn unseal_win(&mut self, id: u32, k: usize) {
        let Some(f) = self.autosave(id) else { return };
        let Some(&(s, at)) = self.fs.seals_of(f).get(k) else { return };
        self.fs.unseal(s, self.now_min());
        let Some(i) = self.index(id) else { return };
        let kind = self.wins[i].app.kind();
        self.wins[i].app = Self::make_app(kind, Some(f), &self.fs);
        let n = self.fs.node(f);
        let ok = match (&n.kind, self.office_store, n.parent == self.fs.docs) {
            (Kind::Text(t), Some(write), true) if n.name.ends_with(".txt") => write(&n.name, t.as_bytes(), true),
            (Kind::Rich(t), Some(write), true) => write(&n.name, t.as_bytes(), true),
            _ => true,
        };
        if !ok {
            self.notify(kind, kind.name(), "Ripristinato solo in questa sessione: il disco non risponde.");
        }
        let (.., h, m) = crate::fs::date_of(at);
        self.aiuto.echo = Some((id, format!("{} {:02}:{:02}", crate::lang::tr("Tornato al sigillo delle"), h, m), self.now));
        self.scene_ok = false;
    }
}
