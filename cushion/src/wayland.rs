//! Le finestre dei programmi Linux: il nostro lato di Wayland. Il programma si collega a `PATH`, disegna in una memoria
//! che ci passa (`wl_shm`) e ogni `commit` finisce in una `screen::Window`; gli eventi della scrivania tornano indietro.
//! Numeri e regole vengono dai protocolli pubblici (`wayland.xml`, `xdg-shell.xml`…). Una richiesta senza senso chiude
//! il collegamento, come fa ogni compositore. Titolo e bordi li mette la scrivania.
//! Non ci sono: memoria della scheda video (`dmabuf`), appunti, trascinare, tocco, schermi con un'altra scala.
use super::sys::le;
use super::*;
use screen::{Event, Screen, Window};

pub(crate) const PATH: &str = "/run/user/1000/wayland-0";
/// Punti di tutte le superfici di un programma.
const POINTS: usize = 16 << 20;
/// Oggetti al massimo, e byte che un programma può lasciare lì senza leggerli.
const OBJECTS: usize = 1 << 16;
const UNREAD: usize = 4 << 20;
/// Come i programmi chiamano il testo negli appunti, dal nome che preferiamo; e quanto ne può passare.
const TEXT: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const CLIP: usize = 4 << 20;
/// Byte delle voci di menu di un programma.
const MENU: usize = 1 << 18;
/// Da qui i numeri degli oggetti li diamo noi.
const OURS: u32 = 0xFF00_0000;
/// Sotto a quello che il programma lascia trasparente.
const PAPER: u32 = 0xFFF3_F1EE;

/// Quello che offriamo, nell'ordine dei nomi (da 1), con la versione.
const GLOBALS: [(&str, u32); 13] = [
    ("wl_compositor", 5), ("wl_subcompositor", 1), ("wl_shm", 1), ("wl_seat", 7), ("wl_output", 4), ("wl_data_device_manager", 3),
    ("xdg_wm_base", 3), ("zxdg_decoration_manager_v1", 1), ("org_kde_kwin_server_decoration_manager", 1), ("wp_cursor_shape_manager_v1", 1),
    ("zwp_pointer_constraints_v1", 1), ("zwp_relative_pointer_manager_v1", 1), ("haiku_menu_v1", 1),
];

/// La tastiera italiana: codice Linux del primo tasto di ogni fila, e di ogni tasto cosa scrive da solo, con Maiusc, con
/// AltGr e con tutti e due.
const KEYS: [(u8, &str); 6] = [
    (2, "1!¹¡ 2\"²⅛ 3£³£ 4$¼$ 5%½⅜ 6&¬⅝ 7/{⅞ 8([™ 9)]± 0=}° '?`¿ ì^~÷"),
    (16, "qQ@Ω wWłŁ eE€¢ rR¶® tTŧŦ yY←¥ uU↓↑ iI→ı oOøØ pPþÞ èé[{ +*]}"),
    (30, "aAæÆ sSß§ dDðÐ fFđª gGŋŊ hHħĦ jJ•… kKĸ& lLłŁ òç@´ à°#˝ \\|¬¦"),
    (43, "ù§`˘ zZ«< xX»> cC¢© vV“‘ bB”’ nNñÑ mMµº ,;´× .:·÷ -_–—"),
    (57, "    "),
    (86, "<>«»"),
];
/// Gli altri tasti: codice Linux, codice di Windows (che usa `screen::Event`), nome.
const NAMED: [(u8, u8, &str); 34] = [
    (1, 27, "Escape"), (14, 8, "BackSpace"), (15, 9, "Tab"), (28, 13, "Return"), (29, 17, "Control_L"), (42, 16, "Shift_L"), (54, 0, "Shift_R"), (56, 0, "Alt_L"),
    (58, 0, "Caps_Lock"), (59, 0x70, "F1"), (60, 0x71, "F2"), (61, 0x72, "F3"), (62, 0x73, "F4"), (63, 0x74, "F5"), (64, 0x75, "F6"), (65, 0x76, "F7"),
    (66, 0x77, "F8"), (67, 0x78, "F9"), (68, 0x79, "F10"), (87, 0x7A, "F11"), (88, 0x7B, "F12"), (99, 0x2C, "Print"), (100, 0, "ISO_Level3_Shift"),
    (102, 0x24, "Home"), (103, 0x26, "Up"), (104, 0x21, "Prior"), (105, 0x25, "Left"), (106, 0x27, "Right"), (107, 0x23, "End"), (108, 0x28, "Down"),
    (109, 0x22, "Next"), (110, 0x2D, "Insert"), (111, 0x2E, "Delete"), (127, 0x5D, "Menu"),
];
/// I tasti che scrivono e non sono lettere né numeri: codice di Windows e carattere.
const OEM: [(u8, char); 12] = [(0x20, ' '), (0xBA, 'è'), (0xBB, '+'), (0xBC, ','), (0xBD, '-'), (0xBE, '.'), (0xBF, 'ù'), (0xC0, 'ò'), (0xDB, '\''), (0xDC, '\\'), (0xDD, 'ì'), (0xDE, 'à')];
const SHIFT: u32 = 1;
const CTRL: u32 = 4;
const ALT: u32 = 8;
const ALTGR: u32 = 128;

/// Le forme del puntatore, nell'ordine di `wp_cursor_shape_device_v1` (da 1), coi nomi che hanno nei temi.
const SHAPES: &str = "default left_ptr arrow|context-menu|help|pointer hand1 hand2 pointing_hand|progress left_ptr_watch|wait watch|cell|crosshair cross|text xterm ibeam|vertical-text|alias|copy|\
move fleur|no-drop|not-allowed|grab|grabbing|e-resize right_side|n-resize top_side|ne-resize top_right_corner|nw-resize top_left_corner|s-resize bottom_side|se-resize bottom_right_corner|\
sw-resize bottom_left_corner|w-resize left_side|ew-resize sb_h_double_arrow size_hor|ns-resize sb_v_double_arrow size_ver|nesw-resize size_bdiag|nwse-resize size_fdiag|\
col-resize split_h|row-resize split_v";

/// Il tema dei puntatori per chi non sa chiederli per nome: nome e file (Xcursor). Sono trasparenti e alti un punto:
/// quello che conta è la punta, a tanti punti da sinistra quant'è il numero della forma.
pub fn pointers() -> impl Iterator<Item = (&'static str, Vec<u8>)> {
    SHAPES.split('|').zip(1u32..).flat_map(|(v, n)| {
        v.split(' ').map(move |name| {
            let mut b = b"Xcur".to_vec();
            [16, 0x10000, 1, 0xFFFD_0002, 24, 28, 36, 0xFFFD_0002, 24, 1, 32, 1, n, 0, 0].iter().for_each(|n: &u32| b.extend(n.to_le_bytes()));
            b.resize(b.len() + 32 * 4, 0);
            (name, b)
        })
    })
}

/// Ogni tasto che scrive: codice Linux e i suoi quattro caratteri.
fn keys() -> impl Iterator<Item = (u8, Vec<char>)> {
    KEYS.iter().flat_map(|&(from, row)| {
        let c: Vec<char> = row.chars().collect();
        c.chunks(5).map(|k| k[..k.len().min(4)].to_vec()).enumerate().map(|(i, k)| (from + i as u8, k)).collect::<Vec<_>>()
    })
}

/// La tastiera come la descrive `xkb` (formato 1): il programma la legge da un file.
/// `AltGr`, la spia e i tipi che nessun tasto usa sono per Xwayland: senza modificatori con un nome rifiuta la mappa, senza
/// spie cade se gliele chiedono, i primi quattro tipi se mancano li inventa sbagliati, e di un tipo senza nomi perde la misura.
fn keymap() -> String {
    let (mut codes, mut syms) = (String::new(), String::new());
    for (k, c) in keys() {
        codes += &format!("<K{k}>={};", k + 8);
        let v: Vec<String> = c.iter().map(|&c| format!("U{:04X}", c as u32)).collect();
        syms += &format!("key <K{k}>{{type=\"{}\",[{}]}};", if c[0].is_alphabetic() { "L" } else { "F" }, v.join(","));
    }
    for (k, _, n) in NAMED {
        codes += &format!("<K{k}>={};", k + 8);
        syms += &format!("key <K{k}>{{type=\"ONE_LEVEL\",[{n}]}};");
    }
    let two: String = ["TWO_LEVEL", "ALPHABETIC", "KEYPAD"].iter().map(|n| format!("type \"{n}\"{{modifiers=Shift;map[Shift]=Level2;level_name[Level1]=\"a\";level_name[Level2]=\"b\";}};")).collect();
    let four = |n: &str, m: &str| {
        let lock = if n == "L" { "map[Lock]=Level2;map[Lock+Mod5]=Level4;" } else { "" };
        format!("type \"{n}\"{{modifiers={m};map[Shift]=Level2;map[Mod5]=Level3;map[Shift+Mod5]=Level4;{lock}level_name[Level1]=\"a\";level_name[Level2]=\"b\";level_name[Level3]=\"c\";level_name[Level4]=\"d\";}};")
    };
    format!(
        "xkb_keymap{{xkb_keycodes \"h\"{{minimum=8;maximum=255;{codes}indicator 1=\"Caps Lock\";}};\nxkb_types \"h\"{{virtual_modifiers AltGr;type \"ONE_LEVEL\"{{modifiers=none;level_name[Level1]=\"a\";}};\
         {}{}{}}};\n\
         xkb_compatibility \"h\"{{interpret Shift_L{{action=SetMods(modifiers=Shift);}};interpret Shift_R{{action=SetMods(modifiers=Shift);}};\
         interpret Control_L{{action=SetMods(modifiers=Control);}};interpret Alt_L{{action=SetMods(modifiers=Mod1);}};\
         interpret ISO_Level3_Shift{{action=SetMods(modifiers=Mod5);}};interpret Caps_Lock{{action=LockMods(modifiers=Lock);}};indicator \"Caps Lock\"{{modifiers=Lock;}};}};\n\
         xkb_symbols \"h\"{{name[Group1]=\"Italian\";{syms}modifier_map Shift{{<K42>,<K54>}};modifier_map Lock{{<K58>}};modifier_map Control{{<K29>}};modifier_map Mod1{{<K56>}};modifier_map Mod5{{<K100>}};}};}};\n",
        two, four("F", "Shift+Mod5"), four("L", "Shift+Lock+Mod5"),
    )
}

/// Il tasto Linux per un tasto della scrivania, coi modificatori che lo scrivono.
fn key(code: u8, char: u32, mods: u8) -> Option<(u32, u32)> {
    let m = (mods & 1) as u32 * SHIFT | (mods >> 1 & 1) as u32 * CTRL | (mods >> 2 & 1) as u32 * ALT;
    let find = |c: char| keys().find_map(|(k, v)| v.iter().position(|&x| x == c).map(|l| (k as u32, l as u32)));
    if let Some(c) = char::from_u32(char).filter(|c| *c >= ' ') {
        let (k, l) = find(c)?;
        return Some((k, m & (CTRL | ALT) | (l & 1) * SHIFT | (l >> 1) * ALTGR));
    }
    if let Some(n) = NAMED.iter().find(|n| n.1 == code && code != 0) {
        return Some((n.0 as u32, m));
    }
    // Con Ctrl il carattere non c'è: conta quello scritto sul tasto.
    let c = OEM.iter().find(|o| o.0 == code).map(|o| o.1).or_else(|| (code as char).is_ascii_alphanumeric().then(|| (code as char).to_ascii_lowercase()))?;
    find(c).map(|(k, _)| (k, m))
}

type File = Rc<RefCell<Open>>;

/// Che cos'è un oggetto del programma. I numeri dentro sono di altri oggetti.
enum Ob {
    Registry,
    Compositor,
    Subcompositor,
    Shm,
    Pool(File),
    Buffer(Buffer),
    Surface(Box<Surface>),
    Subsurface(u32),
    Seat(u32),
    Pointer(u32),
    Keyboard,
    Output,
    Wm,
    Place(Placer),
    Xdg(u32),
    Top(u32),
    Popup(u32),
    Decorations,
    Decoration,
    Kde,
    Data,
    Device,
    /// Quello che il programma ha copiato: il suo nome per il testo, vuoto se testo non è.
    Source(&'static str),
    /// Quello che c'è negli appunti, da incollare.
    Offer,
    Shapes,
    Shape,
    /// Chi ferma il puntatore, e chi dice di quanto si muove.
    Locks,
    Lock(u32),
    Pushes,
    Push,
    /// I menu del programma nella barra della scrivania. È nostro, e lo usano le app del Mac (`apps/hmac`): richieste 0 `destroy`, 1
    /// `set(more, text)`, le voci come `screen::Item::all`, a pezzi finché `more` non è 0; eventi 0 `opening`, 1 `chosen(n)`.
    Menus,
    /// Ha solo richieste che non cambiano niente (`wl_region`…): il numero è quella che lo distrugge.
    Mute(u16),
}

struct Buffer {
    file: File,
    at: u64,
    w: i32,
    h: i32,
    stride: u64,
    /// La trasparenza conta.
    alpha: bool,
}

/// Dove va un menu: misura, riquadro a cui si attacca, lato, verso, spostamento, e che cosa può fare se esce dallo schermo.
#[derive(Clone, Copy, Default)]
struct Placer {
    size: [i32; 2],
    rect: [i32; 4],
    anchor: u32,
    gravity: u32,
    by: [i32; 2],
    fit: u32,
}

impl Placer {
    /// L'angolo in alto a sinistra, visto dalla finestra che lo apre: lei è in `from` su uno schermo grande `size`.
    fn fit(&self, from: [i32; 2], size: (u16, u16)) -> [i32; 2] {
        let (p, q) = (self.at(1), self.at(-1));
        core::array::from_fn(|i| {
            let max = ([size.0, size.1][i] as i32 - self.size[i]).max(0);
            let into = |p: i32| from[i].saturating_add(p).clamp(0, max).saturating_sub(from[i]);
            // Dall'altra parte, se lì ci sta; se no scivola.
            let p = if self.fit >> (2 + i) & 1 != 0 && into(p[i]) != p[i] && into(q[i]) == q[i] { q[i] } else { p[i] };
            if self.fit >> i & 1 != 0 { into(p) } else { p }
        })
    }

    /// Come lo chiede (`to` 1), o girato dall'altra parte (-1).
    fn at(&self, to: i32) -> [i32; 2] {
        // Per ogni lato: 0 al centro, -1 prima, 1 dopo.
        let side = |v: u32| [matches!(v, 4 | 7 | 8) as i32 - matches!(v, 3 | 5 | 6) as i32, matches!(v, 2 | 6 | 8) as i32 - matches!(v, 1 | 5 | 7) as i32];
        let (a, g) = (side(self.anchor).map(|v| v * to), side(self.gravity).map(|v| v * to));
        core::array::from_fn(|i| {
            let p = self.rect[i].saturating_add(self.rect[i + 2] / 2 * (1 + a[i]) + if a[i] > 0 { self.rect[i + 2] % 2 } else { 0 });
            p.saturating_add(self.by[i]).saturating_add(self.size[i] / 2 * (g[i] - 1))
        })
    }
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Role {
    #[default]
    None,
    Top,
    Popup,
    Sub,
}

#[derive(Default)]
struct Surface {
    /// Il contenuto di adesso.
    px: Vec<u32>,
    w: i32,
    h: i32,
    /// Prossimo contenuto (0: nessuno), e il riquadro cambiato.
    next: Option<u32>,
    dirty: Option<[i32; 4]>,
    frames: Vec<u32>,
    role: Role,
    /// Chi gli sta sopra: la finestra che l'ha aperto, o la superficie di cui è un pezzo.
    parent: u32,
    at: [i32; 2],
    /// Dove sta la finestra sullo schermo, se la scrivania l'ha detto.
    place: Option<[i32; 2]>,
    /// I suoi pezzi, dal basso; il suo numero segna dove sta lui.
    pile: Vec<u32>,
    /// I suoi oggetti `xdg_surface` e `xdg_toplevel` o `xdg_popup`.
    xdg: u32,
    top: u32,
    /// La parte che è finestra davvero, senza le ombre.
    geo: Option<[i32; 4]>,
    /// La finestra sullo schermo, se c'è, e la misura che le abbiamo chiesto.
    win: u32,
    size: [i32; 2],
    /// Le abbiamo detto la sua misura; numero dell'ultima richiesta, e dell'ultima che ha accettato.
    told: bool,
    /// A tutto schermo, e com'era prima.
    full: Option<[i32; 2]>,
    asked: u32,
    done: u32,
    grab: bool,
    title: String,
    limits: [i32; 4],
    cursor: u16,
    /// È una finestra di Xwayland: il suo numero per X11 (`xwm.rs`), che la governa.
    x11: u32,
}

#[derive(Default)]
pub(crate) struct Way {
    clients: Vec<Client>,
    /// Il numero dell'ultima finestra: 0 se non se n'è mai aperta una.
    pub(crate) last: u32,
    /// La tastiera, scritta una volta sola.
    keymap: Option<(File, u32)>,
    /// Gli appunti offerti ai programmi, e quante volte sono cambiati.
    clip: String,
    clips: u32,
}

struct Client {
    pid: i32,
    read: End,
    write: End,
    ob: BTreeMap<u32, Ob>,
    serial: u32,
    /// Chi vuole sapere quando può disegnare ancora: glielo si dice al prossimo giro.
    frames: Vec<u32>,
    /// La superficie davanti, quella con la tastiera, quella sotto il puntatore.
    front: u32,
    focus: u32,
    over: u32,
    mods: u32,
    /// I tasti giù: codice di Windows e di Linux. `holds`: la scrivania dice anche quando Maiusc e Ctrl tornano su.
    down: Vec<(u8, u32)>,
    holds: bool,
    /// Gli appunti che gli abbiamo offerto, e l'ultimo numero dato da noi.
    clip: u32,
    offer: u32,
    /// Quello che ha copiato lui, e da dove lo stiamo leggendo.
    source: u32,
    copy: Option<(End, Vec<u8>)>,
    /// I suoi menu, e il pezzo arrivato finora di quelli nuovi.
    menu: Vec<screen::Item>,
    items: String,
    dead: bool,
}

/// Gli argomenti di una richiesta.
struct Args<'a>(&'a [u8]);

impl<'a> Args<'a> {
    fn u(&mut self) -> Option<u32> {
        let (a, b) = self.0.split_first_chunk::<4>()?;
        self.0 = b;
        Some(u32::from_le_bytes(*a))
    }
    fn i(&mut self) -> Option<i32> {
        self.u().map(|v| v as i32)
    }
    fn is<const N: usize>(&mut self) -> Option<[i32; N]> {
        let mut v = [0; N];
        for x in &mut v {
            *x = self.i()?;
        }
        Some(v)
    }
    fn s(&mut self) -> Option<&'a str> {
        let n = self.u()? as usize;
        let (a, b) = self.0.split_at_checked(n.checked_next_multiple_of(4)?)?;
        self.0 = b;
        core::str::from_utf8(a.get(..n.checked_sub(1)?)?).ok()
    }
}

/// Un messaggio per il programma.
struct Msg(Vec<u8>);

impl Msg {
    fn new(id: u32, op: u32) -> Msg {
        Msg([id.to_le_bytes(), op.to_le_bytes()].concat())
    }
    fn u(mut self, v: u32) -> Msg {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn b(self, v: &[u8]) -> Msg {
        let mut m = self.u(v.len() as u32);
        m.0.extend(v);
        m.0.resize(m.0.len().next_multiple_of(4), 0);
        m
    }
    fn s(self, v: &str) -> Msg {
        self.b(&[v.as_bytes(), &[0]].concat())
    }
}

fn fixed(v: i32) -> u32 {
    (v.clamp(-1 << 22, 1 << 22) * 256) as u32
}

/// `s` sopra `d`, coi colori già moltiplicati per la trasparenza.
fn over(d: &mut u32, s: u32) {
    let a = 255 - (s >> 24);
    if a == 0 {
        *d = s;
    } else if a != 255 {
        let f = |v: u32| (v * a + 127) / 255;
        let k = |b: u32| ((s >> b & 255) + f(*d >> b & 255)).min(255) << b;
        *d = 0xFF00_0000 | k(16) | k(8) | k(0);
    }
}

impl Way {
    /// Un programma si è collegato: i capi che restano a noi.
    pub(crate) fn enter(&mut self, pid: i32, read: End, write: End) {
        self.clients.push(Client { pid, read, write, ob: BTreeMap::new(), serial: 0, frames: Vec::new(), front: 0, focus: 0, over: 0, mods: 0, down: Vec::new(), holds: false, clip: 0, offer: OURS, source: 0, copy: None, menu: Vec::new(), items: String::new(), dead: false });
    }
    /// Teniamo ancora il file `id`.
    pub(crate) fn holds(&self, id: u64) -> bool {
        let is = |f: &File| matches!(f.borrow().obj, Obj::File(i) if i == id);
        self.keymap.as_ref().is_some_and(|k| is(&k.0)) || self.clients.iter().any(|c| c.ob.values().any(|o| matches!(o, Ob::Pool(f) | Ob::Buffer(Buffer { file: f, .. }) if is(f))))
    }
}

impl Session {
    /// Risponde ai programmi con le finestre. Vero se c'era qualcosa da fare.
    pub(crate) fn wayland(&mut self, w: &mut World) -> bool {
        if self.way.clients.iter().all(|c| c.read.0.borrow().buf.len() < 8 && c.read.0.borrow().writers.strong_count() > 0) {
            return false;
        }
        let mut v = core::mem::take(&mut self.way.clients);
        v.retain_mut(|c| c.serve(self, w));
        self.way.clients.extend(v);
        true
    }

    /// Un giro della scrivania: gli eventi per i programmi, e il permesso di disegnare ancora.
    pub(crate) fn wayland_turn(&mut self, w: &World) {
        let ms = ((w.mono)() / 1_000_000) as u32;
        let mut v = core::mem::take(&mut self.way.clients);
        for c in &mut v {
            c.events(&mut self.screen, &mut self.bus, &mut self.xwm, ms);
            c.copied(&mut self.screen, &mut self.way);
        }
        // Copiato altrove: quello dei programmi non vale più.
        if self.screen.clip != self.way.clip {
            self.way.clip.clone_from(&self.screen.clip);
            self.way.clips += 1;
            v.iter_mut().for_each(|c| c.lose());
        }
        self.xwm.offer(&self.screen.clip);
        for c in &mut v {
            c.offer(self.way.clips);
            for f in core::mem::take(&mut c.frames) {
                c.ev(f, 0, &[ms]);
                c.ev(1, 1, &[f]);
            }
        }
        self.way.clients.extend(v);
    }
}

impl Session {
    /// Le superfici che Xwayland ha fatto per le finestre di X11: diventano finestre, o cambiano titolo e posto.
    pub(crate) fn adopt(&mut self) -> bool {
        let Some(k) = self.way.clients.iter().position(|c| c.pid == self.xwm.pid) else { return false };
        let mut c = self.way.clients.remove(k);
        let mut any = false;
        let mut wins = core::mem::take(&mut self.xwm.wins);
        let known: Vec<(u32, u32, [i32; 4])> = wins.iter().filter(|w| w.taken).map(|w| (w.id, w.surface, w.at)).collect();
        // Un menu è della finestra che lo dice, o di quella davanti.
        let front = Some(c.front).filter(|&f| c.sf(f).is_some_and(|x| x.role == Role::Top)).unwrap_or(0);
        for w in wins.iter_mut().filter(|w| w.surface != 0 && (!w.taken || w.new)) {
            let Some(x) = c.sf(w.surface).filter(|x| x.role == Role::None || x.x11 == w.id) else { continue };
            let up = known.iter().find(|k| k.0 == w.over).map_or(if w.popup { front } else { 0 }, |k| k.1);
            if x.x11 == 0 {
                // Senza una finestra a cui stare attaccato (la schermata di avvio di un programma) è una finestra anche lui.
                (x.role, x.x11, x.told) = (if w.popup && up != 0 { Role::Popup } else { Role::Top }, w.id, true);
            }
            (x.parent, x.limits) = (up, w.limits);
            x.title.clone_from(&w.title);
            let (win, popup) = (x.win, x.role == Role::Popup);
            if popup {
                let from = known.iter().find(|k| k.1 == up).map_or([0; 4], |k| k.2);
                x.at = [w.at[0] - from[0], w.at[1] - from[1]];
            }
            (w.taken, w.new, any) = (true, false, true);
            if let Some(o) = self.screen.get(win) {
                o.title.clone_from(&w.title);
            }
            if win == 0 || popup {
                c.paint(self, w.surface);
            }
        }
        self.xwm.wins = wins;
        self.way.clients.insert(k, c);
        any
    }
}

impl Client {
    fn send(&self, mut m: Msg) {
        let n = m.0.len() as u32;
        m.0[6..8].copy_from_slice(&(n as u16).to_le_bytes());
        self.write.0.borrow_mut().buf.extend(m.0);
    }
    fn ev(&self, id: u32, op: u32, v: &[u32]) {
        self.send(v.iter().fold(Msg::new(id, op), |m, &x| m.u(x)));
    }
    fn tick(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }
    fn add(&mut self, id: u32, o: Ob) -> Option<()> {
        if id < 2 || id >= OURS || self.ob.len() >= OBJECTS || self.ob.contains_key(&id) {
            return None;
        }
        self.ob.insert(id, o);
        Some(())
    }
    fn sf(&mut self, id: u32) -> Option<&mut Surface> {
        match self.ob.get_mut(&id) {
            Some(Ob::Surface(s)) => Some(s),
            _ => None,
        }
    }
    /// La superficie della finestra `win`.
    fn of(&self, win: u32) -> Option<u32> {
        self.ob.iter().find_map(|(&k, o)| matches!(o, Ob::Surface(s) if s.win == win).then_some(k))
    }
    fn every(&self, f: impl Fn(&Ob) -> bool) -> Vec<u32> {
        self.ob.iter().filter(|(_, o)| f(o)).map(|(&k, _)| k).collect()
    }

    /// Legge ed esegue le richieste arrivate. Falso se il programma se n'è andato.
    fn serve(&mut self, s: &mut Session, w: &mut World) -> bool {
        while !self.dead {
            let m: Vec<u8> = {
                let mut p = self.read.0.borrow_mut();
                let h: Vec<u8> = p.buf.iter().take(8).copied().collect();
                let n = if h.len() < 8 { break } else { le(&h, 6, 2) as usize };
                if n < 8 || n % 4 != 0 {
                    self.dead = true;
                    break;
                }
                if p.buf.len() < n {
                    break;
                }
                p.buf.drain(..n).collect()
            };
            let (id, op) = (le(&m, 0, 4) as u32, le(&m, 4, 2) as u16);
            if self.ask(s, w, id, op, Args(&m[8..])).is_none() {
                self.send(Msg::new(1, 0).u(id).u(1).s(&format!("richiesta {op} non valida")));
                self.dead = true;
            }
        }
        self.dead |= self.read.0.borrow().writers.strong_count() == 0 || self.write.0.borrow().buf.len() > UNREAD;
        if self.dead {
            for f in self.every(|o| matches!(o, Ob::Surface(_))) {
                self.hide(&mut s.screen, f);
            }
        }
        !self.dead
    }

    /// Una richiesta. `None`: non ha senso.
    fn ask(&mut self, s: &mut Session, w: &mut World, id: u32, op: u16, mut a: Args) -> Option<()> {
        if id == 1 {
            let new = a.u()?;
            match op {
                0 => {
                    let n = self.tick();
                    self.ev(new, 0, &[n]);
                    self.ev(1, 1, &[new]);
                }
                _ => {
                    self.add(new, Ob::Registry)?;
                    for (i, (n, v)) in GLOBALS.iter().enumerate() {
                        self.send(Msg::new(new, 0).u(i as u32 + 1).s(n).u(*v));
                    }
                }
            }
            return Some(());
        }
        // Chi si distrugge esce dalla lista; gli altri restano dove sono.
        let gone = match self.ob.get(&id)? {
            Ob::Registry | Ob::Compositor | Ob::Shm | Ob::Data | Ob::Kde => false,
            Ob::Pool(_) | Ob::Pointer(_) => op == 1,
            Ob::Seat(_) => op == 3,
            Ob::Device | Ob::Offer => op == 2,
            Ob::Source(_) => op == 1,
            Ob::Mute(n) => op == *n,
            _ => op == 0,
        };
        if gone {
            self.drop_ob(s, id);
            if id < OURS {
                self.ev(1, 1, &[id]);
            }
            return Some(());
        }
        match (self.ob.get_mut(&id)?, op) {
            (Ob::Registry, 0) => {
                let (n, _, v, new) = (a.u()?, a.s()?, a.u()?, a.u()?);
                self.bind(s, n, v, new)?;
            }
            (Ob::Compositor, 0) => self.add(a.u()?, Ob::Surface(Box::new(Surface { cursor: 32512, ..Default::default() })))?,
            (Ob::Compositor, 1) => self.add(a.u()?, Ob::Mute(0))?,
            (Ob::Subcompositor, 1) => {
                let (new, f, up) = (a.u()?, a.u()?, a.u()?);
                self.sf(up)?;
                let x = self.sf(f).filter(|x| x.role == Role::None && f != up)?;
                (x.role, x.parent) = (Role::Sub, up);
                let p = self.sf(up)?;
                if p.pile.is_empty() {
                    p.pile.push(up);
                }
                p.pile.push(f);
                self.add(new, Ob::Subsurface(f))?;
            }
            (&mut Ob::Subsurface(f), 1) => {
                let at = a.is()?;
                if let Some(x) = self.sf(f) {
                    x.at = at;
                }
            }
            (&mut Ob::Subsurface(f), 2 | 3) => {
                let near = a.u()?;
                let up = self.sf(f).map_or(0, |x| x.parent);
                if let Some(p) = self.sf(up) {
                    p.pile.retain(|&k| k != f);
                    let i = p.pile.iter().position(|&k| k == near)?;
                    p.pile.insert(i + (op == 2) as usize, f);
                }
            }
            (Ob::Subsurface(_), _) => {}
            (Ob::Shm, 0) => {
                let new = a.u()?;
                let f = self.read.0.borrow_mut().fds.pop_front()?.1;
                self.add(new, Ob::Pool(f))?;
            }
            (Ob::Pool(f), 0) => {
                let (file, new, [at, w, h, stride], fmt) = (f.clone(), a.u()?, a.is()?, a.u()?);
                if at < 0 || w < 1 || h < 1 || w > 1 << 14 || h > 1 << 14 || (stride as i64) < w as i64 * 4 || fmt > 1 {
                    return None;
                }
                self.add(new, Ob::Buffer(Buffer { file, at: at as u64, w, h, stride: stride as u64, alpha: fmt == 0 }))?;
            }
            (Ob::Pool(_), 2) => {}
            (Ob::Surface(x), _) => match op {
                1 => {
                    let b = a.u()?;
                    x.next = Some(b);
                }
                2 | 9 => {
                    let [l, t, w, h] = a.is()?;
                    let d = x.dirty.unwrap_or([i32::MAX, i32::MAX, 0, 0]);
                    x.dirty = Some([d[0].min(l), d[1].min(t), d[2].max(l.saturating_add(w)), d[3].max(t.saturating_add(h))]);
                }
                3 => x.frames.push(a.u().filter(|&f| f > 1)?),
                6 => self.commit(s, w, id)?,
                _ => {}
            },
            (&mut Ob::Seat(v), 0..=2) => {
                let new = a.u()?;
                match op {
                    0 => self.add(new, Ob::Pointer(v))?,
                    1 => {
                        self.add(new, Ob::Keyboard)?;
                        self.keyboard(s, w, new, v)?;
                    }
                    _ => self.add(new, Ob::Mute(0))?,
                }
            }
            // Il puntatore disegnato dal programma non si vede: resta il nostro, della forma che chiede per nome o
            // prendendola fra le nostre (`pointers`).
            (Ob::Pointer(_), 0) | (Ob::Shape, 1) => {
                let (_, mut n) = (a.u()?, a.u()?);
                let nessuno = op == 0 && n == 0;
                if op == 0 {
                    let (x, y) = (a.u()?, a.u()?);
                    n = if y == 0 { x } else { 0 };
                }
                let c = match n {
                    _ if nessuno => 1,
                    4 | 16 | 17 => 32649,
                    9 | 10 => 32513,
                    8 => 32515,
                    21 | 23 | 29 => 32642,
                    20 | 24 | 28 => 32643,
                    18 | 25 | 26 | 30 => 32644,
                    19 | 22 | 27 | 31 => 32645,
                    _ => 32512,
                };
                let over = self.over;
                if let Some(x) = self.sf(over) {
                    x.cursor = c;
                    let win = x.win;
                    s.screen.get(win).into_iter().for_each(|w| w.cursor = c);
                }
            }
            (Ob::Wm, 1) => self.add(a.u()?, Ob::Place(Placer::default()))?,
            (Ob::Wm, 2) => {
                let (new, f) = (a.u()?, a.u()?);
                self.sf(f).filter(|x| x.role == Role::None && x.xdg == 0)?.xdg = new;
                self.add(new, Ob::Xdg(f))?;
            }
            (Ob::Wm, _) => {}
            (Ob::Place(p), _) => match op {
                1 => p.size = a.is()?.map(|v: i32| v.clamp(1, 1 << 14)),
                2 => p.rect = a.is()?.map(|v: i32| v.clamp(-1 << 16, 1 << 16)),
                3 => p.anchor = a.u()?,
                4 => p.gravity = a.u()?,
                5 => p.fit = a.u()?,
                6 => p.by = a.is()?,
                _ => {}
            },
            (&mut Ob::Xdg(f), 1) => {
                let new = a.u()?;
                self.add(new, Ob::Top(f))?;
                let x = self.sf(f).filter(|x| x.role == Role::None)?;
                (x.role, x.top) = (Role::Top, new);
            }
            (&mut Ob::Xdg(f), 2) => {
                let (new, up, p) = (a.u()?, a.u()?, a.u()?);
                let Some(&Ob::Place(p)) = self.ob.get(&p) else { return None };
                let up = match self.ob.get(&up) { Some(&Ob::Xdg(u)) if u != f => u, _ => return None };
                self.add(new, Ob::Popup(f))?;
                let at = self.put(p, up, s.screen.size);
                let x = self.sf(f).filter(|x| x.role == Role::None)?;
                (x.role, x.top, x.parent, x.at, x.size) = (Role::Popup, new, up, at, p.size);
            }
            (&mut Ob::Xdg(f), 3) => {
                let g: [i32; 4] = a.is()?;
                self.sf(f)?.geo = Some(g).filter(|g| g[2] > 0 && g[3] > 0);
            }
            (&mut Ob::Xdg(f), 4) => self.sf(f)?.done = a.u()?,
            (&mut Ob::Top(f), _) => {
                let v = match op {
                    1 => match self.ob.get(&a.u()?) { Some(&Ob::Top(u)) if u != f => u, _ => 0 },
                    _ => 0,
                };
                let x = self.sf(f)?;
                match op {
                    1 => x.parent = v,
                    2 => x.title = Screen::title(a.s()?),
                    7 => x.limits[2..].copy_from_slice(&a.is::<2>()?),
                    8 => x.limits[..2].copy_from_slice(&a.is::<2>()?),
                    11 | 12 => {
                        let all = [s.screen.size.0 as i32, s.screen.size.1 as i32];
                        match x.full.take() {
                            Some(v) if op == 12 => x.size = v,
                            v if op == 11 => (x.full, x.size) = (Some(v.unwrap_or(x.size)), all),
                            _ => {}
                        }
                    }
                    _ => {}
                }
                // Ingrandita: decide la scrivania, ma una risposta la vuole.
                if (9..=12).contains(&op) && x.told {
                    self.configure(f);
                }
                let (win, t) = self.sf(f).map(|x| (x.win, x.title.clone()))?;
                if let (2, Some(w)) = (op, s.screen.get(win)) {
                    w.title = t;
                }
            }
            (&mut Ob::Popup(f), 1) => self.sf(f)?.grab = true,
            (&mut Ob::Popup(f), 2) => {
                let (p, token) = (a.u()?, a.u()?);
                let Some(&Ob::Place(p)) = self.ob.get(&p) else { return None };
                let up = self.sf(f)?.parent;
                let at = self.put(p, up, s.screen.size);
                let x = self.sf(f)?;
                (x.at, x.size) = (at, p.size);
                self.ev(id, 2, &[token]);
                self.configure(f);
                self.paint(s, f);
            }
            // I bordi sono sempre nostri.
            (Ob::Decorations, 1) => {
                let new = a.u()?;
                self.add(new, Ob::Decoration)?;
                self.ev(new, 0, &[2]);
            }
            (Ob::Decoration, _) => self.ev(id, 0, &[2]),
            (Ob::Kde, 0) => {
                let new = a.u()?;
                self.add(new, Ob::Mute(0))?;
                self.ev(new, 0, &[2]);
            }
            (Ob::Data, 0) => self.add(a.u()?, Ob::Source(""))?,
            (Ob::Data, 1) => {
                self.add(a.u()?, Ob::Device)?;
                self.clip = 0;
            }
            (Ob::Source(m), 0) => {
                let (n, has) = (a.s()?, TEXT.iter().position(|t| t == m).unwrap_or(TEXT.len()));
                *m = TEXT.iter().take(has).find(|t| **t == n).unwrap_or(m);
            }
            (Ob::Device, 1) => {
                let new = a.u()?;
                // GTK lo dice due volte di fila.
                if new == self.source && self.copy.is_some() {
                    return Some(());
                }
                self.lose();
                if let Some(&Ob::Source(m)) = self.ob.get(&new).filter(|_| new != 0) {
                    self.source = new;
                    if !m.is_empty() {
                        let (r, x) = crate::sys::tube();
                        self.write.0.borrow_mut().attach(0, [Rc::new(RefCell::new(Open { obj: Obj::Pipe(None, Some(x)), pos: 0, flags: 1, list: Vec::new(), tries: 0 }))]);
                        self.send(Msg::new(new, 1).s(m));
                        self.copy = Some((r, Vec::new()));
                    }
                }
            }
            (Ob::Offer, 1) => {
                a.s()?;
                let f = self.read.0.borrow_mut().fds.pop_front()?.1;
                let o = f.borrow();
                if let Obj::Pipe(_, Some(p)) = &o.obj {
                    p.0.borrow_mut().buf.extend(s.way.clip.as_bytes());
                }
            }
            // Trascinare fuori non si può: la sorgente lo sa subito.
            (Ob::Device, 0) => match a.u()? {
                0 => {}
                from => self.ev(from, 2, &[]),
            },
            (Ob::Shapes, 1 | 2) => self.add(a.u()?, Ob::Shape)?,
            (Ob::Locks, 1 | 2) => {
                let (new, f) = (a.u()?, a.u()?);
                // Tenerlo dentro la finestra (2) non si può: gli si dice di sì, e non cambia niente.
                self.add(new, if op == 1 { Ob::Lock(f) } else { Ob::Mute(0) })?;
                self.ev(new, 0, &[]);
                self.lock(&mut s.screen, f);
            }
            (Ob::Pushes, 1) => self.add(a.u()?, Ob::Push)?,
            (Ob::Menus, 1) => {
                let more = a.u()?;
                self.items += a.s()?;
                if self.items.len() > MENU {
                    return None;
                }
                if more == 0 {
                    self.menu = screen::Item::all(&core::mem::take(&mut self.items));
                    let pid = self.pid;
                    s.screen.windows.iter_mut().filter(|w| w.pid == pid && !w.popup).for_each(|w| {
                        // Anche un menu già aperto si aggiorna.
                        w.shown = w.shown.wrapping_add(1).max(1);
                        w.menu.clone_from(&self.menu);
                    });
                }
            }
            (Ob::Lock(_), _) => {}
            (Ob::Mute(_) | Ob::Device | Ob::Source(_) | Ob::Offer, _) => {}
            _ => return None,
        }
        Some(())
    }

    fn bind(&mut self, s: &Session, n: u32, v: u32, id: u32) -> Option<()> {
        let max = GLOBALS.get(n.checked_sub(1)? as usize)?.1;
        if v == 0 || v > max {
            return None;
        }
        self.add(id, match n {
            1 => Ob::Compositor,
            2 => Ob::Subcompositor,
            3 => Ob::Shm,
            4 => Ob::Seat(v),
            5 => Ob::Output,
            6 => Ob::Data,
            7 => Ob::Wm,
            8 => Ob::Decorations,
            9 => Ob::Kde,
            10 => Ob::Shapes,
            11 => Ob::Locks,
            12 => Ob::Pushes,
            _ => Ob::Menus,
        })?;
        match n {
            3 => [0, 1].iter().for_each(|&f| self.ev(id, 0, &[f])),
            4 => {
                self.ev(id, 0, &[1 | 2]);
                if v > 1 {
                    self.send(Msg::new(id, 1).s("seat0"));
                }
            }
            5 => {
                let (w, h) = (s.screen.size.0 as u32, s.screen.size.1 as u32);
                // Millimetri come se fossero 96 punti per pollice.
                self.send([0, 0, w * 254 / 960, h * 254 / 960, 0].iter().fold(Msg::new(id, 0), |m, &x| m.u(x)).s("HaikuOS").s("schermo").u(0));
                self.ev(id, 1, &[3, w, h, 60_000]);
                if v > 3 {
                    self.send(Msg::new(id, 4).s("HAIKU-1"));
                }
                if v > 1 {
                    self.ev(id, 3, &[1]);
                    self.ev(id, 2, &[]);
                }
            }
            9 => self.ev(id, 0, &[2]),
            _ => {}
        }
        Some(())
    }

    /// Dà la tastiera a chi la chiede: la mappa, e che i tasti tenuti giù li ripete la scrivania.
    fn keyboard(&mut self, s: &mut Session, w: &mut World, id: u32, v: u32) -> Option<()> {
        if s.way.keymap.is_none() {
            let (o, t) = (s.memfd(w).ok()?, keymap() + "\0");
            if let Obj::File(f) = o.borrow().obj {
                w.files.write(f, 0, t.as_bytes()).ok()?;
            }
            s.way.keymap = Some((o, t.len() as u32));
        }
        let (o, n) = s.way.keymap.clone()?;
        self.write.0.borrow_mut().attach(0, [o]);
        self.ev(id, 0, &[1, n]);
        if v > 3 {
            self.ev(id, 5, &[0, 600]);
        }
        let f = self.focus;
        if f != 0 {
            let n = self.tick();
            self.ev(id, 1, &[n, f, 0]);
            self.ev(id, 4, &[n, self.mods, 0, 0, 0]);
        }
        Some(())
    }

    // ---- Appunti ----

    /// Quello che il programma ha copiato non è più negli appunti.
    fn lose(&mut self) {
        let s = core::mem::take(&mut self.source);
        self.copy = None;
        if self.ob.contains_key(&s) {
            self.ev(s, 2, &[]);
        }
    }

    /// Porta negli appunti di tutti quello che il programma ha copiato, quando ha finito di scriverlo.
    fn copied(&mut self, sc: &mut Screen, way: &mut Way) {
        let Some((End(p, _), b)) = &mut self.copy else { return };
        b.extend(p.borrow_mut().buf.drain(..));
        if b.len() > CLIP {
            self.copy = None;
        } else if p.borrow().writers.strong_count() == 0 {
            if !b.is_empty() {
                sc.clip = String::from_utf8_lossy(b).into_owned();
                sc.copied = true;
                way.clip.clone_from(&sc.clip);
                way.clips += 1;
                // Il suo ce l'ha già.
                self.clip = way.clips;
            }
            self.copy = None;
        }
    }

    /// Offre gli appunti, la volta `n` che cambiano, a chi ha la tastiera.
    fn offer(&mut self, n: u32) {
        if self.focus == 0 || self.clip == n || self.ob.len() >= OBJECTS {
            return;
        }
        self.clip = n;
        for d in self.every(|o| matches!(o, Ob::Device)) {
            let id = self.offer;
            self.offer += 1;
            self.ob.insert(id, Ob::Offer);
            self.ev(d, 0, &[id]);
            TEXT.iter().for_each(|m| self.send(Msg::new(id, 0).s(m)));
            self.ev(d, 5, &[id]);
        }
    }

    /// Dove si apre il menu `p` di `up`, su uno schermo grande `size`.
    fn put(&self, p: Placer, up: u32, size: (u16, u16)) -> [i32; 2] {
        let (mut at, mut f) = ([0i32; 2], up);
        for _ in 0..16 {
            let Some(Ob::Surface(x)) = self.ob.get(&f) else { break };
            let menu = x.role == Role::Popup;
            let Some(by) = x.place.or(menu.then_some(x.at)) else { break };
            at = [at[0].saturating_add(by[0]), at[1].saturating_add(by[1])];
            if !menu {
                return p.fit(at, size);
            }
            f = x.parent;
        }
        p.at(1)
    }

    /// `id` non c'è più, e quello che reggeva nemmeno.
    fn drop_ob(&mut self, s: &mut Session, id: u32) {
        match self.ob.remove(&id) {
            Some(Ob::Surface(x)) => {
                self.ob.insert(id, Ob::Surface(x));
                self.hide(&mut s.screen, id);
                let up = self.sf(id).filter(|x| x.role == Role::Sub).map_or(0, |x| x.parent);
                self.ob.remove(&id);
                if let Some(p) = self.sf(up) {
                    p.pile.retain(|&k| k != id);
                    self.paint(s, up);
                }
                if self.over == id {
                    self.over = 0;
                }
            }
            Some(Ob::Top(f) | Ob::Popup(f)) => {
                self.hide(&mut s.screen, f);
                if let Some(x) = self.sf(f) {
                    (x.role, x.top, x.parent, x.grab, x.full) = (Role::None, 0, 0, false, None);
                }
            }
            Some(Ob::Lock(f)) => self.lock(&mut s.screen, f),
            Some(Ob::Xdg(f)) => self.sf(f).into_iter().for_each(|x| x.xdg = 0),
            Some(Ob::Subsurface(f)) => {
                let up = self.sf(f).map_or(0, |x| core::mem::take(&mut x.parent));
                self.sf(f).into_iter().for_each(|x| x.role = Role::None);
                if let Some(p) = self.sf(up) {
                    p.pile.retain(|&k| k != f);
                    self.paint(s, up);
                }
            }
            _ => {}
        }
    }

    /// Toglie la finestra della superficie `f`, coi menu aperti sopra.
    fn hide(&mut self, sc: &mut Screen, f: u32) {
        let Some(x) = self.sf(f) else { return };
        (x.told, x.asked, x.done) = (false, 0, 0);
        let win = core::mem::take(&mut x.win);
        if win == 0 {
            return;
        }
        sc.windows.retain(|w| w.id != win);
        if self.front == f {
            self.front = 0;
        }
        if self.over == f {
            self.leave();
        }
        self.refocus();
    }

    /// Chiede al programma la misura `size` della superficie `f`, con lo stato di adesso.
    fn configure(&mut self, f: u32) {
        let front = self.front == f;
        let n = self.tick();
        let Some(x) = self.sf(f).filter(|x| x.x11 == 0) else { return };
        x.asked = n;
        let (role, top, xdg, at, [w, h], full) = (x.role, x.top, x.xdg, x.at, x.size, x.full.is_some());
        match role {
            Role::Top => self.send(Msg::new(top, 0).u(w as u32).u(h as u32).b(&[4u32, 2].iter().zip([front, full]).filter(|x| x.1).flat_map(|x| x.0.to_le_bytes()).collect::<Vec<_>>())),
            Role::Popup => self.ev(top, 0, &[at[0] as u32, at[1] as u32, w as u32, h as u32]),
            _ => return,
        }
        self.ev(xdg, 0, &[n]);
    }

    fn commit(&mut self, s: &mut Session, w: &mut World, f: u32) -> Option<()> {
        let x = self.sf(f)?;
        let (frames, next, dirty) = (core::mem::take(&mut x.frames), x.next.take(), x.dirty.take());
        self.frames.extend(frames);
        match next {
            Some(0) => {
                let x = self.sf(f)?;
                (x.px, x.w, x.h) = (Vec::new(), 0, 0);
                self.hide(&mut s.screen, f);
            }
            Some(b) => {
                let Some(Ob::Buffer(b_)) = self.ob.get(&b) else { return Some(()) };
                let used: usize = self.ob.iter().map(|(&k, o)| if let (Ob::Surface(x), true) = (o, k != f) { x.px.len() } else { 0 }).sum();
                let (bw, bh) = (b_.w, b_.h);
                let Some(Ob::Surface(x)) = self.ob.get(&f) else { return None };
                let n = bw as usize * bh as usize;
                let (mut px, mut area) = (Vec::new(), dirty.unwrap_or([0; 4]));
                let same = (x.w, x.h) == (bw, bh);
                if !same {
                    if n + used > POINTS || px.try_reserve_exact(n).is_err() {
                        return None;
                    }
                    px.resize(n, 0);
                    area = [0, 0, bw, bh];
                }
                if let (true, Some(Ob::Surface(x))) = (same, self.ob.get_mut(&f)) {
                    px = core::mem::take(&mut x.px);
                }
                if let Some(Ob::Buffer(b)) = self.ob.get(&b) {
                    b.read(s, w, &mut px, area);
                }
                let x = self.sf(f)?;
                (x.px, x.w, x.h) = (px, bw, bh);
                self.ev(b, 0, &[]);
            }
            None => {}
        }
        let x = self.sf(f)?;
        if matches!(x.role, Role::Top | Role::Popup) && !x.told {
            x.told = true;
            self.configure(f);
            return Some(());
        }
        self.paint(s, f);
        Some(())
    }

    /// Ridisegna la finestra di cui fa parte `f`, aprendola se è la prima volta.
    fn paint(&mut self, s: &mut Session, mut f: u32) {
        for _ in 0..16 {
            match self.sf(f) {
                Some(x) if x.role == Role::Sub => f = x.parent,
                _ => break,
            }
        }
        let sc = &mut s.screen;
        let Some(Ob::Surface(x)) = self.ob.get(&f) else { return };
        if !matches!(x.role, Role::Top | Role::Popup) || x.px.is_empty() || x.xdg == 0 && x.x11 == 0 {
            return;
        }
        let [gx, gy, gw, gh] = x.geo.unwrap_or([0, 0, x.w, x.h]);
        let up = match self.ob.get(&x.parent) { Some(Ob::Surface(p)) => p.win, _ => 0 };
        let from = sc.get(up).map_or([0; 2], |w| [w.x, w.y]);
        let popup = x.role == Role::Popup;
        let win = if x.win != 0 {
            x.win
        } else {
            if sc.full() || popup && up == 0 {
                return;
            }
            let menu = if popup { Vec::new() } else { self.menu.clone() };
            s.way.last += 1;
            sc.windows.push(Window { id: s.way.last, pid: self.pid, popup, title: x.title.clone(), cursor: x.cursor, menu, ..Default::default() });
            s.way.last
        };
        let room = sc.room(win);
        let Some(o) = sc.get(win) else { return };
        let (gw, gh) = (gw.clamp(1, 1 << 14), gh.clamp(1, 1 << 14));
        if (o.w, o.h) != (gw, gh) && !o.resize(gw, gh, room) {
            return;
        }
        o.px.fill(PAPER);
        self.pile(o, f, -gx, -gy, 0);
        o.owner = up;
        if popup {
            (o.x, o.y) = (from[0].saturating_add(x.at[0]), from[1].saturating_add(x.at[1]));
        }
        o.full = x.full.is_some() || x.x11 != 0 && s.xwm.full(x.x11);
        o.least = (x.limits[0].clamp(0, 1 << 14), x.limits[1].clamp(0, 1 << 14));
        o.sizable = !popup && !(x.limits[0] > 0 && x.limits[..2] == x.limits[2..]);
        o.shown = o.shown.wrapping_add(1).max(1);
        let Some(x) = self.sf(f) else { return };
        if !popup {
            x.size = [gw, gh];
        }
        if core::mem::replace(&mut x.win, win) != win {
            self.lock(sc, f);
            self.refocus();
            // Un menu aperto prima che la sua finestra si vedesse: adesso c'è dove metterlo.
            for p in self.every(|o| matches!(o, Ob::Surface(y) if y.role == Role::Popup && y.parent == f && y.win == 0)) {
                self.paint(s, p);
            }
        }
    }

    /// Una superficie e i suoi pezzi, dal basso.
    fn pile(&self, o: &mut Window, f: u32, dx: i32, dy: i32, deep: u8) {
        let Some(Ob::Surface(x)) = self.ob.get(&f) else { return };
        let sola = [f];
        for &k in if x.pile.is_empty() || deep > 8 { &sola[..] } else { &x.pile } {
            if k != f {
                if let Some(Ob::Surface(y)) = self.ob.get(&k) {
                    self.pile(o, k, dx.saturating_add(y.at[0]), dy.saturating_add(y.at[1]), deep + 1);
                }
                continue;
            }
            // Le righe e le colonne che cadono nella finestra.
            let cut = |d: i32, n: i32, m: i32| (d.saturating_neg().clamp(0, n), (m.saturating_sub(d)).clamp(0, n));
            let ((x0, x1), (y0, y1)) = (cut(dx, x.w, o.w), cut(dy, x.h, o.h));
            for y in if x0 < x1 { y0..y1 } else { 0..0 } {
                let (a, b) = ((y * x.w) as usize, ((y + dy) * o.w + dx) as i64);
                let to = (b + x0 as i64) as usize;
                let (Some(from), Some(to)) = (x.px.get(a + x0 as usize..a + x1 as usize), o.px.get_mut(to..to + (x1 - x0) as usize)) else { return };
                to.iter_mut().zip(from).for_each(|(d, &s)| over(d, s));
            }
        }
    }

    // ---- Dalla scrivania al programma ----

    fn events(&mut self, sc: &mut Screen, bus: &mut dbus::Bus, xwm: &mut xwm::Wm, ms: u32) {
        // Una misura alla volta: la prossima parte quando il programma ha disegnato quella di prima.
        let busy: Vec<u32> = self.ob.values().filter_map(|o| match o { Ob::Surface(x) if x.win != 0 && x.done != x.asked => Some(x.win), _ => None }).collect();
        for (win, e) in sc.drain(self.pid, |id| busy.contains(&id)) {
            let Some(f) = self.of(win) else { continue };
            let x11 = self.sf(f).map_or(0, |x| x.x11);
            match e {
                Event::Size { w, h } if x11 != 0 => xwm.resize(x11, w, h),
                Event::Place { x, y } if x11 != 0 => xwm.moved(x11, x, y),
                Event::Close if x11 != 0 => xwm.close(x11),
                Event::Move { x: -1, y: -1 } => self.leave(),
                Event::Move { x, y } => self.point(f, x, y, ms),
                Event::Push { x, y } => {
                    let us = ms as u64 * 1000;
                    for k in self.every(|o| matches!(o, Ob::Push)) {
                        self.ev(k, 0, &[(us >> 32) as u32, us as u32, fixed(x), fixed(y), fixed(x), fixed(y)]);
                    }
                    self.pointers(5, &[]);
                }
                Event::Button { x, y, which, down } => {
                    if !self.locked(f) {
                        self.point(f, x, y, ms);
                    }
                    let n = self.tick();
                    self.pointers(3, &[n, ms, 0x110 + which as u32, down as u32]);
                    self.pointers(5, &[]);
                }
                Event::Wheel { x, y, by, side } => {
                    self.point(f, x, y, ms);
                    self.pointers(6, &[0]);
                    self.pointers(8, &[side as u32, (-by / 120) as u32]);
                    self.pointers(4, &[ms, side as u32, fixed(-by) / 8]);
                    self.pointers(5, &[]);
                }
                Event::Key { code, char, down, mods } => self.key(code, char, down, mods, ms),
                Event::Size { w, h } => {
                    if let Some(x) = self.sf(f) {
                        x.size = [w, h];
                    }
                    self.configure(f);
                }
                Event::Place { x, y } => self.sf(f).into_iter().for_each(|s| s.place = Some([x, y])),
                Event::Close => {
                    let (role, top) = self.sf(f).map_or((Role::None, 0), |x| (x.role, x.top));
                    if role == Role::Top {
                        self.ev(top, 1, &[]);
                    }
                }
                Event::Focus(on) => {
                    let old = self.front;
                    self.front = if on { f } else if old == f { 0 } else { old };
                    for g in [old, self.front] {
                        if g != 0 && old != self.front {
                            self.configure(g);
                        }
                    }
                    if self.front == 0 {
                        // La persona è andata altrove: i menu si chiudono.
                        for p in self.every(|o| matches!(o, Ob::Surface(x) if x.role == Role::Popup && x.grab && x.win != 0)).into_iter().rev() {
                            let top = self.sf(p).map_or(0, |x| x.top);
                            self.ev(top, 1, &[]);
                        }
                    }
                    self.refocus();
                    if x11 != 0 {
                        xwm.focus(if on { x11 } else { 0 });
                    }
                }
                Event::Picked { n, kind } => bus.picked(win, n, kind, &sc.picked),
                Event::Menu(screen::MENU_NONE) | Event::Drop { .. } => {}
                Event::Menu(n) => for k in self.every(|o| matches!(o, Ob::Menus)) {
                    self.ev(k, (n != 0) as u32, &[n as u32][..(n != 0) as usize]);
                },
            }
        }
    }

    fn pointers(&self, op: u32, v: &[u32]) {
        for (&k, o) in &self.ob {
            if matches!(o, Ob::Pointer(n) if op < 5 || *n > 4) {
                self.ev(k, op, v);
            }
        }
    }

    /// Il puntatore è in (x, y) della finestra di `f`.
    fn point(&mut self, f: u32, x: i32, y: i32, ms: u32) {
        let Some(s) = self.sf(f) else { return };
        let g = s.geo.map_or([0; 2], |g| [g[0], g[1]]);
        let at = [fixed(x.saturating_add(g[0])), fixed(y.saturating_add(g[1]))];
        if self.over != f {
            self.leave();
            self.over = f;
            let n = self.tick();
            self.pointers(0, &[n, f, at[0], at[1]]);
        } else {
            self.pointers(2, &[ms, at[0], at[1]]);
        }
        self.pointers(5, &[]);
    }

    /// Un programma ha fermato il puntatore su `f`?
    fn locked(&self, f: u32) -> bool {
        self.ob.values().any(|o| matches!(o, Ob::Lock(g) if *g == f))
    }

    fn lock(&mut self, sc: &mut Screen, f: u32) {
        let on = self.locked(f);
        let win = self.sf(f).map_or(0, |x| x.win);
        sc.get(win).into_iter().for_each(|w| w.lock = on);
    }

    fn leave(&mut self) {
        let f = core::mem::take(&mut self.over);
        if self.ob.contains_key(&f) {
            let n = self.tick();
            self.pointers(1, &[n, f]);
            self.pointers(5, &[]);
        }
    }

    fn keyboards(&self, m: impl Fn(u32) -> Msg) {
        self.every(|o| matches!(o, Ob::Keyboard)).into_iter().for_each(|k| self.send(m(k)));
    }

    /// La tastiera va all'ultimo menu che la vuole, se no alla finestra davanti.
    fn refocus(&mut self) {
        let menu = self.ob.iter().filter_map(|(&k, o)| match o { Ob::Surface(x) if x.role == Role::Popup && x.grab && x.win != 0 => Some((x.win, k)), _ => None }).max();
        let to = if self.front == 0 { 0 } else { menu.map_or(self.front, |m| m.1) };
        let old = core::mem::replace(&mut self.focus, to);
        if old == to {
            return;
        }
        if to == 0 {
            self.down.clear();
        }
        let n = self.tick();
        if self.ob.contains_key(&old) {
            self.keyboards(|k| Msg::new(k, 2).u(n).u(old));
        }
        if to != 0 {
            self.keyboards(|k| Msg::new(k, 1).u(n).u(to).b(&[]));
            self.modify(n, 0);
        }
    }

    fn modify(&mut self, n: u32, mods: u32) {
        self.mods = mods;
        self.keyboards(|k| [n, mods, 0, 0, 0].iter().fold(Msg::new(k, 4), |a, &x| a.u(x)));
    }

    fn key(&mut self, code: u8, char: u32, down: bool, mods: u8, ms: u32) {
        if self.focus == 0 {
            return;
        }
        self.holds |= matches!(code, 16 | 17);
        let k = if down {
            let Some((k, m)) = key(code, char, mods) else { return };
            if self.mods != m {
                let n = self.tick();
                self.modify(n, m);
            }
            // Un tasto tenuto lo ripete il programma da sé.
            if self.down.contains(&(code, k)) {
                return;
            }
            self.down.push((code, k));
            k
        } else {
            let Some(i) = self.down.iter().position(|d| d.0 == code) else { return };
            self.down.remove(i).1
        };
        let n = self.tick();
        self.keyboards(|o| [n, ms, k, down as u32].iter().fold(Msg::new(o, 3), |a, &x| a.u(x)));
        // Se di Ctrl che torna su la scrivania non dice niente, un clic, dopo, sarebbe ancora con Ctrl.
        let m = if self.holds { (mods & 1) as u32 * SHIFT | (mods >> 1 & 1) as u32 * CTRL | (mods >> 2 & 1) as u32 * ALT } else { 0 };
        if !down && self.mods != m {
            self.modify(n, m);
        }
    }
}

impl Buffer {
    /// Copia in `px` (largo `self.w`) il riquadro `[l, t, r, b]`, dalla memoria in cui il programma sta disegnando.
    fn read(&self, s: &Session, w: &World, px: &mut [u32], [l, t, r, b]: [i32; 4]) {
        let Obj::File(f) = self.file.borrow().obj else { return };
        let (l, r) = (l.clamp(0, self.w), r.clamp(0, self.w));
        let mut row = alloc::vec![0; (r - l).max(0) as usize * 4];
        for y in t.clamp(0, self.h)..b.clamp(0, self.h) {
            let (at, n) = (self.at + y as u64 * self.stride + l as u64 * 4, row.len() as u64);
            let k = s.read_file(w, f, at, &mut row);
            row[k.min(n as usize)..].fill(0);
            let Some(to) = px.get_mut((y * self.w + l) as usize..(y * self.w + r.max(l)) as usize) else { return };
            for (d, c) in to.iter_mut().zip(row.chunks_exact(4)) {
                *d = u32::from_le_bytes([c[0], c[1], c[2], c[3]]) | if self.alpha { 0 } else { 0xFF00_0000 };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tastiera() {
        assert!(keys().all(|k| k.1.len() == 4), "{:?}", keys().find(|k| k.1.len() != 4));
        assert_eq!(keys().filter(|k| NAMED.iter().any(|n| n.0 == k.0)).count(), 0);
        assert_eq!(key(65, 'a' as u32, 0), Some((30, 0)));
        assert_eq!(key(65, 'A' as u32, 1), Some((30, SHIFT)));
        assert_eq!(key(0xC0, '@' as u32, 0), Some((16, ALTGR)));
        assert_eq!(key(0xBF, 'ù' as u32, 0), Some((43, 0)));
        assert_eq!(key(67, 3, 2), Some((46, CTRL)));
        assert_eq!(key(0xBB, 0, 3), Some((27, SHIFT | CTRL)));
        assert_eq!(key(0x25, 0, 3), Some((105, SHIFT | CTRL)));
        assert_eq!(key(0, '漢' as u32, 0), None);
    }

    #[test]
    fn menu() {
        let p = Placer { size: [100, 60], rect: [10, 20, 30, 10], anchor: 6, gravity: 8, by: [1, 2], fit: 0 };
        assert_eq!(p.at(1), [11, 32]);
        assert_eq!(Placer { anchor: 8, gravity: 6, ..p }.at(1), [-59, 32]);
        assert_eq!(Placer { anchor: 0, gravity: 0, ..p }.at(1), [-24, -3]);
        // In fondo a destra: si gira in su e scivola a sinistra; se nessuno dei due è permesso, resta dov'è.
        let q = Placer { fit: 1 | 8, ..p };
        assert_eq!(q.fit([0, 0], (800, 600)), [11, 32]);
        assert_eq!(q.fit([700, 540], (800, 600)), [0, -38]);
        assert_eq!(p.fit([700, 540], (800, 600)), [11, 32]);
    }
}
