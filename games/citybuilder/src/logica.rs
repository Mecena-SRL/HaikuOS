//! Logica di gioco pura (no_std, senza allocazione). Inclusa anche dal sistema operativo
//! (`gui`, via `#[path]`), come gli scacchi: niente rendering né I/O qui dentro.

/// Caselle massime della mappa: array a dimensione fissa, niente allocazione (come il resto del sistema).
pub const MAX_TILES: usize = 512;
/// Cantieri contemporanei massimi (ne bastano pochi: si costruisce una cosa per turno).
pub const MAX_SITES: usize = 16;

/// Cittadini necessari per vincere.
pub const WIN_POP: u32 = 50;
/// Conoscenza per la ricerca dell'irrigazione.
pub const IRRIGATION_COST: i32 = 20;
/// Cibo massimo in magazzino: oltre, la produzione si perde.
const FOOD_CAP: i32 = 200;
/// Turni massimi: allo scadere vince chi ha più cittadini, parità = patta.
pub const MAX_TURNS: u32 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    Grass,
    Forest,
    Mountain,
    Water,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Building {
    House,
    Farm,
    Lumber,
    Quarry,
    Market,
    Library,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stock {
    pub food: i32,
    pub wood: i32,
    pub stone: i32,
    pub gold: i32,
}

impl Stock {
    pub const fn new(food: i32, wood: i32, stone: i32, gold: i32) -> Self {
        Stock {
            food,
            wood,
            stone,
            gold,
        }
    }

    fn covers(&self, c: &Stock) -> bool {
        self.food >= c.food && self.wood >= c.wood && self.stone >= c.stone && self.gold >= c.gold
    }

    /// Paga `c` solo se le risorse bastano e il costo non è negativo: mai uno stato parziale.
    pub fn pay(&mut self, c: &Stock) -> bool {
        if c.food < 0 || c.wood < 0 || c.stone < 0 || c.gold < 0 || !self.covers(c) {
            return false;
        }
        self.food -= c.food;
        self.wood -= c.wood;
        self.stone -= c.stone;
        self.gold -= c.gold;
        true
    }
}

impl Building {
    pub fn cost(self) -> Stock {
        match self {
            Building::House => Stock::new(0, 10, 0, 0),
            Building::Farm | Building::Lumber => Stock::new(0, 5, 0, 0),
            Building::Quarry => Stock::new(0, 8, 0, 0),
            Building::Market => Stock::new(0, 15, 5, 0),
            Building::Library => Stock::new(0, 10, 10, 5),
        }
    }

    /// Terreno obbligatorio; `None` vuol dire qualsiasi terreno non acquatico.
    pub fn terrain(self) -> Option<Terrain> {
        match self {
            Building::House | Building::Farm => Some(Terrain::Grass),
            Building::Lumber => Some(Terrain::Forest),
            Building::Quarry => Some(Terrain::Mountain),
            Building::Market | Building::Library => None,
        }
    }

    /// Cittadini che l'edificio ospita.
    fn housing(self) -> u32 {
        match self {
            Building::House => 5,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Map {
    pub w: usize,
    pub h: usize,
    terrain: [Terrain; MAX_TILES],
    /// Vene di pietra: due coppie di montagne speculari (centro della mappa), scelte dal seme.
    /// Una cava su vena dà una pietra in più. Stessa mappa per entrambi gli imperi.
    veins: [bool; MAX_TILES],
}

impl Map {
    /// Generatore deterministico: stesso (w, h, seme), stessa mappa. Il seme passa da splitmix64,
    /// così seed adiacenti danno mappe diverse; poi xorshift64 per i terreni.
    pub fn generate(w: usize, h: usize, seed: u64) -> Self {
        let mut s = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        s = (s ^ (s >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        s = (s ^ (s >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        s ^= s >> 31;
        s |= 1;
        assert!(w * h <= MAX_TILES, "mappa troppo grande");
        let mut terrain = [Terrain::Grass; MAX_TILES];
        for t in terrain.iter_mut().take(w * h) {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            *t = match s % 10 {
                0..=3 => Terrain::Grass,
                4..=5 => Terrain::Forest,
                6..=7 => Terrain::Mountain,
                _ => Terrain::Water,
            };
        }
        // Vene: si prende una montagna e la sua speculare (rispetto al centro); entrambe devono
        // essere montagne. Quattro caselle in totale, due coppie.
        let mut veins = [false; MAX_TILES];
        let mut count = 0;
        for _ in 0..4000 {
            if count >= 4 || w * h == 0 {
                break;
            }
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let i = (s % (w * h) as u64) as usize;
            let (x, y) = (i % w, i / w);
            let m = (h - 1 - y) * w + (w - 1 - x);
            if i != m
                && terrain[i] == Terrain::Mountain
                && terrain[m] == Terrain::Mountain
                && !veins[i]
                && !veins[m]
            {
                veins[i] = true;
                veins[m] = true;
                count += 2;
            }
        }
        Map {
            w,
            h,
            terrain,
            veins,
        }
    }

    /// Vera se la casella ha una vena di pietra.
    pub fn vein(&self, i: usize) -> bool {
        self.veins.get(i).copied().unwrap_or(false)
    }

    pub fn idx(&self, x: usize, y: usize) -> usize {
        y * self.w + x
    }

    pub fn terrain(&self, i: usize) -> Option<Terrain> {
        if i < self.w * self.h { self.terrain.get(i).copied() } else { None }
    }

    /// Rende erbosa un'area 3x3 attorno a (x, y): punto di partenza sicuro.
    /// Toglie l'acqua entro distanza `r` (Manhattan) da (x, y): partenza sempre giocabile.
    fn keep_dry_around(&mut self, x: usize, y: usize, r: usize) {
        for yy in 0..self.h {
            for xx in 0..self.w {
                if x.abs_diff(xx) + y.abs_diff(yy) <= r {
                    let i = self.idx(xx, yy);
                    if self.terrain[i] == Terrain::Water {
                        self.terrain[i] = Terrain::Grass;
                    }
                }
            }
        }
    }

    fn clear_area(&mut self, x: usize, y: usize) {
        for yy in y.saturating_sub(1)..=(y + 1).min(self.h - 1) {
            for xx in x.saturating_sub(1)..=(x + 1).min(self.w - 1) {
                let i = self.idx(xx, yy);
                self.terrain[i] = Terrain::Grass;
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum BuildError {
    OutOfBounds,
    TurnLimit,
    Occupied,
    Unbuildable,
    WrongTerrain,
    NoResources,
    NothingToDemolish,
    Housing,
}

impl core::fmt::Display for BuildError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            BuildError::OutOfBounds => write!(f, "fuori dalla mappa"),
            BuildError::TurnLimit => write!(f, "un'azione per turno: passa il turno con t"),
            BuildError::Occupied => write!(f, "casella già occupata"),
            BuildError::Unbuildable => write!(f, "l'acqua non si costruisce"),
            BuildError::WrongTerrain => write!(f, "terreno sbagliato per questo edificio"),
            BuildError::NoResources => write!(f, "risorse insufficienti"),
            BuildError::NothingToDemolish => write!(f, "niente da demolire"),
            BuildError::Housing => write!(f, "qui vivono cittadini: non si demolisce"),
        }
    }
}

/// Ordinamento stabile per piccoli array, senza allocazione (scambia solo se strettamente maggiore).
fn ordina_stabile<T, K: Ord>(v: &mut [T], chiave: impl Fn(&T) -> K) {
    for i in 1..v.len() {
        let mut j = i;
        while j > 0 && chiave(&v[j - 1]) > chiave(&v[j]) {
            v.swap(j - 1, j);
            j -= 1;
        }
    }
}

/// Cantieri a capienza fissa: (casella, edificio, turni che mancano).
#[derive(Clone, Copy, Debug)]
pub struct Sites {
    items: [(usize, Building, u8); MAX_SITES],
    len: usize,
}

impl Sites {
    pub const fn new() -> Self {
        Sites { items: [(0, Building::House, 0); MAX_SITES], len: 0 }
    }
    pub fn iter(&self) -> core::slice::Iter<'_, (usize, Building, u8)> {
        self.items[..self.len].iter()
    }
    /// Aggiunge un cantiere; oltre la capienza è ignorato (non succede: un cantiere per turno).
    pub fn push(&mut self, s: (usize, Building, u8)) {
        if self.len < MAX_SITES {
            self.items[self.len] = s;
            self.len += 1;
        }
    }
    pub fn retain_mut<F: FnMut(&mut (usize, Building, u8)) -> bool>(&mut self, mut f: F) {
        let mut k = 0;
        for j in 0..self.len {
            let mut s = self.items[j];
            if f(&mut s) {
                self.items[k] = s;
                k += 1;
            }
        }
        self.len = k;
    }
}

/// Testo breve a lunghezza fissa (messaggi del gioco, senza allocazione).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Testo {
    buf: [u8; 96],
    len: usize,
}

impl Testo {
    pub const fn new() -> Self {
        Testo { buf: [0; 96], len: 0 }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl core::fmt::Write for Testo {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        if self.len + b.len() > self.buf.len() {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..self.len + b.len()].copy_from_slice(b);
        self.len += b.len();
        Ok(())
    }
}

/// Un impero: risorse, popolazione e le sue costruzioni sulla mappa condivisa.
#[derive(Clone, Debug)]
pub struct Empire {
    pub stock: Stock,
    pub knowledge: i32,
    pub citizens: u32,
    pub irrigation: bool,
    /// Costruzione o demolizione già fatta in questo turno: al massimo una per impero.
    built_this_turn: bool,
    /// Traguardi già premiati (bit 0: 10 cittadini, bit 1: 25, bit 2: 40).
    milestones: u8,
    /// Il turno scorso il cibo è finito: alla prossima carestia si perde un cittadino.
    famine: bool,
    grid: [Option<Building>; MAX_TILES],
    /// Caselle usate (w * h) della griglia.
    n: usize,
    /// Cantieri: (casella, edificio, turni che mancano). Completano dopo due fine turno.
    sites: Sites,
    /// Vene di pietra della mappa (copia): una cava su vena dà una pietra in più.
    veins: [bool; MAX_TILES],
    /// Larghezza della mappa, per le distanze tra caselle.
    width: usize,
}

impl Empire {
    pub fn new(map: &Map, stock: Stock) -> Self {
        Empire {
            stock,
            knowledge: 0,
            citizens: 2,
            irrigation: false,
            built_this_turn: false,
            milestones: 0,
            famine: false,
            grid: [None; MAX_TILES],
            n: map.w * map.h,
            sites: Sites::new(),
            veins: map.veins,
            width: map.w,
        }
    }

    /// Quartiere di mercato: una casa entro due caselle da un mercato dà +1 crescita.
    fn quartiere_attivo(&self) -> bool {
        let w = self.width.max(1);
        let at = |i: usize| (i % w, i / w);
        self.cells().iter().enumerate().any(|(i, b)| {
            *b == Some(Building::House)
                && self.cells().iter().enumerate().any(|(j, c)| {
                    if *c != Some(Building::Market) {
                        return false;
                    }
                    let ((xi, yi), (xj, yj)) = (at(i), at(j));
                    xi.abs_diff(xj) + yi.abs_diff(yj) <= 2
                })
        })
    }

    /// Edificio completo in `i` (i cantieri non contano).
    /// Le caselle usate della griglia.
    fn cells(&self) -> &[Option<Building>] {
        &self.grid[..self.n]
    }

    pub fn building_at(&self, i: usize) -> Option<Building> {
        self.cells().get(i).copied().flatten()
    }

    /// Cantiere in `i`, se c'è.
    pub fn site_at(&self, i: usize) -> Option<Building> {
        self.sites.iter().find(|s| s.0 == i).map(|s| s.1)
    }

    /// Edifici completi e in cantiere di quel tipo.
    pub fn count(&self, b: Building) -> usize {
        self.cells().iter().flatten().filter(|&&x| x == b).count()
            + self.sites.iter().filter(|s| s.1 == b).count()
    }

    pub fn capacity(&self) -> u32 {
        self.cells().iter().flatten().map(|b| b.housing()).sum()
    }

    /// Saldo di cibo del prossimo turno (produzione meno consumo), con la stessa
    /// assegnazione dei lavoratori di `tick`.
    pub fn food_balance(&self) -> i32 {
        let mut workers = self.citizens;
        let mut produce = 0;
        for b in self.cells().iter().flatten() {
            let full = match b {
                Building::Farm | Building::Lumber | Building::Quarry => {
                    if workers > 0 {
                        workers -= 1;
                        true
                    } else {
                        false
                    }
                }
                _ => true,
            };
            if *b == Building::Farm {
                let n = if self.irrigation { 6 } else { 4 };
                produce += if full { n } else { n / 2 };
            }
        }
        produce - (self.citizens as i32 + 1) / 2
    }

    /// Prezzo attuale: ogni due edifici dello stesso tipo, il successivo costa un legno in più.
    pub fn price(&self, b: Building) -> Stock {
        let mut c = b.cost();
        let copies = self.count(b) as i32;
        c.wood += copies / 2;
        c
    }

    /// Avvia un cantiere in `i` (ordine dei controlli: mappa, turno, casella, acqua, terreno, risorse).
    pub fn build(&mut self, map: &Map, i: usize, b: Building) -> Result<(), BuildError> {
        let t = map.terrain(i).ok_or(BuildError::OutOfBounds)?;
        if i >= self.n {
            return Err(BuildError::OutOfBounds);
        }
        if self.built_this_turn {
            return Err(BuildError::TurnLimit);
        }
        if self.grid[i].is_some() || self.site_at(i).is_some() {
            return Err(BuildError::Occupied);
        }
        if t == Terrain::Water {
            return Err(BuildError::Unbuildable);
        }
        if b.terrain().is_some_and(|need| need != t) {
            return Err(BuildError::WrongTerrain);
        }
        if !self.stock.pay(&self.price(b)) {
            return Err(BuildError::NoResources);
        }
        self.sites.push((i, b, 2));
        self.built_this_turn = true;
        Ok(())
    }

    /// Cosa manca per pagare `b`, in parole (per il messaggio al giocatore).
    pub fn missing(&self, b: Building) -> Testo {
        use core::fmt::Write;
        let c = self.price(b);
        let mut t = Testo::new();
        let mut any = false;
        for (name, need, have) in [
            ("cibo", c.food, self.stock.food),
            ("legno", c.wood, self.stock.wood),
            ("pietra", c.stone, self.stock.stone),
            ("oro", c.gold, self.stock.gold),
        ] {
            if need > have {
                let sep = if any { ", " } else { "mancano " };
                let _ = write!(t, "{}{} {}", sep, need - have, name);
                any = true;
            }
        }
        if !any {
            let _ = t.write_str("nessuna mancanza");
        }
        t
    }

    /// Scambio: 5 oro diventano 6 cibo. Non consuma il turno di costruzione.
    pub fn trade_gold(&mut self) -> Result<(), BuildError> {
        if self.stock.gold < 5 {
            return Err(BuildError::NoResources);
        }
        self.stock.gold -= 5;
        self.stock.food = (self.stock.food + 6).min(FOOD_CAP);
        Ok(())
    }

    /// Demolisce l'edificio completo in `i`: rimborso di metà del legno base, e la capienza si adegua.
    pub fn demolish(&mut self, i: usize) -> Result<(), BuildError> {
        if i >= self.n {
            return Err(BuildError::OutOfBounds);
        }
        if self.built_this_turn {
            return Err(BuildError::TurnLimit);
        }
        let b = self.grid[i].ok_or(BuildError::NothingToDemolish)?;
        let left = self.capacity() - b.housing();
        if self.citizens > left {
            return Err(BuildError::Housing);
        }
        self.grid[i] = None;
        self.stock.wood += b.cost().wood / 2;
        self.built_this_turn = true;
        Ok(())
    }

    /// Ricerca: 20 di conoscenza sbloccano l'irrigazione (+2 cibo per fattoria).
    pub fn research_irrigation(&mut self) -> bool {
        if self.irrigation || self.knowledge < IRRIGATION_COST {
            return false;
        }
        self.knowledge -= IRRIGATION_COST;
        self.irrigation = true;
        true
    }

    /// Un turno di produzione, consumo e crescita.
    fn tick(&mut self) {
        let grid = &mut self.grid;
        self.sites.retain_mut(|(i, b, left)| {
            *left -= 1;
            if *left == 0 {
                grid[*i] = Some(*b);
                false
            } else {
                true
            }
        });
        // Lavoro nei campi: fattorie, legnaie e cave rendono a pieno solo con un cittadino;
        // gli altri a metà. I cittadini si assegnano da soli, nell'ordine della griglia.
        let mut workers = self.citizens;
        for i in 0..self.n {
            let Some(b) = self.grid[i] else { continue };
            let full = match b {
                Building::Farm | Building::Lumber | Building::Quarry => {
                    if workers > 0 {
                        workers -= 1;
                        true
                    } else {
                        false
                    }
                }
                _ => true,
            };
            let part = |n: i32| if full { n } else { n / 2 };
            match b {
                Building::Farm => {
                    let yield_ = part(if self.irrigation { 6 } else { 4 });
                    self.stock.food = (self.stock.food + yield_).min(FOOD_CAP);
                }
                Building::Lumber => self.stock.wood += part(3),
                Building::Quarry => {
                    let vena = if self.veins.get(i).copied().unwrap_or(false) { 1 } else { 0 };
                    self.stock.stone += part(2) + if full { vena } else { 0 };
                }
                Building::Market => self.stock.gold += 3,
                Building::Library => self.knowledge += 2,
                Building::House => {}
            }
        }
        // Ogni due cittadini consumano una unità di cibo per turno.
        self.stock.food -= (self.citizens as i32 + 1) / 2;
        if self.stock.food < 0 {
            // Carestia: il primo turno è di grazia, dal secondo si perde un cittadino.
            self.stock.food = 0;
            if self.famine {
                self.citizens = self.citizens.saturating_sub(1);
            }
            self.famine = true;
        } else {
            self.famine = false;
            if self.citizens < self.capacity() && self.stock.food >= 2 {
                // +1 a turno, +1 ogni tre fattorie, massimo +3; mai oltre la capienza.
                // Solo fattorie completate: i cantieri non producono crescita.
                let farms = self.cells().iter()
                    .flatten()
                    .filter(|&&b| b == Building::Farm)
                    .count();
                let quartiere = u32::from(self.quartiere_attivo());
                let growth = (1 + farms as u32 / 3).min(3) + quartiere;
                self.citizens = (self.citizens + growth).min(self.capacity());
            }
        }
        // Sussidio anti-stallo: senza legnaia, con legno sotto il costo della prossima casa
        // (o sotto il minimo), +2 legno. Vale per entrambi gli imperi.
        let soglia = self.price(Building::House).wood.max(5);
        if self.stock.wood < soglia && self.count(Building::Lumber) == 0 {
            self.stock.wood += 2;
        }
        self.check_milestones();
        self.built_this_turn = false;
    }

    /// Traguardi una tantum: 10 cittadini +10 legno, 25 +5 pietra, 40 +5 oro.
    fn check_milestones(&mut self) {
        for (bit, need) in [(1u8, 10u32), (2, 25), (4, 40)] {
            if self.milestones & bit == 0 && self.citizens >= need {
                self.milestones |= bit;
                match bit {
                    1 => self.stock.wood += 10,
                    2 => self.stock.stone += 5,
                    _ => self.stock.gold += 5,
                }
            }
        }
    }

    /// Perché la popolazione non cresce ora (None = cresce).
    /// True se il turno ha già una costruzione o demolizione.
    pub fn action_used(&self) -> bool {
        self.built_this_turn
    }

    pub fn growth_block(&self) -> Option<&'static str> {
        if self.citizens >= self.capacity() {
            Some("nessuna casa libera")
        } else if self.stock.food < 2 {
            Some("cibo sotto 2")
        } else {
            None
        }
    }
}

/// Mescola un seme (splitmix64): stesso input, stesso risultato, niente stato.
fn mix(x: u64) -> u64 {
    let mut s = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    s = (s ^ (s >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    s = (s ^ (s >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    s ^ (s >> 31)
}

/// Evento che colpisce entrambi gli imperi allo stesso modo (equità).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Event {
    Raccolto,
    Siccita,
    Epidemia,
    Festa,
    Tempesta,
}

impl Event {
    /// Ogni 10 turni un evento, scelto dal seme: stessa partita, stessi eventi.
    pub fn of_turn(seed: u64, turn: u32) -> Option<Event> {
        if turn == 0 || turn % 10 != 0 {
            return None;
        }
        Some(match mix(seed ^ turn as u64) % 5 {
            0 => Event::Raccolto,
            1 => Event::Siccita,
            2 => Event::Epidemia,
            3 => Event::Festa,
            _ => Event::Tempesta,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Event::Raccolto => "raccolto abbondante: +12 cibo",
            Event::Siccita => "siccità: -8 cibo",
            Event::Epidemia => "epidemia: -1 cittadino",
            Event::Festa => "festa: +4 oro",
            Event::Tempesta => "tempesta: perdi un terzo del legno",
        }
    }

    fn apply(self, e: &mut Empire) {
        match self {
            Event::Raccolto => e.stock.food = (e.stock.food + 12).min(FOOD_CAP),
            Event::Siccita => e.stock.food = (e.stock.food - 8).max(0),
            Event::Epidemia => {
                if e.citizens > 2 {
                    e.citizens -= 1;
                }
            }
            Event::Festa => e.stock.gold += 4,
            Event::Tempesta => e.stock.wood -= e.stock.wood / 3,
        }
    }
}

/// Personalità dell'IA, scelta dal seme. Cambia solo l'ordine delle costruzioni.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Style {
    Agricola,
    Mercante,
    Costruttore,
}

impl Style {
    pub fn from_seed(seed: u64) -> Self {
        match mix(seed ^ 0xA5A5) % 3 {
            0 => Style::Agricola,
            1 => Style::Mercante,
            _ => Style::Costruttore,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Style::Agricola => "agricola",
            Style::Mercante => "mercante",
            Style::Costruttore => "costruttore",
        }
    }

    fn prefers(self, b: Building) -> bool {
        match self {
            Style::Agricola => b == Building::Farm,
            Style::Mercante => matches!(b, Building::Market | Building::Library),
            Style::Costruttore => {
                matches!(b, Building::House | Building::Lumber | Building::Quarry)
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Status {
    Playing,
    Won,
    Lost,
    Draw,
}

/// Difficoltà: cambia la soglia di vittoria per entrambi (stesse regole per giocatore e IA).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Difficulty {
    Facile,
    Normale,
    Difficile,
}

impl Difficulty {
    pub fn win_pop(self) -> u32 {
        match self {
            Difficulty::Facile => 40,
            Difficulty::Normale => WIN_POP,
            Difficulty::Difficile => 60,
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "facile" => Some(Difficulty::Facile),
            "normale" => Some(Difficulty::Normale),
            "difficile" => Some(Difficulty::Difficile),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Facile => "facile",
            Difficulty::Normale => "normale",
            Difficulty::Difficile => "difficile",
        }
    }
}

/// Profilo di partenza scelto dal seme: stesse risorse iniziali per giocatore e IA.
pub fn start_profile(seed: u64) -> (&'static str, Stock) {
    match mix(seed ^ 0x51) % 3 {
        0 => ("agricolo", Stock::new(40, 20, 10, 0)),
        1 => ("boscaiolo", Stock::new(20, 50, 5, 0)),
        _ => ("minatore", Stock::new(25, 30, 25, 5)),
    }
}

pub struct Game {
    pub map: Map,
    pub player: Empire,
    pub rival: Empire,
    pub turns: u32,
    /// Cursore del giocatore (x, y): dove agisce `b <edificio>`.
    pub cursor: (usize, usize),
    pub seed: u64,
    /// Personalità dell'IA (dal seme).
    pub rival_style: Style,
    /// Evento dell'ultimo turno, se ce n'è stato uno.
    pub event: Option<Event>,
    /// Cittadini per vincere (dalla difficoltà).
    pub win_pop: u32,
    /// Nome del profilo di partenza (dal seme).
    pub profile: &'static str,
}

impl Game {
    /// Due imperi su una mappa generata: il giocatore a ovest, l'IA a est.
    pub fn new(w: usize, h: usize, seed: u64) -> Self {
        Self::with_difficulty(w, h, seed, Difficulty::Normale)
    }

    pub fn with_difficulty(w: usize, h: usize, seed: u64, diff: Difficulty) -> Self {
        assert!(w >= 8 && h >= 4, "mappa troppo piccola");
        let mut map = Map::generate(w, h, seed);
        let (px, py) = (w / 4, h / 2);
        let (rx, ry) = (3 * w / 4, h / 2);
        map.clear_area(px, py);
        map.clear_area(rx, ry);
        map.keep_dry_around(px, py, 2);
        map.keep_dry_around(rx, ry, 2);
        let (profile, stock) = start_profile(seed);
        let mut player = Empire::new(&map, stock);
        let mut rival = Empire::new(&map, stock);
        // Ogni impero parte con una casa gratuita.
        player.grid[map.idx(px, py)] = Some(Building::House);
        rival.grid[map.idx(rx, ry)] = Some(Building::House);
        Game {
            map,
            player,
            rival,
            turns: 0,
            cursor: (px, py),
            seed,
            rival_style: Style::from_seed(seed),
            event: None,
            win_pop: diff.win_pop(),
            profile,
        }
    }

    /// Ultimi 10 turni prima del tetto: stessa informazione per giocatore e IA.
    pub fn endgame(&self) -> bool {
        self.turns + 10 >= MAX_TURNS
    }

    /// Prossimo evento: turni che mancano e tipo (sempre un multiplo di 10).
    pub fn next_event(&self) -> Option<(u32, Event)> {
        let t = (self.turns / 10 + 1) * 10;
        Event::of_turn(self.seed, t).map(|e| (t - self.turns, e))
    }

    /// Demolisce l'edificio sotto il cursore del giocatore.
    pub fn demolish_cursor(&mut self) -> Result<(), BuildError> {
        let (x, y) = self.cursor;
        let i = self.map.idx(x, y);
        self.player.demolish(i)
    }

    /// Sposta il cursore di un passo, senza uscire dalla mappa.
    pub fn move_cursor(&mut self, dx: i32, dy: i32) {
        let (x, y) = self.cursor;
        let nx = (x as i32 + dx).clamp(0, self.map.w as i32 - 1) as usize;
        let ny = (y as i32 + dy).clamp(0, self.map.h as i32 - 1) as usize;
        self.cursor = (nx, ny);
    }

    /// Fine turno: entrambi producono, poi l'IA costruisce.
    pub fn end_turn(&mut self) {
        if self.status() != Status::Playing {
            return;
        }
        self.player.tick();
        self.rival.tick();
        // Rimonta: chi è indietro di 5 cittadini riceve +2 cibo. Vale per entrambi.
        if self.player.citizens + 5 <= self.rival.citizens {
            self.player.stock.food = (self.player.stock.food + 2).min(FOOD_CAP);
        }
        if self.rival.citizens + 5 <= self.player.citizens {
            self.rival.stock.food = (self.rival.stock.food + 2).min(FOOD_CAP);
        }
        self.turns += 1;
        self.event = Event::of_turn(self.seed, self.turns);
        if let Some(ev) = self.event {
            ev.apply(&mut self.player);
            ev.apply(&mut self.rival);
        }
        let endgame = self.endgame();
        ai_turn(&mut self.rival, &self.map, self.rival_style, endgame);
    }

    /// Vince chi arriva a `WIN_POP`; se entrambi ci arrivano nello stesso turno è patta.
    /// Perde chi si estingue o lascia che l'IA arrivi prima.
    pub fn status(&self) -> Status {
        let soglia = self.win_pop;
        match (
            self.player.citizens >= soglia,
            self.rival.citizens >= soglia,
        ) {
            (true, true) => return Status::Draw,
            (true, false) => return Status::Won,
            (false, true) => return Status::Lost,
            _ => {}
        }
        if self.player.citizens == 0 {
            return Status::Lost;
        }
        if self.turns >= MAX_TURNS {
            return match self.player.citizens.cmp(&self.rival.citizens) {
                core::cmp::Ordering::Greater => Status::Won,
                core::cmp::Ordering::Less => Status::Lost,
                core::cmp::Ordering::Equal => Status::Draw,
            };
        }
        Status::Playing
    }
}

/// IA semplice e deterministica: al massimo una costruzione per turno, nell'ordine di bisogno,
/// sempre nella casella libera più vicina alla propria capitale (regole uguali al giocatore).
fn ai_turn(e: &mut Empire, map: &Map, style: Style, endgame: bool) {
    // La ricerca non consuma il turno di costruzione (come per il giocatore).
    e.research_irrigation();
    // Cibo quasi finito: scambia oro (come il giocatore con `m`).
    if e.stock.food < 4 {
        let _ = e.trade_gold();
    }
    let mut plan = [
        (Building::House, e.capacity() <= e.citizens),
        (
            Building::Farm,
            e.count(Building::Farm) < 2 + e.citizens as usize / 6,
        ),
        (Building::Lumber, e.count(Building::Lumber) < 2),
        (Building::Quarry, e.count(Building::Quarry) < 1),
        (Building::Library, e.count(Building::Library) < 1),
        (Building::Market, e.count(Building::Market) < 2),
    ];
    // La personalità mette in testa le sue costruzioni preferite; l'ordine resto è invariato.
    // Ultimi turni: case per prime (crescita); altrimenti la personalità.
    if endgame {
        ordina_stabile(&mut plan, |(b, _)| *b != Building::House);
    } else {
        ordina_stabile(&mut plan, |(b, _)| !style.prefers(*b));
    }
    let capital = (3 * map.w / 4, map.h / 2);
    for (b, wanted) in plan {
        if !wanted {
            continue;
        }
        if let Some(i) = find_spot(e, map, b, capital) {
            if e.build(map, i, b).is_ok() {
                return;
            }
        }
    }
}

/// Casella libera e adatta a `b`, la più vicina a `near`.
fn find_spot(e: &Empire, map: &Map, b: Building, near: (usize, usize)) -> Option<usize> {
    (0..map.w * map.h)
        .filter(|&i| {
            e.building_at(i).is_none()
                && e.site_at(i).is_none()
                && map.terrain(i).is_some_and(|t| {
                    t != Terrain::Water && b.terrain().is_none_or(|need| need == t)
                })
        })
        .min_by_key(|&i| {
            let (x, y) = (i % map.w, i / map.w);
            x.abs_diff(near.0) + y.abs_diff(near.1)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grass(w: usize, h: usize) -> Map {
        Map {
            w,
            h,
            terrain: [Terrain::Grass; MAX_TILES],
            veins: [false; MAX_TILES],
        }
    }

    #[test]
    fn build_pays_and_places() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 20, 0, 0));
        assert_eq!(e.build(&map, 0, Building::Farm), Ok(()));
        assert_eq!(e.stock.wood, 15);
        assert_eq!(e.site_at(0), Some(Building::Farm));
        assert_eq!(
            e.building_at(0),
            None,
            "il cantiere non è ancora una fattoria"
        );
    }

    #[test]
    fn cantiere_completa_dopo_due_turni() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 100, 0, 0));
        e.build(&map, 0, Building::Farm).unwrap();
        e.tick();
        assert_eq!(e.building_at(0), None);
        e.tick();
        assert_eq!(e.building_at(0), Some(Building::Farm));
        assert_eq!(e.site_at(0), None);
    }

    #[test]
    fn costo_cresce_con_le_copie() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 100, 0, 0));
        assert_eq!(e.price(Building::Farm).wood, 5);
        e.grid[0] = Some(Building::Farm);
        e.grid[1] = Some(Building::Farm);
        assert_eq!(e.price(Building::Farm).wood, 6);
        e.build(&map, 2, Building::Farm).unwrap();
        assert_eq!(e.stock.wood, 100 - 6);
    }

    #[test]
    fn demolizione_rimborsa_e_libera_la_casella() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 0, 0, 0));
        e.grid[0] = Some(Building::House);
        e.grid[1] = Some(Building::House);
        e.citizens = 5;
        assert_eq!(e.demolish(2), Err(BuildError::NothingToDemolish));
        assert_eq!(e.demolish(0), Ok(()));
        assert_eq!(e.building_at(0), None);
        assert_eq!(e.stock.wood, 5);
        assert_eq!(e.demolish(1), Err(BuildError::TurnLimit));
        e.tick();
        assert_eq!(
            e.demolish(1),
            Err(BuildError::Housing),
            "l'ultima casa non si demolisce con cittadini dentro"
        );
    }

    #[test]
    fn evento_ogni_dieci_turni_uguale_per_entrambi() {
        assert_eq!(Event::of_turn(5, 9), None);
        assert!(Event::of_turn(5, 10).is_some());
        let mut a = Empire::new(&grass(4, 4), Stock::new(30, 0, 0, 0));
        let mut b = a.clone();
        let ev = Event::Siccita;
        ev.apply(&mut a);
        ev.apply(&mut b);
        assert_eq!(a.stock, b.stock);
        assert_eq!(a.stock.food, 22);
    }

    #[test]
    fn personalita_cambia_l_ordine_dell_ia() {
        let mut g = Game::new(24, 12, 7);
        g.rival_style = Style::Mercante;
        g.end_turn();
        assert_eq!(g.rival.count(Building::Market), 1);
        let mut g = Game::new(24, 12, 7);
        g.rival_style = Style::Agricola;
        g.end_turn();
        assert_eq!(g.rival.count(Building::Farm), 1);
    }

    #[test]
    fn build_without_resources_changes_nothing() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 4, 0, 0));
        assert_eq!(
            e.build(&map, 0, Building::Farm),
            Err(BuildError::NoResources)
        );
        assert_eq!(e.stock.wood, 4);
        assert_eq!(e.building_at(0), None);
    }

    #[test]
    fn terrain_water_and_occupancy() {
        let mut map = grass(4, 4);
        map.terrain[1] = Terrain::Water;
        map.terrain[2] = Terrain::Mountain;
        let mut e = Empire::new(&map, Stock::new(0, 100, 100, 100));
        assert_eq!(
            e.build(&map, 1, Building::House),
            Err(BuildError::Unbuildable)
        );
        assert_eq!(
            e.build(&map, 2, Building::Farm),
            Err(BuildError::WrongTerrain)
        );
        assert_eq!(e.build(&map, 0, Building::House), Ok(()));
        e.built_this_turn = false;
        assert_eq!(e.build(&map, 0, Building::House), Err(BuildError::Occupied));
        assert_eq!(
            e.build(&map, 99, Building::House),
            Err(BuildError::OutOfBounds)
        );
    }

    #[test]
    fn house_only_on_grass() {
        let mut map = grass(4, 4);
        map.terrain[0] = Terrain::Forest;
        let mut e = Empire::new(&map, Stock::new(0, 100, 0, 0));
        assert_eq!(
            e.build(&map, 0, Building::House),
            Err(BuildError::WrongTerrain)
        );
    }

    #[test]
    fn un_edificio_per_turno() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 100, 0, 0));
        assert_eq!(e.build(&map, 0, Building::Farm), Ok(()));
        assert_eq!(e.build(&map, 1, Building::Farm), Err(BuildError::TurnLimit));
        e.tick();
        assert_eq!(e.build(&map, 1, Building::Farm), Ok(()));
    }

    #[test]
    fn farm_produces_food() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 5, 0, 0));
        e.citizens = 1;
        e.build(&map, 0, Building::Farm).unwrap();
        e.tick();
        e.tick();
        // Quattro di resa, meno un cibo di consumo per il cittadino.
        assert_eq!(e.stock.food, 3);
    }

    #[test]
    fn irrigation_needs_knowledge_and_runs_once() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 5, 0, 0));
        assert!(!e.research_irrigation());
        e.knowledge = 20;
        assert!(e.research_irrigation());
        assert_eq!(e.knowledge, 0);
        assert!(!e.research_irrigation());
    }

    #[test]
    fn growth_block_reasons() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 0, 0, 0));
        assert_eq!(e.growth_block(), Some("nessuna casa libera"));
        e.grid[0] = Some(Building::House);
        assert_eq!(e.growth_block(), Some("cibo sotto 2"));
        e.stock.food = 10;
        assert_eq!(e.growth_block(), None);
    }

    #[test]
    fn starvation_shrinks_population() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 0, 0, 0));
        e.citizens = 4;
        e.tick();
        assert_eq!(e.citizens, 4, "il primo turno di carestia è di grazia");
        e.tick();
        assert_eq!(e.citizens, 3);
    }

    #[test]
    fn growth_needs_housing_food_and_farms() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(10, 0, 0, 0));
        e.citizens = 1;
        e.tick();
        assert_eq!(e.citizens, 1, "senza casa non cresce");
        e.grid[0] = Some(Building::House);
        e.tick();
        assert_eq!(e.citizens, 2);
        // Tre fattorie: crescita +2 a turno.
        for i in 1..=3 {
            e.grid[i] = Some(Building::Farm);
        }
        e.grid[4] = Some(Building::House);
        e.stock.food = 50;
        e.tick();
        assert_eq!(e.citizens, 4);
    }

    #[test]
    fn food_is_capped() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(FOOD_CAP, 0, 0, 0));
        e.grid[0] = Some(Building::Farm);
        e.tick();
        assert_eq!(e.stock.food, FOOD_CAP - 1);
    }

    #[test]
    fn pay_rejects_negative_costs() {
        let mut s = Stock::new(0, 0, 0, 0);
        assert!(!s.pay(&Stock::new(0, -5, 0, 0)));
        assert_eq!(s.wood, 0);
    }

    #[test]
    fn win_lose_draw() {
        let mut g = Game::new(8, 4, 1);
        g.player.citizens = WIN_POP;
        assert_eq!(g.status(), Status::Won);
        g.rival.citizens = WIN_POP;
        assert_eq!(g.status(), Status::Draw);
        g.player.citizens = 3;
        g.rival.citizens = WIN_POP;
        assert_eq!(g.status(), Status::Lost);
    }

    #[test]
    fn game_stops_after_it_ends() {
        let mut g = Game::new(8, 4, 1);
        g.player.citizens = WIN_POP;
        let t = g.turns;
        g.end_turn();
        assert_eq!(g.turns, t);
    }

    #[test]
    fn traguardi_premiati_una_volta() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(100, 20, 0, 0));
        e.citizens = 10;
        e.tick();
        assert_eq!(e.stock.wood, 30);
        e.tick();
        assert_eq!(e.stock.wood, 30, "il traguardo vale una sola volta");
    }

    #[test]
    fn tetto_di_turni_vince_chi_ha_piu_cittadini() {
        let mut g = Game::new(8, 4, 1);
        g.turns = MAX_TURNS;
        g.player.citizens = 7;
        g.rival.citizens = 5;
        assert_eq!(g.status(), Status::Won);
        g.rival.citizens = 7;
        assert_eq!(g.status(), Status::Draw);
    }

    #[test]
    fn senza_lavoratori_la_fattoria_rende_meta() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 0, 0, 0));
        e.citizens = 0;
        e.grid[0] = Some(Building::Farm);
        e.tick();
        assert_eq!(e.stock.food, 2);
    }

    #[test]
    fn mancanze_nominate() {
        let map = grass(4, 4);
        let e = Empire::new(&map, Stock::new(2, 3, 0, 0));
        assert_eq!(e.missing(Building::House).as_str(), "mancano 7 legno");
    }

    #[test]
    fn oro_si_scambia_in_cibo() {
        let map = grass(4, 4);
        let mut e = Empire::new(&map, Stock::new(0, 0, 0, 9));
        assert_eq!(e.trade_gold(), Ok(()));
        assert_eq!((e.stock.gold, e.stock.food), (4, 6));
        assert_eq!(e.trade_gold(), Err(BuildError::NoResources));
    }

    #[test]
    fn difficolta_cambia_la_soglia_per_entrambi() {
        let mut g = Game::with_difficulty(24, 12, 3, Difficulty::Facile);
        assert_eq!(g.win_pop, 40);
        g.player.citizens = 40;
        assert_eq!(g.status(), Status::Won);
        assert_eq!(
            Difficulty::from_name("difficile"),
            Some(Difficulty::Difficile)
        );
    }

    #[test]
    fn profilo_uguale_per_giocatore_e_ia() {
        let g = Game::new(24, 12, 99);
        assert_eq!(g.player.stock, g.rival.stock);
        assert_eq!(g.profile, start_profile(99).0);
    }

    #[test]
    fn anello_senza_acqua_intorno_alle_capitali() {
        for seed in 0..20 {
            let g = Game::new(24, 12, seed);
            for (cx, cy) in [(6usize, 6usize), (18, 6)] {
                for y in 0..g.map.h {
                    for x in 0..g.map.w {
                        if cx.abs_diff(x) + cy.abs_diff(y) <= 2 {
                            assert_ne!(g.map.terrain(g.map.idx(x, y)), Some(Terrain::Water));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn preavviso_tre_turni_prima_e_corsa_finale() {
        let mut g = Game::new(24, 12, 5);
        assert_eq!(g.next_event().map(|(n, _)| n), Some(10));
        g.turns = 7;
        assert_eq!(g.next_event().map(|(n, _)| n), Some(3));
        g.turns = 69;
        assert!(!g.endgame());
        g.turns = 70;
        assert!(g.endgame());
    }

    #[test]
    fn cursor_stays_on_map() {
        let mut g = Game::new(8, 4, 1);
        for _ in 0..20 {
            g.move_cursor(1, 1);
        }
        assert_eq!(g.cursor, (7, 3));
    }

    #[test]
    fn vene_speculari_quattro_per_seme() {
        for seed in [1u64, 0x1111, 0x2222, 0x4841494B55] {
            let m = Map::generate(24, 12, seed);
            let n = (0..m.w * m.h).filter(|&i| m.vein(i)).count();
            assert!(n == 4 || n == 2 || n == 0, "seme {seed:x}: {n} vene");
            for i in 0..m.w * m.h {
                let (x, y) = (i % m.w, i / m.w);
                let mirror = (m.h - 1 - y) * m.w + (m.w - 1 - x);
                assert_eq!(m.vein(i), m.vein(mirror), "seme {seed:x}: vena non speculare");
            }
        }
    }

    #[test]
    fn map_is_deterministic_and_adjacent_seeds_differ() {
        let a = Map::generate(24, 12, 0);
        let b = Map::generate(24, 12, 0);
        let c = Map::generate(24, 12, 1);
        assert_eq!(a.terrain, b.terrain);
        assert_ne!(a.terrain, c.terrain);
    }

    #[test]
    fn ai_builds_and_game_runs_without_panic() {
        let mut g = Game::new(24, 12, 7);
        for _ in 0..60 {
            g.end_turn();
        }
        assert!(g.rival.count(Building::House) > 0);
        assert!(g.rival.citizens > 2);
    }

    #[test]
    fn build_out_of_range_is_error_not_panic() {
        let small = grass(4, 4);
        let big = grass(8, 8);
        let mut e = Empire::new(&small, Stock::new(0, 100, 0, 0));
        assert_eq!(
            e.build(&big, 40, Building::House),
            Err(BuildError::OutOfBounds)
        );
    }
}
