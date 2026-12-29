//! AAF, in lettura (Avid, e quello che Premiere e Resolve esportano). Un AAF è un insieme di «mob»: le composizioni
//! (i montaggi), i master (le clip nel contenitore) e le sorgenti (file e nastri, col timecode). Un pezzo del montaggio
//! rimanda al master, che rimanda al file, che rimanda al nastro. Regole pubbliche: AMWA MS-01; disposizione delle
//! proprietà come la legge pyaaf2 (MIT).
use crate::cantiere::{base, pezzo, principale, Cantiere, MASSIMO};
use crate::cfb::Cfb;
use crate::xml::percorso;
use crate::{Errore, Resoconto};
use alloc::{collections::BTreeMap, format, rc::Rc, string::String, vec::Vec};
use haiku_moviola::film::{Effetto, Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo, Traccia, TITOLO};
use haiku_moviola::valori::{Come, Par, Punto, Valore};
use haiku_moviola::{Cadenza, Film, Id, Tempo, SECONDO};

// Le classi (l'ottavo byte del loro AUID).
const COMPOSIZIONE: u8 = 0x35;
const MASTER: u8 = 0x36;
const SEQUENZA: u8 = 0x0f;
const CLIP: u8 = 0x11;
const RIEMPITIVO: u8 = 0x09;
const PASSAGGIO: u8 = 0x17;
const EFFETTO: u8 = 0x0a;
const TIMECODE: u8 = 0x14;
const ANNIDATO: u8 = 0x0b;
const SCELTA: u8 = 0x0e;
const GRUPPO: u8 = 0x05;

/// Un oggetto letto: dall'AAF (i figli si cercano nel contenitore) o da un altro formato (i figli sono in `memoria`).
#[derive(Clone)]
pub struct Oggetto {
    voce: u32,
    pub classe: u8,
    pub proprieta: BTreeMap<u16, Vec<u8>>,
    pub figli: BTreeMap<u16, Vec<u32>>,
    /// Il rimando agli attributi, per i contenitori di Avid.
    pub attributi: u32,
}

impl Oggetto {
    pub fn nuovo(classe: u8) -> Oggetto {
        Oggetto { voce: 0, classe, proprieta: BTreeMap::new(), figli: BTreeMap::new(), attributi: 0 }
    }
    pub fn numero(&mut self, pid: u16, v: i64) {
        self.proprieta.insert(pid, v.to_le_bytes().to_vec());
    }
    pub fn testo(&mut self, pid: u16, v: &str) {
        self.proprieta.insert(pid, v.encode_utf16().flat_map(u16::to_le_bytes).collect());
    }
    pub fn razionale(&mut self, pid: u16, (n, d): (i64, i64)) {
        self.proprieta.insert(pid, [(n as i32).to_le_bytes(), (d as i32).to_le_bytes()].concat());
    }
    pub fn debole(&mut self, pid: u16, chiave: &[u8]) {
        let chiave = &chiave[..chiave.len().min(255)];
        let mut v = alloc::vec![0, 0, 0, 0, chiave.len() as u8];
        v.extend_from_slice(chiave);
        self.proprieta.insert(pid, v);
    }
}

fn utf16(b: &[u8]) -> String {
    char::decode_utf16(b.as_chunks::<2>().0.iter().map(|w| u16::from_le_bytes(*w)).take_while(|&c| c != 0)).map(|c| c.unwrap_or('?')).collect()
}
fn intero(b: &[u8]) -> Option<i64> {
    let mut a = [0; 8];
    let n = b.len().min(8);
    a[..n].copy_from_slice(&b[..n]);
    // Il segno dall'ultimo byte.
    let v = i64::from_le_bytes(a);
    (n > 0).then(|| if n < 8 { v << (64 - 8 * n) >> (64 - 8 * n) } else { v })
}
fn razionale(b: &[u8]) -> Option<(i64, i64)> {
    let (n, d) = (intero(b.get(0..4)?)?, intero(b.get(4..8)?)?);
    (d != 0).then_some((n, d))
}
/// Una curva di un effetto coi nostri numeri: decibel, o da che parte (−1 e 1). Là il volume va dritto in ampiezza, qui
/// in decibel: dove cambia molto ci vogliono punti in mezzo.
fn in_moviola(par: Par, c: &[(f64, f64)]) -> Vec<(f64, f32)> {
    let nostro = |v: f64| if par == Par::Pan { 2.0 * v - 1.0 } else { 20.0 * libm::log10(v.max(1e-5)) } as f32;
    let mut v: Vec<(f64, f32)> = c.iter().take(1).map(|x| (x.0, nostro(x.1))).collect();
    for w in c.windows(2) {
        let (n, dt, dv) = (if par == Par::Volume && (w[1].1 - w[0].1).abs() > 0.1 { 8 } else { 1 }, w[1].0 - w[0].0, w[1].1 - w[0].1);
        v.extend((1..=n).map(|k| k as f64 / n as f64).map(|u| (w[0].0 + u * dt, nostro(w[0].1 + u * dv))));
    }
    v
}
/// Una curva sommata al valore che c'era.
fn somma(prima: Option<&Valore>, c: &[(Tempo, f32)]) -> Valore {
    let prima = prima.cloned().unwrap_or_default();
    let mut nuovo = Valore { fisso: c.first().map_or(0.0, |x| x.1), punti: Vec::new() };
    if c.iter().any(|x| x.1 != nuovo.fisso) {
        nuovo.punti = c.iter().map(|&(t, v)| Punto { t, v, come: Come::Dritto }).collect();
    }
    let mut o = Valore { fisso: prima.fisso + nuovo.fisso, punti: Vec::new() };
    for p in prima.punti.iter().chain(&nuovo.punti) {
        o.punta(p.t, prima.a(p.t) + nuovo.a(p.t));
    }
    o.punti.iter_mut().for_each(|p| p.come = Come::Dritto);
    o
}
/// Un valore «indiretto»: ordine dei byte, tipo, e poi il valore.
fn indiretto(b: &[u8]) -> &[u8] {
    b.get(17..).unwrap_or(&[])
}

pub struct Lettore<'a> {
    cfb: Option<Cfb<'a>>,
    pub memoria: Vec<Rc<Oggetto>>,
    /// Quanto si è scesi: un file ostile non riempie la pila.
    fondo: u8,
    k: Cantiere,
    pub r: Resoconto,
    mob: BTreeMap<Vec<u8>, Rc<Oggetto>>,
    operazioni: BTreeMap<Vec<u8>, String>,
    sequenze: BTreeMap<Vec<u8>, Id>,
    /// Oggetti aperti: un file ostile si ferma qui.
    aperti: usize,
}

/// Dove va ciò che si sta leggendo.
#[derive(Clone, Copy)]
struct Qui {
    serie: Id,
    specie: &'static str,
    posto: i32,
    /// Numeratore e denominatore dei «fotogrammi» della traccia.
    passo: (i64, i64),
    livello: u8,
}

impl Qui {
    fn t(&self, n: i64) -> Tempo {
        let t = n as i128 * SECONDO as i128 * self.passo.1 as i128 / self.passo.0.max(1) as i128;
        t.clamp(-(31_000_000 * SECONDO as i128), 31_000_000 * SECONDO as i128) as Tempo
    }
}

/// Un pezzo appena messo, per il passaggio che segue.
#[derive(Clone, Copy)]
struct Messo {
    id: Id,
    fine: Tempo,
}

impl<'a> Lettore<'a> {
    pub fn nuovo(nome: &str, cfb: Option<Cfb<'a>>) -> Lettore<'a> {
        Lettore {
            cfb,
            memoria: Vec::new(),
            fondo: 0,
            k: Cantiere::nuovo(nome, Serie::default()),
            r: Resoconto::default(),
            mob: BTreeMap::new(),
            operazioni: BTreeMap::new(),
            sequenze: BTreeMap::new(),
            aperti: 0,
        }
    }
    /// Il nome dell'effetto di `o`, per chi non ha un dizionario.
    pub fn operazione(&mut self, o: &mut Oggetto, nome: &str) {
        let chiave = &nome.as_bytes()[..nome.len().min(255)];
        o.debole(0xb01, chiave);
        self.operazioni.insert(chiave.to_vec(), nome.into());
    }
    fn contato(&mut self) -> Option<()> {
        self.aperti += 1;
        (self.aperti <= 4 * MASSIMO).then_some(())
    }
    fn ricordo(&mut self, i: u32) -> Option<Rc<Oggetto>> {
        self.contato()?;
        self.memoria.get(i as usize).cloned()
    }
    fn oggetto(&mut self, voce: u32) -> Option<Rc<Oggetto>> {
        self.contato()?;
        let cfb = self.cfb.as_ref()?;
        let v = cfb.voce(voce)?;
        let classe = v.classe[7];
        let b = cfb.flusso(*cfb.figli(voce).get("properties")?)?;
        let n = u16::from_le_bytes([*b.get(2)?, *b.get(3)?]) as usize;
        let (mut proprieta, mut a) = (BTreeMap::new(), 4 + 6 * n);
        for i in 0..n {
            let t = b.get(4 + 6 * i..10 + 6 * i)?;
            let (pid, lungo) = (u16::from_le_bytes([t[0], t[1]]), u16::from_le_bytes([t[4], t[5]]) as usize);
            proprieta.insert(pid, b.get(a..a + lungo)?.to_vec());
            a += lungo;
        }
        Some(Rc::new(Oggetto { voce, proprieta, ..Oggetto::nuovo(classe) }))
    }
    fn uno(&mut self, o: &Oggetto, pid: u16) -> Option<Rc<Oggetto>> {
        if let Some(v) = o.figli.get(&pid) {
            return self.ricordo(*v.first()?);
        }
        let nome = utf16(o.proprieta.get(&pid)?);
        let v = *self.cfb.as_ref()?.figli(o.voce).get(nome.as_str())?;
        self.oggetto(v)
    }
    /// Un elenco (vettore o insieme): i figli nell'ordine dell'indice.
    fn tanti(&mut self, o: &Oggetto, pid: u16) -> Vec<Rc<Oggetto>> {
        if let Some(v) = o.figli.get(&pid) {
            return v.iter().filter_map(|&i| self.ricordo(i)).collect();
        }
        let Some(nome) = o.proprieta.get(&pid).map(|b| utf16(b)) else { return Vec::new() };
        let Some(cfb) = self.cfb.as_ref() else { return Vec::new() };
        let figli = cfb.figli(o.voce);
        let Some(indice) = figli.get(format!("{nome} index").as_str()).and_then(|&i| cfb.flusso(i)) else { return Vec::new() };
        let n = indice.get(..4).and_then(intero).unwrap_or(0).clamp(0, MASSIMO as i64) as usize;
        // Un insieme ha, dopo ogni numero, un contatore e una chiave.
        let insieme = indice.len() > 12 + 4 * n;
        let (mut a, passo) = if insieme { (15, 8 + *indice.get(14).unwrap_or(&16) as usize) } else { (12, 4) };
        let mut voci = Vec::new();
        for _ in 0..n {
            let Some(k) = indice.get(a..a + 4).and_then(|x| x.try_into().ok()).map(u32::from_le_bytes) else { break };
            voci.extend(figli.get(format!("{nome}{{{k:x}}}").as_str()).copied());
            a += passo;
        }
        voci.into_iter().filter_map(|v| self.oggetto(v)).collect()
    }
    fn n(o: &Oggetto, pid: u16) -> i64 {
        o.proprieta.get(&pid).and_then(|b| intero(b)).unwrap_or(0)
    }
    fn s(o: &Oggetto, pid: u16) -> String {
        o.proprieta.get(&pid).map_or_else(String::new, |b| utf16(b))
    }
    /// La chiave di un riferimento debole.
    fn chiave(o: &Oggetto, pid: u16) -> &[u8] {
        o.proprieta.get(&pid).and_then(|b| b.get(5..5 + *b.get(4)? as usize)).unwrap_or(&[])
    }
    /// `v` immagini, `a` suono, niente per il resto.
    fn specie(o: &Oggetto) -> Option<&'static str> {
        match Self::chiave(o, 0x201) {
            [0x02, 0x02, 0x03, 0x01, _, 1, ..] | [0xe1, 0x8c, 0x3c, 0x6f, ..] => Some("v"),
            [0x02, 0x02, 0x03, 0x01, _, 2, ..] | [0xe1, 0xeb, 0xe1, 0x78, ..] => Some("a"),
            _ => None,
        }
    }
    fn passo(o: &Oggetto) -> (i64, i64) {
        o.proprieta
            .get(&0x4b01)
            .or_else(|| o.proprieta.get(&0x4901))
            .and_then(|b| razionale(b))
            .filter(|x| x.0 > 0 && x.1 > 0 && x.0 / x.1 <= 400_000)
            .unwrap_or((25, 1))
    }

    fn mob_di(&self, id: &[u8]) -> Option<Rc<Oggetto>> {
        self.mob.get(id).cloned()
    }

    /// Il primo timecode di un mob: (inizio in tempo, cadenza, salta).
    fn timecode(&mut self, mob: &Oggetto) -> Option<(Tempo, Cadenza, bool)> {
        let mut trovato = None;
        for s in self.tanti(mob, 0x4403) {
            let Some(mut x) = self.uno(&s, 0x4803) else { continue };
            if x.classe == SEQUENZA {
                let Some(primo) = self.tanti(&x, 0x1001).into_iter().find(|c| c.classe == TIMECODE) else { continue };
                x = primo;
            }
            if x.classe != TIMECODE {
                continue;
            }
            let base = Self::n(&x, 0x1502).clamp(1, 1000) as u32;
            let (num, den) = Self::passo(&s);
            let c = if den == 1001 { Cadenza { n: base * 1000, d: 1001 } } else { Cadenza { n: base, d: 1 } };
            let t = Qui { serie: 0, specie: "v", posto: 0, passo: (num, den), livello: 0 }.t(Self::n(&x, 0x1501));
            let trovo = (t, c, Self::n(&x, 0x1503) != 0);
            // La traccia 1 è quella buona.
            if Self::n(&s, 0x4804) <= 1 {
                return Some(trovo);
            }
            trovato.get_or_insert(trovo);
        }
        trovato
    }

    /// La ripresa di un master: scende fino al file e al nastro, sommando da dove cominciano.
    fn ripresa(&mut self, master: &Oggetto, slot: i64) -> Id {
        let chiave = format!("{:?}", master.proprieta.get(&0x4401));
        if let Some(id) = self.k.ripresa_gia(&chiave) {
            return id;
        }
        let mut x = Ripresa { nome: Self::s(master, 0x4402), ..Default::default() };
        // Immagine e suono possono stare in file diversi: si guardano tutti e due, e per ultima la traccia chiesta.
        let (v, a) = (self.tracce(master, "v"), self.tracce(master, "a"));
        for slot in [v.first(), a.first(), Some(&slot)].into_iter().flatten() {
            self.scendi(master, *slot, &mut x);
        }
        x.canali = x.canali.max(a.len() as u32);
        if x.nome.is_empty() {
            x.nome = base(&x.file).into();
        }
        self.k.ripresa(&chiave, || x)
    }

    /// I numeri delle tracce di un mob di una specie, in ordine.
    fn tracce(&mut self, mob: &Oggetto, specie: &str) -> Vec<i64> {
        let slots = self.tanti(mob, 0x4403);
        slots.iter().filter(|s| self.uno(s, 0x4803).is_some_and(|x| Self::specie(&x) == Some(specie))).map(|s| Self::n(s, 0x4801)).collect()
    }

    fn scendi(&mut self, master: &Oggetto, mut slot: i64, x: &mut Ripresa) {
        let mut mob = self.mob_di(master.proprieta.get(&0x4401).map_or(&[], |v| v));
        let mut scorso: Tempo = 0;
        for livello in 0..6 {
            let Some(m) = mob else { break };
            if livello > 0 {
                if let Some(d) = self.uno(&m, 0x4701) {
                    self.descrittore(&d, x, 0);
                    // Un nastro: il suo nome è la bobina.
                    if d.classe == 0x2e {
                        x.bobina = Self::s(&m, 0x4402);
                    }
                    if x.file.is_empty() && d.classe == 0x4a {
                        x.file = Self::s(&m, 0x4402);
                    }
                }
                if let Some((t, c, _)) = self.timecode(&m) {
                    (x.tc, x.fps) = (t + scorso, c);
                }
            }
            let slots = self.tanti(&m, 0x4403);
            let Some(s) = slots.iter().find(|s| Self::n(s, 0x4801) == slot).or_else(|| slots.first()) else { break };
            let qui = Qui { serie: 0, specie: "v", posto: 0, passo: Self::passo(s), livello: 0 };
            let Some(mut seg) = self.uno(s, 0x4803) else { break };
            if seg.classe == GRUPPO {
                let Some(primo) = self.tanti(&seg, 0x501).into_iter().next() else { break };
                seg = primo;
            }
            if livello == 0 {
                x.lunga = qui.t(Self::n(&seg, 0x202));
            }
            if seg.classe == SEQUENZA {
                let Some(primo) = self.tanti(&seg, 0x1001).into_iter().find(|c| c.classe == CLIP) else { break };
                seg = primo;
            }
            if seg.classe != CLIP {
                break;
            }
            scorso += qui.t(Self::n(&seg, 0x1201));
            slot = Self::n(&seg, 0x1102);
            mob = seg.proprieta.get(&0x1101).and_then(|id| self.mob_di(id));
        }
    }

    fn descrittore(&mut self, d: &Oggetto, x: &mut Ripresa, livello: u8) {
        if x.file.is_empty() {
            if let Some(u) = self.tanti(d, 0x2f01).iter().map(|l| Self::s(l, 0x4001)).find(|u| !u.is_empty()) {
                x.file = percorso(&u);
            }
        }
        if d.proprieta.contains_key(&0x3203) {
            (x.larga, x.alta) = (Self::n(d, 0x3203).clamp(0, 100_000) as u32, Self::n(d, 0x3202).clamp(0, 100_000) as u32);
        }
        if let Some((n, q)) = d.proprieta.get(&0x3d03).and_then(|b| razionale(b)) {
            x.hz = (n / q).clamp(0, 1_000_000) as u32;
            x.canali = x.canali.max(Self::n(d, 0x3d07).clamp(1, 256) as u32);
        }
        if livello < 2 {
            for f in self.tanti(d, 0x3f01) {
                self.descrittore(&f, x, livello + 1);
            }
        }
    }

    /// Un segmento messo a `a`, lungo `lungo` fotogrammi della traccia, di cui si salta `salta` in testa.
    /// `corsa` = quanta ripresa percorre (cambia con la velocità).
    fn segmento(&mut self, s: &Oggetto, qui: Qui, a: i64, lungo: i64, salta: i64, velocita: (i64, i64)) -> Vec<Messo> {
        if lungo <= 0 || self.r.pezzi as usize >= MASSIMO || self.fondo >= 48 {
            return Vec::new();
        }
        self.fondo += 1;
        let v = self.dentro(s, qui, a, lungo, salta, velocita);
        self.fondo -= 1;
        v
    }

    fn dentro(&mut self, s: &Oggetto, qui: Qui, a: i64, lungo: i64, salta: i64, velocita: (i64, i64)) -> Vec<Messo> {
        let corre = |n: i64| (n as i128 * velocita.0 as i128 / velocita.1.max(1) as i128).clamp(-(1 << 50), 1 << 50) as i64;
        match s.classe {
            CLIP => {
                let id = s.proprieta.get(&0x1101).cloned().unwrap_or_default();
                let Some(mob) = self.mob_di(&id) else { return Vec::new() };
                let dentro = Self::n(s, 0x1201).saturating_add(corre(salta));
                let tr = self.k.libera(qui.serie, qui.specie, qui.posto, qui.t(a), qui.t(a + lungo));
                let fonte = match mob.classe {
                    MASTER => self.ripresa(&mob, Self::n(s, 0x1102)),
                    COMPOSIZIONE => self.composizione(&mob, qui.livello + 1),
                    _ => {
                        self.r.perso("pezzo senza clip nel contenitore", &Self::s(&mob, 0x4402));
                        0
                    }
                };
                if fonte == 0 {
                    return Vec::new();
                }
                let mut p = pezzo(tr, qui.t(a), qui.t(lungo), qui.t(dentro), qui.t(corre(lungo)));
                p.fonte = fonte;
                p.nome = Self::s(&mob, 0x4402);
                if qui.specie == "a" && self.k.film.get::<Ripresa>(fonte).is_some_and(|r| r.canali > 1) {
                    let quale = self.tracce(&mob, "a").iter().position(|x| *x == Self::n(s, 0x1102));
                    p.canali = quale.map_or_else(String::new, |i| format!("{}", i + 1));
                }
                let id = self.k.film.metti(p);
                self.r.pezzi += 1;
                alloc::vec![Messo { id, fine: qui.t(a + lungo) }]
            }
            SEQUENZA => {
                // Una sequenza dentro un effetto: si taglia la finestra chiesta.
                let parti = self.tanti(s, 0x1001);
                self.fila(&parti, qui, a, salta, lungo, velocita)
            }
            EFFETTO => self.effetto(s, qui, a, lungo, salta, velocita),
            SCELTA => {
                let Some(mut scelto) = self.uno(s, 0xf01) else { return Vec::new() };
                // Un «buco» scelto e un'alternativa sola: è una clip spenta.
                let spento = matches!(scelto.classe, RIEMPITIVO | 0x0d);
                if spento {
                    let Some(altro) = self.tanti(s, 0xf02).into_iter().next() else { return Vec::new() };
                    scelto = altro;
                }
                let v = self.segmento(&scelto, qui, a, lungo, salta, velocita);
                for m in &v {
                    if let Some(p) = self.k.film.cambia::<Pezzo>(m.id) {
                        p.spento |= spento;
                    }
                }
                v
            }
            GRUPPO => match self.tanti(s, 0x501).into_iter().next() {
                Some(primo) => self.segmento(&primo, qui, a, lungo, salta, velocita),
                None => Vec::new(),
            },
            ANNIDATO => {
                let mut v = Vec::new();
                for (i, x) in self.tanti(s, 0xc01).into_iter().enumerate().take(32) {
                    let sopra = Qui { posto: qui.posto + i as i32, ..qui };
                    v.extend(self.segmento(&x, sopra, a, lungo, salta, velocita));
                }
                v
            }
            RIEMPITIVO | TIMECODE => Vec::new(),
            altro => {
                // ScopeReference (0x0d): guarda sotto, non è una clip.
                if altro != 0x0d {
                    self.r.perso("elemento che non si conosce", &format!("{altro:#04x}"));
                }
                Vec::new()
            }
        }
    }

    /// Le parti di una sequenza in fila, coi passaggi. Si vede la finestra da `salta`, lunga `lungo`, messa a `a`.
    fn fila(&mut self, parti: &[Rc<Oggetto>], qui: Qui, a: i64, salta: i64, lungo: i64, velocita: (i64, i64)) -> Vec<Messo> {
        let mut o: Vec<Messo> = Vec::new();
        let mut pos: i64 = 0;
        // Il passaggio in attesa: prima e dopo il taglio, il taglio, il nome e la forma.
        let mut aperto: Option<(i64, i64, i64, String, Option<f32>)> = None;
        let mut ultimi: Vec<Messo> = Vec::new();
        for (i, x) in parti.iter().enumerate().take(MASSIMO) {
            let n = Self::n(x, 0x202).clamp(0, 1 << 40);
            if x.classe == PASSAGGIO {
                pos -= n;
                let taglio = Self::n(x, 0x1802).clamp(0, n);
                let g = self.uno(x, 0x1801);
                let nome = g.as_ref().map_or_else(String::new, |g| self.operazioni.get(Self::chiave(g, 0xb01)).cloned().unwrap_or_default());
                let forma = g.and_then(|g| self.forma(&g));
                aperto = Some((taglio, n - taglio, pos + taglio, nome, forma));
                continue;
            }
            // Si entra sul taglio e si esce sul taglio.
            let davanti = aperto.as_ref().map_or(0, |p| p.0);
            let dietro = parti.get(i + 1).filter(|p| p.classe == PASSAGGIO).map_or(0, |p| {
                let d = Self::n(p, 0x202).clamp(0, 1 << 40);
                d - Self::n(p, 0x1802).clamp(0, d)
            });
            let (da, z) = (pos + davanti, pos + n - dietro);
            let (vda, vz) = (da.max(salta), z.min(salta.saturating_add(lungo)));
            let messi = if vz > vda { self.segmento(x, qui, a + vda - salta, vz - vda, vda - pos, velocita) } else { Vec::new() };
            if let Some((avanti, dopo, taglio, nome, forma)) = aperto.take() {
                if taglio >= salta && taglio <= salta.saturating_add(lungo) {
                    let t = qui.t(a + taglio - salta);
                    let esce = ultimi.iter().find(|m| m.fine == t).map_or(0, |m| m.id);
                    let entra = messi.first().map_or(0, |m| m.id);
                    // Col vuoto da una parte, è il pezzo che appare o sparisce.
                    let solo = esce == 0 && avanti == 0 || entra == 0 && dopo == 0;
                    let basso = nome.to_ascii_lowercase();
                    let tipo = if basso.is_empty() || basso.contains("dissolve") || solo && basso.contains("fade") {
                        "dissolvenza".into()
                    } else if basso.contains("fade") || basso.contains("dip") {
                        "nero".into()
                    } else if basso.contains("wipe") {
                        "tendina".into()
                    } else {
                        self.r.vicino("passaggio che qui non c'è", &nome);
                        nome
                    };
                    let solo = forma.filter(|_| solo && tipo == "dissolvenza");
                    match (solo, self.k.film.cambia::<Pezzo>(esce.max(entra))) {
                        (Some(f), Some(p)) if esce == 0 => (p.entra, p.entra_come) = (qui.t(dopo), f),
                        (Some(f), Some(p)) => (p.esce, p.esce_come) = (qui.t(avanti), if qui.specie == "v" { -f } else { f }),
                        (_, Some(_)) => drop(self.k.film.metti(Passaggio { esce, entra, avanti: qui.t(avanti), dopo: qui.t(dopo), tipo, ..Default::default() })),
                        _ => {}
                    }
                }
            }
            ultimi = messi.clone();
            o.extend(messi);
            pos += n;
        }
        o
    }

    /// Quanto un passaggio parte forte, se non segue un quarto di giro ([`Pezzo::entra_come`]).
    fn forma(&mut self, g: &Oggetto) -> Option<f32> {
        let Some(p) = self.tanti(g, 0xb03).into_iter().find(|p| p.proprieta.get(&0x4c01).is_some_and(|b| b.starts_with(&[0x20, 0x23, 0x96, 0xe4]))) else {
            return Some(0.0);
        };
        if Self::chiave(&p, 0x4e01).starts_with(&[0xf7, 0x53, 0x91, 0xc0]) {
            return None;
        }
        let q = |b: &[u8]| razionale(b).map(|(n, d)| n as f32 / d as f32);
        let punti = self.tanti(&p, 0x4e02);
        let meta = punti.iter().find(|x| x.proprieta.get(&0x1a03).and_then(|b| q(b)) == Some(0.5));
        Some(meta.and_then(|x| q(indiretto(x.proprieta.get(&0x1a02)?))).map_or(0.0, |v| (4.0 * v - 2.0).clamp(-1.0, 1.0)))
    }

    fn effetto(&mut self, s: &Oggetto, qui: Qui, a: i64, lungo: i64, salta: i64, velocita: (i64, i64)) -> Vec<Messo> {
        let operazione = self.operazioni.get(Self::chiave(s, 0xb01)).cloned().unwrap_or_default();
        let ingressi = self.tanti(s, 0xb02);
        let parametri = self.tanti(s, 0xb03);
        // La velocità: la retta fra i due punti della mappa, o il rapporto.
        let mut v = velocita;
        let mut tempo = false;
        let mut salta = salta;
        let mut curve: Vec<(Par, Vec<(f64, f32)>)> = Vec::new();
        let mut dati = String::new();
        let mut nome_avid = String::new();
        for p in &parametri {
            let punti = self.tanti(p, 0x4e02);
            // Quante volte più forte, o da che parte (0 sinistra, 1 destra).
            let par = match p.proprieta.get(&0x4c01).map(|b| &b[..]) {
                Some([0x21, 0x23, 0x96, 0xe4, ..]) => Some(Par::Volume),
                Some([0x22, 0x23, 0x96, 0xe4, ..]) => Some(Par::Pan),
                _ if operazione.contains("Gain") => Some(Par::Volume),
                _ => None,
            };
            if let Some(par) = par {
                let q = |b: Option<&Vec<u8>>| b.and_then(|b| razionale(b)).map(|(n, d)| n as f64 / d as f64);
                let di = |o: &Oggetto, pid| q(o.proprieta.get(&pid).map(|b| indiretto(b).to_vec()).as_ref());
                let mut c: Vec<(f64, f64)> = punti.iter().filter_map(|x| Some((q(x.proprieta.get(&0x1a03))?, di(x, 0x1a02)?))).collect();
                c.extend(di(p, 0x4d01).map(|v| (0.0, v)));
                c.sort_by(|a, b| a.0.total_cmp(&b.0));
                curve.push((par, in_moviola(par, &c)));
                continue;
            }
            if punti.len() >= 2 {
                let q = |c: &Oggetto| Some((razionale(c.proprieta.get(&0x1a03)?)?, razionale(indiretto(c.proprieta.get(&0x1a02)?))?));
                if let (true, Some((ta, va)), Some((tz, vz))) =
                    (operazione.contains("Motion") || operazione.contains("Speed"), q(&punti[0]), q(&punti[punti.len() - 1]))
                {
                    let (dt, dv) = (tz.0 as f64 / tz.1 as f64 - ta.0 as f64 / ta.1 as f64, vz.0 as f64 / vz.1 as f64 - va.0 as f64 / va.1 as f64);
                    if dt != 0.0 {
                        v = (libm::round(dv / dt * 100_000.0) as i64 * velocita.0, 100_000 * velocita.1);
                        tempo = true;
                        if punti.len() > 2 {
                            self.r.vicino("velocità variabile resa costante", &operazione);
                        }
                    }
                }
            }
            if let Some(b) = p.proprieta.get(&0x4d01).map(|b| indiretto(b)) {
                match razionale(b) {
                    // Qui è quanto dura rispetto a prima: 2 = a metà velocità. All'indietro si parte dal fondo.
                    Some((n, d)) if operazione.contains("Speed Control") && b.len() == 8 && n != 0 => {
                        v = (d * velocita.0, n * velocita.1);
                        tempo = true;
                        if n < 0 {
                            salta -= Self::n(s, 0x202);
                        }
                    }
                    Some((n, d)) if operazione.contains("Motion") && !tempo && b.len() == 8 && n != 0 => {
                        v = (n * velocita.0, d * velocita.1);
                        tempo = true;
                    }
                    _ => {}
                }
                // Il nome dell'effetto di Avid è scritto a byte.
                if b.len() > 8 && b.iter().all(|c| *c == 0 || c.is_ascii_graphic() || *c == b' ') {
                    let s: String = b.iter().filter(|c| **c != 0).map(|c| *c as char).collect();
                    if nome_avid.is_empty() {
                        nome_avid = s;
                    }
                }
                dati.push_str(&format!("p{}={}\n", dati.lines().count(), b.iter().map(|c| format!("{c:02x}")).collect::<String>()));
            }
        }
        if v.1 < 0 {
            v = (-v.0, -v.1);
        }
        // Il primo ingresso che porta qualcosa.
        let mut messi = Vec::new();
        for (i, x) in ingressi.iter().enumerate().take(32) {
            // Con la velocità cambiata l'ingresso ha una lunghezza sua: se è una clip sola, si prende quella.
            let mut x = x.clone();
            if tempo && x.classe == SEQUENZA {
                let parti = self.tanti(&x, 0x1001);
                if let [una] = parti.as_slice() {
                    x = una.clone();
                }
            }
            let m = self.segmento(&x, Qui { posto: qui.posto + i as i32, ..qui }, a, lungo, salta, v);
            messi.extend(m);
        }
        for (par, c) in &curve {
            for m in &messi {
                if let Some(p) = self.k.film.cambia::<Pezzo>(m.id) {
                    let (da, tutto) = (p.da.saturating_add(qui.t(a - salta)).saturating_sub(p.a), qui.t(Self::n(s, 0x202)) as f64);
                    let c: Vec<(Tempo, f32)> = c.iter().map(|x| (da.saturating_add((x.0.clamp(-1.0, 2.0) * tutto) as Tempo), x.1)).collect();
                    // Del pezzo contano i punti che ha sotto, ai lati quanto un passaggio, e i due subito fuori.
                    let i = c.partition_point(|x| x.0 < p.da.saturating_sub(10 * SECONDO)).saturating_sub(1);
                    let j = c.partition_point(|x| x.0 <= p.da.saturating_add(p.lungo).saturating_add(10 * SECONDO)) + 1;
                    let v = somma(p.valori.di(*par), &c[i..j.min(c.len())]);
                    p.valori.metti(*par, v);
                }
            }
        }
        if tempo || !curve.is_empty() {
            return messi;
        }
        let nome = if nome_avid.is_empty() { operazione.clone() } else { nome_avid };
        for m in &messi {
            self.r.vicino("effetto tenuto col suo nome, qui non si vede", &nome);
            self.k.film.metti(Effetto {
                su: m.id,
                tipo: operazione.clone(),
                nome: nome.clone(),
                sigillo: "Avid".into(),
                dati: dati.clone(),
                ..Default::default()
            });
        }
        messi
    }

    fn segni(&mut self, slot: &Oggetto, serie: Id) {
        let qui = Qui { serie, specie: "v", posto: 0, passo: Self::passo(slot), livello: 0 };
        let Some(s) = self.uno(slot, 0x4803) else { return };
        for m in self.tanti(&s, 0x1001).into_iter().take(10_000) {
            let Some(p) = m.proprieta.get(&0x601) else { continue };
            let colore = self
                .tanti(&m, 0x205)
                .iter()
                .find(|a| Self::s(a, 0x5001) == "_ATN_CRM_COLOR")
                .and_then(|a| a.proprieta.get(&0x5003))
                .map_or_else(String::new, |v| utf16(indiretto(v)));
            let a = qui.t(intero(p).unwrap_or(0));
            self.k.film.metti(Segno { su: serie, a, nome: Self::s(&m, 0x602), colore, ..Default::default() });
        }
    }

    /// Una composizione diventa una sequenza.
    fn composizione(&mut self, mob: &Oggetto, livello: u8) -> Id {
        let id = mob.proprieta.get(&0x4401).cloned().unwrap_or_default();
        if let Some(&s) = self.sequenze.get(&id) {
            return s;
        }
        if livello >= 6 {
            return 0;
        }
        let serie = if livello == 0 && self.sequenze.is_empty() { self.k.serie } else { self.k.film.metti(Serie::default()) };
        self.sequenze.insert(id, serie);
        let tc = self.timecode(mob);
        let slots = self.tanti(mob, 0x4403);
        let (mut fps, mut larga, mut alta) = (None, 1920, 1080);
        let (mut nv, mut na) = (0, 0);
        for slot in slots.iter().take(128) {
            if slot.classe == 0x39 {
                self.segni(slot, serie);
                continue;
            }
            let Some(s) = self.uno(slot, 0x4803) else { continue };
            let Some(specie) = Self::specie(&s) else { continue };
            let passo = Self::passo(slot);
            let n = Self::n(slot, 0x4804);
            let conta = if specie == "v" { &mut nv } else { &mut na };
            let posto = if n > 0 { (n - 1).min(63) as i32 } else { *conta };
            *conta += 1;
            if specie == "v" {
                fps.get_or_insert(passo);
            }
            let tr = self.k.traccia_di(serie, specie, posto);
            if let Some(t) = self.k.film.cambia::<Traccia>(tr) {
                let nome = Self::s(slot, 0x4802);
                if !nome.is_empty() {
                    t.nome = nome;
                }
            }
            let qui = Qui { serie, specie, posto, passo, livello };
            let lungo = Self::n(&s, 0x202).clamp(0, 1 << 40);
            if s.classe == SEQUENZA {
                let parti = self.tanti(&s, 0x1001);
                self.fila(&parti, qui, 0, 0, lungo, (1, 1));
            } else {
                self.segmento(&s, qui, 0, lungo, 0, (1, 1));
            }
        }
        // Le misure dalla prima ripresa con un'immagine.
        if let Some(x) = self.k.film.tutti::<Ripresa>().map(|x| x.1).find(|x| x.larga > 0) {
            (larga, alta) = (x.larga, x.alta);
        }
        let c = fps.map(|(n, d)| Cadenza { n: n.min(u32::MAX as i64) as u32, d: d.min(1001) as u32 }).or(tc.map(|t| t.1)).unwrap_or_default();
        let c = if c.d > 1001 || c.n / c.d.max(1) > 1000 { Cadenza::default() } else { c };
        let nome = Self::s(mob, 0x4402);
        if let Some(x) = self.k.film.cambia::<Serie>(serie) {
            *x = Serie { nome, fps: c, larga, alta, hz: 48000, tc: tc.map_or(0, |t| t.0), df: tc.is_some_and(|t| t.2), ..Default::default() };
        }
        serie
    }
}

pub fn leggi(nome: &str, byte: &[u8]) -> Result<(Film, Resoconto), Errore> {
    let rotto = |s: &str| Errore::Rotto(s.into());
    let cfb = Cfb::apri(byte).ok_or_else(|| rotto("non è un contenitore AAF leggibile"))?;
    let mut l = Lettore::nuovo(nome, Some(cfb));
    let radice = l.oggetto(0).ok_or_else(|| rotto("manca la radice"))?;
    let testa = l.uno(&radice, 2).ok_or_else(|| rotto("manca l'intestazione"))?;
    // I nomi degli effetti stanno nel dizionario.
    if let Some(d) = l.uno(&testa, 0x3b04) {
        for o in l.tanti(&d, 0x2603) {
            if let Some(id) = o.proprieta.get(&0x1b01) {
                l.operazioni.insert(id.clone(), Lettore::s(&o, 0x1b02));
            }
        }
    }
    let contenuto = l.uno(&testa, 0x3b03).ok_or_else(|| rotto("manca il contenuto"))?;
    let mobs = l.tanti(&contenuto, 0x1901);
    l.finisci(nome, mobs)
}

impl Lettore<'_> {
    /// Dai mob al film: uguale per tutti i formati che hanno questo modello.
    pub fn finisci(mut self, nome: &str, mobs: Vec<Rc<Oggetto>>) -> Result<(Film, Resoconto), Errore> {
        let l = &mut self;
        for m in &mobs {
            if let Some(id) = m.proprieta.get(&0x4401) {
                l.mob.insert(id.clone(), m.clone());
            }
        }
        // Le composizioni di cima: quelle che Avid dice tali, o tutte; la prima è quella che si monta.
        let mut composizioni: Vec<&Rc<Oggetto>> = mobs.iter().filter(|m| m.classe == COMPOSIZIONE).collect();
        let uso = |m: &Rc<Oggetto>| m.proprieta.get(&0x4408).and_then(|b| b.get(7).copied()).unwrap_or(0);
        if composizioni.iter().any(|m| uso(m) == 7) {
            composizioni.retain(|m| uso(m) == 7);
        } else if composizioni.iter().any(|m| uso(m) != 8) {
            composizioni.retain(|m| uso(m) != 8);
        }
        if composizioni.is_empty() {
            // Solo un contenitore di clip.
            for m in mobs.iter().filter(|m| m.classe == MASTER).take(MASSIMO) {
                let slot = l.tanti(m, 0x4403).first().map_or(1, |s| Lettore::n(s, 0x4801));
                l.ripresa(m, slot);
            }
            if l.k.film.tutti::<Ripresa>().next().is_none() {
                return Err(Errore::Rotto("non ci sono né montaggi né clip".into()));
            }
            l.r.vicino("nessun montaggio: solo le clip", nome);
            return Ok((self.k.chiudi(), self.r));
        }
        for (i, m) in composizioni.into_iter().take(100).enumerate() {
            l.composizione(m, (i > 0) as u8);
        }
        let serie = principale(&l.k.film, l.sequenze.values().copied()).unwrap_or(l.k.serie);
        if let Some(t) = l.k.film.cambia::<Titolo>(TITOLO) {
            t.serie = serie;
        }
        Ok((self.k.chiudi(), self.r))
    }
}
