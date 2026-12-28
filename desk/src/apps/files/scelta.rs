//! Apri e Salva di un programma chiuso (`Finestra`): il file lo sceglie la persona in una finestra di File, e il
//! programma vede solo quello.
use super::*;
use crate::linux::{puo, reale};
use alloc::rc::Rc;
use core::cell::RefCell;
use haiku_cushion::screen::Pick;

/// I comandi della fascia.
pub(super) const FATTO: u16 = 250;
pub(super) const NIENTE: u16 = 251;

pub enum Scelto {
    Niente,
    File(Vec<Id>),
    /// Un file che non c'è ancora: la cartella e il nome.
    Nuovo(Id, String),
}

/// Quello che passa fra la finestra di File e il programma. Se una delle due parti se ne va, l'altra lo vede.
#[derive(Default)]
pub struct Filo {
    pub scelto: Option<Scelto>,
    /// Il tipo di file che aveva davanti.
    pub tipo: usize,
    /// Il programma non risponde finché non si sceglie: questa va davanti a lui.
    pub davanti: bool,
}

pub(super) struct Scelta {
    pub app: AppKind,
    pub q: Pick,
    pub filo: Rc<RefCell<Filo>>,
    pub nome: TextField,
    pub tipo_r: Rect,
    /// L'ultimo file toccato: il suo nome è già nella casella.
    visto: Option<Id>,
    /// Il file che c'è già, e che la persona sa di sostituire.
    sopra: Option<Id>,
}

impl Scelta {
    /// Il nome da salvare: senza una finale prende quella del tipo.
    fn intero(&self) -> String {
        let n = self.nome.text.trim();
        let e = self.q.kinds.get(self.q.kind).and_then(|k| k.1.first()).unwrap_or(&self.q.ext);
        if n.is_empty() || n.contains('.') { n.into() } else { format!("{n}{e}") }
    }
    /// Il file `i` si può scegliere: è vero, ed è del tipo giusto. Se si sceglie una cartella, i file no.
    pub fn va(&self, fs: &Fs, i: Id) -> bool {
        if self.q.folder {
            return false;
        }
        let e = self.q.kinds.get(self.q.kind).map_or(&[][..], |k| &k.1);
        let n = crate::fs::lower(&fs.node(i).name);
        // Alle app di casa vanno bene anche le foto, che per un programma chiuso non sono file.
        let foto = !matches!(self.app, AppKind::Pkg(_)) && matches!(fs.node(i).kind, Kind::Image { .. });
        (foto || reale(fs, i)) && (e.is_empty() || e.iter().any(|e| n.ends_with(e.as_str())))
    }
    /// Con questi segnati si sceglie una cartella, non un file.
    fn cartella(&self, fs: &Fs, sel: &[Id]) -> bool {
        self.q.folder || self.q.any && match sel { [] => true, [d] => fs.exists(*d) && fs.node(*d).is_dir(), _ => false }
    }
}

impl Files {
    /// La finestra per scegliere quello che il programma `app` chiede con `q`, a partire da `dir`.
    pub fn scegli(app: AppKind, q: Pick, dir: Id, fs: &Fs) -> (Files, Rc<RefCell<Filo>>) {
        let filo = Rc::new(RefCell::new(Filo::default()));
        let mut nome = TextField::new(&q.name);
        nome.tutto();
        let mut f = Files::new(dir, fs);
        f.scelta = Some(Scelta { app, q, filo: filo.clone(), nome, tipo_r: Rect::default(), visto: None, sopra: None });
        (f, filo)
    }

    pub(super) fn rispondi(&mut self, r: Scelto) {
        if let Some(s) = &self.scelta {
            let mut f = s.filo.borrow_mut();
            f.tipo = s.q.kind;
            f.scelto.get_or_insert(r);
        }
    }

    /// Il verbo della fascia, o Invio.
    pub(super) fn conferma(&mut self, cx: &mut Ctx) {
        let (dir, sel) = (self.pane().dir, self.pane().sel.clone());
        let Some(s) = &mut self.scelta else { return };
        let r = if s.q.save {
            let n = s.intero();
            if n.is_empty() || n.contains('/') || n.starts_with('.') {
                Err(say("Scrivi un nome per il file.", "Type a name for the file."))
            } else if dir >= VIRT || !puo(cx.fs, dir) {
                Err(say("Qui non si salva: scegli una tua cartella.", "You can't save here: choose a folder of yours."))
            } else {
                match cx.fs.lookup(dir, &n) {
                    Some(i) if cx.fs.node(i).is_dir() => return self.go(i),
                    Some(i) if s.sopra != Some(i) => return s.sopra = Some(i),
                    Some(i) => Ok(Scelto::File(vec![i])),
                    None => Ok(Scelto::Nuovo(dir, n)),
                }
            }
        } else if s.cartella(cx.fs, &sel) {
            // Quella segnata, o quella in cui si è. Le app e le cartelle del sistema no.
            let d = match sel[..] { [] => dir, [d] if cx.fs.node(d).is_dir() => d, _ => VIRT };
            if d < VIRT && puo(cx.fs, d) { Ok(Scelto::File(vec![d])) } else { Err(say("Scegli una tua cartella.", "Choose a folder of yours.")) }
        } else {
            if let [d] = sel[..] {
                if cx.fs.node(d).is_dir() {
                    return self.go(d);
                }
            }
            // Più file insieme: tutti della stessa cartella, come li vuole il programma.
            let mut v: Vec<Id> = sel.into_iter().filter(|&i| !cx.fs.node(i).is_dir()).collect();
            let su = v.first().map(|&i| cx.fs.node(i).parent);
            v.retain(|&i| Some(cx.fs.node(i).parent) == su);
            v.truncate(if s.q.many { v.len() } else { 1 });
            if v.is_empty() { Err(say("Scegli un file.", "Choose a file.")) } else { Ok(Scelto::File(v)) }
        };
        match r {
            Ok(r) => self.rispondi(r),
            Err(e) => self.err = Some((e.into(), cx.now_ms)),
        }
    }

    pub(super) fn fascia_scelta(&self, fs: &Fs) -> Option<Fascia> {
        let s = self.scelta.as_ref()?;
        let (n, chi) = (s.intero(), s.app.name());
        let cartella = s.cartella(fs, &self.pane().sel);
        let sopra = s.sopra.is_some_and(|i| fs.lookup(self.pane().dir, &n) == Some(i));
        let (testo, verbo, peso) = if sopra {
            (format!("«{n}» {}", say("c'è già. Se salvi, lo sostituisci.", "is already here. If you save, you replace it.")), say("Sostituisci", "Replace"), ui::Peso::Grave)
        } else if s.q.save {
            (format!("{chi} {}", say("scriverà solo questo file.", "will write only this file.")), say("Salva", "Save"), ui::Peso::Principale)
        } else if cartella {
            (format!("{chi} {}", say("vedrà e potrà cambiare tutto quello che c'è nella cartella.", "will see and can change everything in the folder.")), say("Scegli", "Choose"), ui::Peso::Principale)
        } else if s.q.many {
            (format!("{chi} {}", say("vedrà solo i file che scegli.", "will see only the files you choose.")), say("Apri", "Open"), ui::Peso::Principale)
        } else {
            (format!("{chi} {}", say("vedrà solo il file che scegli.", "will see only the file you choose.")), say("Apri", "Open"), ui::Peso::Principale)
        };
        Some(Fascia { sym: if s.q.save { Sym::Download } else if cartella { Sym::Folder } else { Sym::Doc }, testo, avviso: sopra, verbo: Some((verbo.into(), FATTO, peso)), chiudi: Some(NIENTE) })
    }

    /// La riga in fondo: il nome, se si salva, e il tipo, se ce n'è più di uno. Ridà quello che resta.
    pub(super) fn riga_scelta(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) -> Rect {
        let th = *cx.th;
        let sel = self.pane().sel.last().copied().filter(|&i| cx.fs.exists(i) && !cx.fs.node(i).is_dir());
        let libera = !self.campo_aperto();
        let Some(s) = &mut self.scelta else { return r };
        if s.q.save && sel.is_some() && s.visto != sel {
            s.nome = TextField::new(&cx.fs.node(sel.unwrap_or(ROOT)).name);
            (s.visto, s.sopra) = (sel, None);
        }
        let tipi = s.q.kinds.len() > 1;
        if !s.q.save && !tipi {
            return r;
        }
        let (fb, resto) = r.split_bottom(th.row_h + 12);
        p.fill(fb, th.toolbar);
        p.fill(Rect::new(fb.x, fb.y, fb.w, 1), th.sep);
        let mut fine = fb.r() - 12;
        if tipi {
            let w = (fb.w / 3).clamp(110, 260);
            s.tipo_r = Rect::new(fine - w, fb.y + 6, w, fb.h - 12);
            ui::tendina(p, cx.icons, s.tipo_r, &s.q.kinds[s.q.kind].0, false, &th);
            fine -= w + 12;
        }
        if s.q.save {
            let w = p.text_fit(fb.x + 12, fb.y + (fb.h - th.fs * 5 / 4) / 2, th.fs, say("Nome:", "Name:"), th.text2, 80, Weight::Regular);
            s.nome.draw(p, Rect::new(fb.x + 22 + w, fb.y + 6, (fine - fb.x - 22 - w).max(60), fb.h - 12), libera, &th);
        }
        resto
    }

    /// Un campo di File ha la tastiera (il nome da salvare no: quello c'è sempre).
    pub(super) fn campo_aperto(&self) -> bool {
        self.pane().rename.is_some() || self.loc_edit.is_some() || self.filter.is_some() || self.term_focus || self.note.is_some() || self.brename.is_some()
    }

    /// Un clic sul tipo apre l'elenco.
    pub(super) fn tipo_giu(&mut self, x: i32, y: i32) -> bool {
        let Some(s) = self.scelta.as_ref().filter(|s| s.tipo_r.contains(x, y)) else { return false };
        let items = s.q.kinds.iter().enumerate().map(|(i, k)| (k.0.clone(), Act::Tipo(i))).collect();
        let (sel, at) = (s.q.kind, (s.tipo_r.x, s.tipo_r.b()));
        self.apri_menu(items, None, Some(sel), at);
        true
    }

    pub(super) fn tasto_scelta(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.campo_aperto() {
            return false;
        }
        let Some(s) = &mut self.scelta else { return false };
        match k {
            Key::Esc if !self.searching => self.rispondi(Scelto::Niente),
            Key::Enter if !m.alt => self.conferma(cx),
            // Salvando, quello che si scrive è il nome.
            Key::Char(_) | Key::Backspace | Key::Delete | Key::Left | Key::Right | Key::Home | Key::End if s.q.save && !m.cmd() && !m.alt => {
                s.nome.key(k, m);
                s.sopra = None;
            }
            _ => return false,
        }
        true
    }
}
