//! Lo schermo dei programmi con le finestre. Il programma disegna nella sua memoria e ne mostra un pezzo: qui restano i
//! punti di ogni finestra, che la scrivania legge, e gli eventi di tastiera e mouse che il programma non ha ancora preso.
//! Non sa niente di Windows: le stesse finestre servono a ogni sistema.
use crate::*;
use core::mem::discriminant;
use hdraw::Px;

/// Punti in tutto per le finestre di una sessione: 4 byte l'uno, nella memoria del sistema.
const POINTS: usize = 12 << 20;
/// Finestre aperte insieme, ed eventi in attesa.
const WINDOWS: usize = 256;
const EVENTS: usize = 512;
const TITLE: usize = 256;
const ITEMS: usize = 2000;

/// Un evento per una finestra. I punti sono suoi, da in alto a sinistra.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Move { x: i32, y: i32 },
    /// Il puntatore è fermo (`Window::lock`): di quanto si è mosso il mouse.
    Push { x: i32, y: i32 },
    /// Tasto 0 sinistro, 1 destro, 2 in mezzo; `down`: giù o su.
    Button { x: i32, y: i32, which: u8, down: bool },
    /// Rotella: 120 è uno scatto, positivo in su (o a destra se `side`).
    Wheel { x: i32, y: i32, by: i32, side: bool },
    /// Codice del tasto come lo chiama Windows, carattere che scrive (0: nessuno), Maiusc 1, Ctrl 2, Alt 4.
    Key { code: u8, char: u32, down: bool, mods: u8 },
    Size { w: i32, h: i32 },
    /// Dove sta sullo schermo.
    Place { x: i32, y: i32 },
    Close,
    Focus(bool),
    /// Un menu: 0 quelli della finestra stanno per aprirsi, `MENU_NONE` quello chiesto dal programma si è chiuso senza
    /// scegliere, o la voce scelta (da 1).
    Menu(u16),
    /// La risposta a `Screen::pick`: quanti file (0: ci ha ripensato) e quale tipo aveva davanti. I nomi sono in `picked`.
    Picked { n: u16, kind: u16 },
    /// La persona ha lasciato qui dei file: i nomi sono in `Screen::dropped`.
    Drop { x: i32, y: i32 },
}

impl Event {
    /// Come lo riceve il programma: che cos'è, la finestra, quattro numeri.
    fn pack(self, id: u32) -> [i32; 6] {
        let (k, v) = match self {
            Event::Move { x, y } => (1, [x, y, 0, 0]),
            Event::Push { x, y } => (11, [x, y, 0, 0]),
            Event::Button { x, y, which, down } => (2, [x, y, which as i32, down as i32]),
            Event::Wheel { x, y, by, side } => (3, [x, y, by, side as i32]),
            Event::Key { code, char, down, mods } => (4, [code as i32, char as i32, down as i32, mods as i32]),
            Event::Size { w, h } => (5, [w, h, 0, 0]),
            Event::Close => (6, [0; 4]),
            Event::Focus(on) => (7, [on as i32, 0, 0, 0]),
            Event::Menu(id) => (8, [id as i32, 0, 0, 0]),
            Event::Place { x, y } => (9, [x, y, 0, 0]),
            Event::Picked { n, kind } => (10, [n as i32, kind as i32, 0, 0]),
            Event::Drop { x, y } => (12, [x, y, 0, 0]),
        };
        [k, id as i32, v[0], v[1], v[2], v[3]]
    }
}

/// Un menu chiuso senza scegliere (`Event::Menu`).
pub const MENU_NONE: u16 = 0xFFFF;

/// Una voce di menu, nell'ordine in cui si vedono: quelle di un menu dentro vengono dopo la sua, un livello più in là.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Item {
    pub label: String,
    /// La scorciatoia, come la scrive il programma.
    pub key: String,
    pub level: u8,
    pub enabled: bool,
    pub checked: bool,
    /// Solo un filo.
    pub line: bool,
    /// Ha un menu dentro.
    pub sub: bool,
    /// È il menu del programma, quello che sul Mac porta il suo nome.
    pub app: bool,
}

impl Item {
    /// Una riga per voce: il livello, com'è (1 spenta, 2 con la spunta, 4 un filo, 8 ha un menu dentro, 32 è il menu
    /// del programma), il testo.
    pub(crate) fn all(s: &str) -> Vec<Item> {
        s.lines().take(ITEMS).filter_map(|l| {
            let mut c = l.chars();
            let (level, how) = (c.next()?.to_digit(10)? as u8, c.next()? as u32);
            let (label, key) = c.as_str().split_once('\t').unwrap_or((c.as_str(), ""));
            Some(Item { label: Screen::title(label), key: Screen::title(key), level, enabled: how & 1 == 0, checked: how & 2 != 0, line: how & 4 != 0, sub: how & 8 != 0, app: how & 32 != 0 })
        }).collect()
    }
}

/// Un file che il programma vuole: lo sceglie la persona, in una finestra del sistema, e lui vede solo quello.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Pick {
    /// Un nome per salvare, invece di un file da aprire.
    pub save: bool,
    pub many: bool,
    /// Una cartella, con tutto quello che c'è dentro.
    pub folder: bool,
    /// Un file, o la cartella in cui ci si trova.
    pub any: bool,
    pub title: String,
    /// Da dove cominciare e il nome proposto, come li sa il programma. Possono non voler dire niente.
    pub dir: String,
    pub name: String,
    /// La finale da dare a un nome che non ne ha.
    pub ext: String,
    /// I tipi fra cui scegliere, ognuno con le sue finali («.txt»; nessuna: tutti i file), e quello davanti.
    pub kinds: Vec<(String, Vec<String>)>,
    pub kind: usize,
}

impl Pick {
    /// `salva`, `molti`, il numero del tipo e `cartella` (2: un file o una cartella); poi una riga per titolo, cartella, nome, finale e per ogni tipo.
    pub(crate) fn new(s: &str) -> Pick {
        let mut l = s.lines();
        let mut n = l.next().unwrap_or("").split(' ').map(|n| n.parse().unwrap_or(0));
        let mut n = || n.next().unwrap_or(0);
        let (save, many, kind, folder) = (n() != 0, n() != 0, n(), n());
        let mut t = || Screen::title(l.next().unwrap_or(""));
        let (title, dir, name, ext) = (t(), t(), t(), t());
        // Di un modello conta come finisce: «*.txt». Qualunque altra cosa vale tutto.
        let end = |p: &str| p.trim().strip_prefix('*').filter(|e| e.starts_with('.') && !e.contains(['*', '?'])).map(|e| e.to_lowercase());
        let kinds: Vec<_> = l.take(64).filter_map(|l| l.split_once('\t')).map(|(n, p)| (Screen::title(n), p.split(';').map(end).collect::<Option<_>>().unwrap_or_default())).collect();
        Pick { save, many, folder: folder == 1, any: folder == 2, title, dir, name, ext, kind: kind.min(kinds.len().saturating_sub(1)), kinds }
    }
}

/// I campioni di un programma in attesa di essere sentiti: stereo, a 32 bit.
#[derive(Default)]
pub struct Sound {
    pub rate: u32,
    pub q: Vec<i32>,
    /// Fotogrammi già presi da `q` e non ancora usciti dalla scheda.
    pub late: u64,
    /// Ricomincia da capo: quello che la scheda ha ancora in mano non serve più.
    pub fresh: bool,
}

impl Sound {
    pub(crate) fn left(&self) -> u64 {
        self.q.len() as u64 / 2 + self.late
    }
}

/// La riga che un programma si disegna in cima al posto del titolo. La mostra la scrivania, nel suo.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Head {
    /// Da dove a dove ha qualcosa da premere.
    pub from: i32,
    pub to: i32,
    /// Dove cominciano i suoi tasti per chiudere e ingrandire, e quanto è alta la riga.
    pub keys: i32,
    pub high: i32,
    /// Le schede, se se ne sanno i nomi, e dove premerle; `front` è quella davanti.
    pub tabs: Vec<(String, i32)>,
    pub front: usize,
}

impl Head {
    /// I cinque numeri nella prima riga, poi una riga per scheda: dove, e il nome.
    pub(crate) fn new(s: &str) -> Option<Head> {
        let mut l = s.lines();
        let mut n = l.next()?.split(' ').map(|n| n.parse::<u16>().map_or(-1, i32::from));
        let [from, to, keys, high, front] = core::array::from_fn(|_| n.next().unwrap_or(-1));
        let tabs = l.take(ITEMS).filter_map(|l| l.split_once(' ')).filter_map(|(x, t)| Some((Screen::title(t), x.parse().ok()?))).collect();
        (high > 0 && 0 <= from && from <= to && to <= keys).then_some(Head { from, to, keys, high, tabs, front: front.max(0) as usize })
    }
}

/// Una finestra principale, un menu o un avviso di un programma.
#[derive(Default)]
pub struct Window {
    pub id: u32,
    /// Il numero che le dà un programma Windows: due programmi insieme possono usare lo stesso.
    pub(crate) own: u32,
    pub(crate) pid: i32,
    pub(crate) tid: i32,
    /// La finestra a cui appartiene (0: nessuna).
    pub owner: u32,
    /// Può cambiare misura, ma non scendere sotto questa (0: non l'ha detta).
    pub sizable: bool,
    pub least: (i32, i32),
    /// Un menu o simile: senza titolo, sopra a chi la possiede.
    pub popup: bool,
    /// Vuole tutto lo schermo, senza niente intorno (i giochi, i video).
    pub full: bool,
    /// Il puntatore resta dov'è e non si vede: conta solo di quanto si muove (i giochi in prima persona).
    pub lock: bool,
    /// Prende i file che ci si lasciano sopra.
    pub drops: bool,
    pub title: String,
    /// Posto che il programma pensa di avere sullo schermo: per i menu conta la differenza con `owner`.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// `w` per `h` colori 0xFFRRGGBB, dall'alto.
    pub px: Px,
    /// Il puntatore che vuole, col numero di Windows (32512 freccia, 32513 testo, 32649 mano…; 1: nessuno).
    pub cursor: u16,
    /// La sua barra dei menu.
    pub menu: Vec<Item>,
    pub head: Option<Head>,
    /// Cambia ogni volta che mostra qualcosa.
    pub shown: u32,
    pub(crate) wake: Option<Rc<Cell<u64>>>,
}

impl Window {
    /// Alla misura nuova; falso se non c'è posto.
    pub(crate) fn resize(&mut self, w: i32, h: i32, room: usize) -> bool {
        let n = w.clamp(1, 1 << 14) as usize * h.clamp(1, 1 << 14) as usize;
        let mut px = Vec::new();
        if n > room || px.try_reserve_exact(n).is_err() {
            return false;
        }
        px.resize(n, 0xFFF3_F1EE);
        (self.px, self.w, self.h) = (px.into(), w.clamp(1, 1 << 14), h.clamp(1, 1 << 14));
        true
    }
}

/// Le finestre di una sessione, dalla più vecchia.
#[derive(Default)]
pub struct Screen {
    pub windows: Vec<Window>,
    /// Misura dello schermo vero, che la scrivania dice.
    pub size: (u16, u16),
    /// Il testo negli appunti: quello che c'era per il programma, o quello che ha copiato lui (`copied`).
    pub clip: String,
    pub copied: bool,
    /// La finestra che vuole stare davanti (0: nessuna).
    pub front: u32,
    /// Un menu da aprire subito: di che finestra, dove (come `Window::x`), le voci. Il programma aspetta la risposta.
    pub ask: Option<(u32, i32, i32, Vec<Item>)>,
    /// La finestra che ha chiesto coi suoi tasti di ingrandirsi (o tornare com'era), oppure di ridursi (falso).
    pub zoom: Option<(u32, bool)>,
    /// Un file da scegliere, e la finestra che lo chiede. La risposta è `Event::Picked`, coi percorsi in `picked`.
    pub pick: Option<(u32, Pick)>,
    /// Chi l'ha chiesto davvero, se non è quella finestra (0: è lei).
    pub(crate) asker: u32,
    pub picked: Vec<String>,
    pub dropped: Vec<String>,
    /// Un indirizzo del web, o un file (un percorso, da `/`), che il programma vuole aprire: lo decide la persona, e il programma
    /// non sa come va a finire.
    pub link: Option<String>,
    /// Quello che il programma ha stampato: il nome e il PDF. Dove va lo decide la persona.
    pub print: Option<(String, Vec<u8>)>,
    /// Quello che il programma fa sentire. Lo dà al motore del suono la scrivania.
    pub sound: Option<Sound>,
    /// Eventi non ancora presi, con la finestra, nell'ordine in cui sono successi.
    events: VecDeque<(u32, Event)>,
    /// L'ultimo `Window::id` dato a un programma Windows.
    pub(crate) last: u32,
}

impl Screen {
    /// La finestra che il processo `pid` chiama `own`; 0: non c'è.
    pub(crate) fn id_of(&self, pid: i32, own: u32) -> u32 {
        self.windows.iter().find(|w| w.pid == pid && w.own == own).map_or(0, |w| w.id)
    }
    pub fn get(&mut self, id: u32) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.id == id)
    }
    /// Punti che si possono ancora dare, oltre a quelli di `id`.
    pub(crate) fn room(&self, id: u32) -> usize {
        POINTS - self.windows.iter().filter(|w| w.id != id).map(|w| w.px.len()).sum::<usize>().min(POINTS)
    }
    pub(crate) fn full(&self) -> bool {
        self.windows.len() >= WINDOWS
    }
    /// Un evento per la finestra `id`: sveglia il suo programma. Se non li prende, i movimenti si perdono.
    pub fn send(&mut self, id: u32, e: Event) {
        let id = if matches!(e, Event::Picked { .. }) && self.asker != 0 { core::mem::take(&mut self.asker) } else { id };
        // La risposta a `pick` arriva anche a chi non ha più finestre: la passa D-Bus.
        let Some(wake) = self.get(id).map(|w| w.wake.clone()).or(matches!(e, Event::Picked { .. }).then_some(None)) else { return };
        if let (Event::Push { x, y }, Some((w, Event::Push { x: a, y: b }))) = (e, self.events.back_mut()) {
            if *w == id {
                (*a, *b) = (a.saturating_add(x), b.saturating_add(y));
                return;
            }
        }
        // Di due movimenti di fila, o due misure, o due posti, conta l'ultimo.
        if matches!(e, Event::Move { .. } | Event::Size { .. } | Event::Place { .. }) && self.events.back().is_some_and(|b| b.0 == id && discriminant(&b.1) == discriminant(&e)) {
            self.events.pop_back();
        }
        let max = if matches!(e, Event::Move { .. } | Event::Wheel { .. }) { EVENTS } else { 2 * EVENTS };
        if self.events.len() < max {
            self.events.push_back((id, e));
        }
        if let Some(c) = wake {
            c.set(1);
        }
    }
    /// Un evento come `e` per `id` aspetta ancora che il programma lo prenda.
    pub fn waiting(&self, id: u32, e: Event) -> bool {
        self.events.iter().any(|x| x.0 == id && discriminant(&x.1) == discriminant(&e))
    }
    /// La risposta a `pick` per una finestra che non c'è (mai avuta, o chiusa nel frattempo): finestra, quanti file, tipo.
    pub(crate) fn lost(&mut self) -> Option<(u32, u16, u16)> {
        let v = &self.windows;
        let i = self.events.iter().position(|e| matches!(e.1, Event::Picked { .. }) && v.iter().all(|w| w.id != e.0))?;
        let Some((id, Event::Picked { n, kind })) = self.events.remove(i) else { return None };
        Some((id, n, kind))
    }
    /// Il prossimo evento per il thread `tid`. Quelli di finestre che non ci sono più si buttano.
    pub(crate) fn take(&mut self, tid: i32) -> Option<[i32; 6]> {
        let v = &self.windows;
        self.events.retain(|e| v.iter().any(|w| w.id == e.0));
        let i = self.events.iter().position(|e| v.iter().any(|w| w.id == e.0 && w.tid == tid))?;
        let (id, e) = self.events.remove(i)?;
        Some(e.pack(self.get(id)?.own))
    }
    /// Gli eventi delle finestre di `pid`, tolti dalla coda; restano le misure che `later` non può ancora dare.
    pub(crate) fn drain(&mut self, pid: i32, later: impl Fn(u32) -> bool) -> Vec<(u32, Event)> {
        let mut v = Vec::new();
        let w = &self.windows;
        self.events.retain(|e| {
            let mio = w.iter().any(|x| x.id == e.0 && x.pid == pid) && !(matches!(e.1, Event::Size { .. }) && later(e.0));
            if mio {
                v.push(*e);
            }
            !mio
        });
        v
    }
    pub(crate) fn title(s: &str) -> String {
        s.chars().filter(|c| !c.is_control()).take(TITLE).collect()
    }
}
