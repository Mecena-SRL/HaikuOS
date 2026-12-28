//! Come si divide un programma per il processore, che fa 4 o 8 fili per volta (un vettore): che cosa si conta una volta per tutti, e
//! dove sta ogni valore, in un registro o nel quadro.
//!
//! - **Righe.** Un programma che divide il numero del filo per una larghezza (`y = filo / w`) si percorre a righe: ciò che dipende solo
//!   dai parametri si conta una volta per lancio, ciò che dipende solo da `y` una volta per riga.
//! - **Perno.** Se un programma a righe legge in fila un valore (chi si vede in ogni pixel) e da quello dipendono tanti indirizzi, il
//!   giro si scrive due volte. Quando per tutto il vettore il valore è uno solo, ciò che dipende da lui si conta una volta, e vale per i
//!   prossimi vettori finché non cambia; se no si va come sempre.
//! - **Blocchi.** Un programma con la memoria del blocco o le barriere va a blocchi. Ciò che è uguale per tutto il blocco si conta una
//!   volta sola, e un ciclo che il blocco fa insieme gira una volta sola. Il resto va a pezzi: ogni pezzo lo fanno tutti i vettori
//!   prima che cominci il prossimo, e una barriera è solo la fine di un pezzo.

use crate::shape::{self, Near, Same, Shapes};
use crate::x86::{EXEC, FREE};
use crate::{opt, BinOp as B, Code, Mem, Op, Sys, R};
use alloc::{vec, vec::Vec};

/// Operazioni in fila, ognuna col suo posto nel programma.
pub(crate) type Ops = Vec<(Op, usize)>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    /// Una volta per tutti i fili.
    Once,
    /// A ogni vettore. Con `Some` si salta, uno per uno al giro dopo o tutti fuori, da un ciclo che sta attorno al pezzo; vero se può
    /// succedere dentro una condizione.
    Each(Option<bool>),
    /// Una sola operazione: un ramo o un ciclo che il blocco prende insieme.
    Fork,
}

/// Dove sta un valore.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    /// Registro vettoriale.
    X(u8),
    /// Posto nel quadro.
    Slot(u32),
    /// Posto nel quadro di ogni vettore del blocco.
    Own(u32),
    Konst(u32),
}

pub(crate) struct Piece {
    pub kind: Kind,
    pub ops: Ops,
    /// Dove stanno in questo pezzo i valori che non stanno a casa loro.
    pub place: Vec<(usize, Place)>,
    /// Valori da portare nel loro registro prima di cominciare, e a ogni vettore.
    pub load: [Vec<usize>; 2],
}
impl Piece {
    fn new(kind: Kind, ops: Ops) -> Piece {
        Piece { kind, ops, place: Vec::new(), load: [const { Vec::new() }; 2] }
    }
}

pub(crate) struct Plan {
    pub pieces: Vec<Piece>,
    /// Quanti pezzi vengono prima del giro dei blocchi, o delle righe.
    pub launch: usize,
    /// La divisione che sceglie la riga.
    pub row: Option<usize>,
    /// Il perno. Allora dopo il lancio ci sono quattro pezzi: chi lo legge, ciò che dipende da lui, ogni vettore dove è uguale per
    /// tutti, ogni vettore dove non lo è.
    pub hinge: Option<R>,
    pub shapes: Shapes,
    /// Per ogni lettura fatta prima di sapere se qualcuno ci arriva, il segno del quadro (da 1) dove si nota che era fuori posto. Chi ci
    /// arriva davvero lo guarda: è il posto di `Barrier`, che nei pezzi non c'è più.
    pub early: Vec<u32>,
    pub marks: u32,
    /// Dove sta ogni valore fra un pezzo e l'altro, se serve a più d'uno; e le costanti.
    pub home: Vec<Option<Place>>,
    /// Posti nel quadro, e in quello di ogni vettore.
    pub slots: u32,
    pub own: u32,
}

/// A righe.
pub(crate) fn rows(p: Code<'_>) -> Plan {
    let ops = p.ops();
    let writes = opt::writes(ops);
    let fixed = |r: R| writes[r.0 as usize] == 1;
    let mut parts = [const { Ops::new() }; 3];
    // La riga: numero del filo più qualcosa, diviso per un valore uguale per tutti.
    let mut s = shape::of(p, Near::Row(None));
    let at = |r: R| s.regs[r.0 as usize];
    // Per ogni registro: 0 si conta per il lancio, 1 per la riga, 2 per ogni vettore; 3 non si può contare prima del suo posto.
    let mut level = vec![3u8; writes.len()];
    let (mut row, mut depth) = (None, 0);
    for (i, op) in ops.iter().enumerate() {
        depth += matches!(op, Op::If(_) | Op::Loop) as i32 - matches!(op, Op::EndIf | Op::EndLoop) as i32;
        let up = op.src().map(|r| level[r.0 as usize]).max().unwrap_or(0);
        let mut l = match *op {
            Op::Bin(B::Div, d, a, b) if row.is_none() && fixed(d) && up < 3 && at(a).step == 1 && at(a).same == Same::All && at(b).flat() == Same::All => {
                row = Some(i);
                1
            }
            Op::Sys(..) => 2,
            Op::Load(_, m, _) if depth == 0 && !written(ops, m) => up,
            ref o if opt::pure(o) => up,
            _ => 3,
        };
        match op.dst() {
            Some(d) if fixed(d) => level[d.0 as usize] = l,
            _ => l = 3,
        }
        if row != Some(i) {
            parts[l.min(2) as usize].push((*op, i));
        }
    }
    if row.is_none() && p.block() % 8 == 0 {
        s = shape::of(p, Near::Vector(None));
        if let Some(plan) = hinge(p, &s) {
            return plan;
        }
    }
    let mut shapes = if row.is_some() { shape::of(p, Near::Row(row)) } else { s };
    // Per scegliere la riga serve il dividendo del primo filo: una copia di ciò che lo calcola.
    if let Some(i) = row {
        let mut need: Vec<R> = ops[i].src().collect();
        let mut copy = Ops::new();
        for (k, op) in ops[..i].iter().enumerate().rev() {
            if op.dst().is_some_and(|d| need.contains(&d) && level[d.0 as usize] == 2) {
                need.extend(op.src());
                copy.push((*op, k));
            }
        }
        copy.reverse();
        copy.push((ops[i], i));
        let mut new: Vec<(R, R)> = Vec::new();
        for (op, k) in &mut copy {
            op.map(|r| new.iter().find(|n| n.0 == r).map_or(r, |n| n.1));
            if let Some(d) = op.dst().filter(|_| *k != i) {
                let n = R(shapes.regs.len() as u32);
                shapes.regs.push(shapes.regs[d.0 as usize]);
                new.push((d, n));
                op.set_dst(n);
            }
        }
        copy.append(&mut parts[1]);
        parts[1] = copy;
    }
    let [launch, once, each] = parts;
    let pieces = vec![Piece::new(Kind::Once, launch), Piece::new(Kind::Once, once), Piece::new(Kind::Each(None), each)];
    let near = vec![true; shapes.regs.len()];
    settle(pieces, 1, row, None, shapes, near, vec![0; ops.len()], 0)
}

/// Il giro col perno, se conviene: `any` sono le forme senza.
fn hinge(p: Code<'_>, any: &Shapes) -> Option<Plan> {
    let ops = p.ops();
    let writes = opt::writes(ops);
    let fixed = |o: &Op| o.dst().is_some_and(|d| writes[d.0 as usize] == 1);
    let idle = |o: &Op| fixed(o) && (opt::pure(o) || matches!(o, Op::Load(_, m, _) if !written(ops, *m)));
    let shape = |s: &Shapes, r: R| s.regs[r.0 as usize];
    // Le letture a indirizzi qualsiasi. Ce ne devono essere tante, e col perno devono restarne meno.
    let far = |s: &Shapes| ops.iter().filter(|o| matches!(o, Op::Load(_, _, a) if shape(s, *a).step == 0 && shape(s, *a).same == Same::No)).count();
    let all = far(any).checked_sub(8)?;
    let mut depth = 0;
    let row = ops.iter().enumerate().filter(|(_, o)| {
        depth += matches!(o, Op::If(_) | Op::Loop) as i32 - matches!(o, Op::EndIf | Op::EndLoop) as i32;
        depth == 0 && idle(o) && matches!(o, Op::Load(_, _, a) if shape(any, *a).step == 4)
    });
    let (_, at, mut shapes) = row.map(|(i, _)| (i, shape::of(p, Near::Vector(Some(i))))).map(|(i, s)| (far(&s), i, s)).filter(|h| h.0 <= all).min_by_key(|h| h.0)?;
    let v = ops[at].dst()?;
    // Ciò che serve per leggerlo.
    let (mut need, mut lead) = (vec![false; writes.len()], vec![false; ops.len()]);
    need[v.0 as usize] = true;
    for (i, op) in ops[..=at].iter().enumerate().rev() {
        if !op.dst().is_some_and(|d| need[d.0 as usize]) {
            continue;
        }
        if !idle(op) {
            return None;
        }
        lead[i] = true;
        op.src().for_each(|r| need[r.0 as usize] = true);
    }

    // Per ogni registro: 0 si conta per il lancio, 1 quando il perno cambia, 2 a ogni vettore.
    let mut level = vec![2u8; writes.len()];
    // I rami aperti: li sceglie il perno? E quali rami del programma sono così.
    let (mut open, mut turns) = (Vec::new(), vec![false; ops.len()]);
    for (i, op) in ops.iter().enumerate() {
        let up = op.src().map(|r| level[r.0 as usize]).max().unwrap_or(0);
        if matches!(op, Op::If(_) | Op::Loop) {
            open.push(*op != Op::Loop && up < 2);
        }
        turns[i] = matches!(op, Op::If(_) | Op::Else | Op::EndIf) && open.last() == Some(&true);
        if matches!(op, Op::EndIf | Op::EndLoop) {
            open.pop();
        }
        if let Some(d) = op.dst().filter(|_| idle(op)) {
            level[d.0 as usize] = match op {
                _ if i == at => 1,
                Op::Sys(..) => 2,
                Op::Load(..) if open.is_empty() => up,
                Op::Load(..) => if open.iter().all(|o| *o) { up.max(1) } else { 2 },
                _ => up,
            };
        }
    }
    let level = |o: &Op| o.dst().map_or(2, |d| level[d.0 as usize]);
    let part = |keep: &dyn Fn(usize, &Op) -> bool| -> Ops { ops.iter().enumerate().filter(|(i, o)| keep(*i, o)).map(|(i, o)| (*o, i)).collect() };
    let launch = part(&|_, o| level(o) == 0);
    let mut once = prune(part(&|i, o| level(o) == 1 && i != at || turns[i]), |_| false);
    let each = prune(part(&|_, o| level(o) == 2), idle);
    // Dove non è uguale per tutti: lo stesso programma coi nomi suoi, e prima la lettura.
    let n = writes.len() as u32;
    let mut new: Vec<R> = (0..n).map(|r| R(r + n)).collect();
    launch.iter().filter_map(|o| o.0.dst()).for_each(|d| new[d.0 as usize] = d);
    let [find, other] = [true, false].map(|first| {
        let mut o = part(&|i, o| level(o) > 0 && lead[i] == first);
        for (o, i) in &mut o {
            o.map(|r| new[r.0 as usize]);
            *i += ops.len();
        }
        o
    });
    let v1 = new[v.0 as usize];
    once.insert(0, (Op::Un(crate::UnOp::Mov, v, v1), at));
    shapes.regs.extend(&any.regs);
    for (a, b) in [(&mut shapes.path, &any.path), (&mut shapes.fork, &any.fork), (&mut shapes.quit, &any.quit)] {
        a.extend(b);
    }
    let pieces = [(Kind::Once, launch), (Kind::Each(None), find), (Kind::Once, once), (Kind::Each(None), each), (Kind::Each(None), other)];
    let near = vec![true; shapes.regs.len()];
    let mut plan = settle(pieces.map(|(k, o)| Piece::new(k, o)).into(), 1, None, Some(2), shapes, near, vec![0; 2 * ops.len()], 0);
    plan.hinge = Some(v1);
    Some(plan)
}

/// Toglie le operazioni `idle` che nessuno legge, e i rami rimasti vuoti.
fn prune(ops: Ops, idle: impl Fn(&Op) -> bool) -> Ops {
    let mut read = Vec::new();
    let mut keep = Ops::new();
    for (op, i) in ops.into_iter().rev() {
        let empty = matches!(keep.last(), Some((Op::EndIf, _)));
        match op {
            Op::Else if empty => continue,
            Op::If(_) if empty => {
                keep.pop();
                continue;
            }
            _ if idle(&op) && op.dst().is_some_and(|d| read.get(d.0 as usize) != Some(&true)) => continue,
            _ => {}
        }
        for r in op.src().map(|r| r.0 as usize) {
            read.resize(read.len().max(r + 1), false);
            read[r] = true;
        }
        keep.push((op, i));
    }
    keep.reverse();
    keep
}

fn written(ops: &[Op], m: Mem) -> bool {
    ops.iter().any(|o| o.mem() == Some(m) && !matches!(o, Op::Load(..)))
}

/// Il pezzo che si sta riempiendo: ciò che si conta una volta viene prima di ciò che fa ogni vettore.
#[derive(Default)]
struct Cut {
    pieces: Vec<Piece>,
    once: Ops,
    each: Ops,
    tail: Option<bool>,
    /// In quale pezzo i vettori hanno nominato ogni registro per ultimi, e il numero di questo.
    named: Vec<usize>,
    now: usize,
}
impl Cut {
    fn close(&mut self) {
        for (kind, ops) in [(Kind::Once, core::mem::take(&mut self.once)), (Kind::Each(self.tail.take()), core::mem::take(&mut self.each))] {
            if !ops.is_empty() {
                self.pieces.push(Piece::new(kind, ops));
            }
        }
        self.now += 1;
    }
    fn fork(&mut self, op: Op, i: usize) {
        self.close();
        self.pieces.push(Piece::new(Kind::Fork, vec![(op, i)]));
    }
    fn each(&mut self, op: Op, i: usize) {
        op.src().chain(op.dst()).for_each(|r| self.named[r.0 as usize] = self.now);
        self.each.push((op, i));
    }
}

/// Come il blocco passa da un'operazione.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Whole,
    /// Ogni vettore, o ogni filo, per conto suo.
    Apart,
    /// Ogni vettore salta da un ciclo che il blocco fa insieme; vero se dentro una condizione.
    Jump(bool),
}

/// Quali rami e cicli il blocco prende insieme, e quali operazioni fa tutto intero.
fn ways(ops: &[Op], s: &Shapes) -> Vec<Way> {
    let (mut end, mut open) = (vec![0; ops.len()], Vec::new());
    for (i, op) in ops.iter().enumerate() {
        match op {
            Op::If(_) | Op::Loop => open.push(i),
            Op::EndIf | Op::EndLoop => end[open.pop().unwrap_or(0)] = i,
            _ => {}
        }
    }
    // I rami aperti: se sono cicli, e se il blocco li prende insieme. Quanti no; e se qualcuno ha già saltato al giro dopo di un ciclo
    // del blocco.
    let (mut open, mut apart, mut tail): (Vec<(bool, bool)>, usize, bool) = (Vec::new(), 0, false);
    let mut way = |(i, op): (usize, &Op)| {
        let whole = apart == 0 && !tail;
        let whole = match *op {
            Op::If(_) | Op::Loop => {
                // Da una condizione che qualcuno lascia per il giro dopo si esce divisi: va tutta in un pezzo.
                let all = whole && if *op == Op::Loop { s.quit[i] } else { s.fork[i].min(s.path[end[i]]) } != Same::No;
                open.push((*op == Op::Loop, all));
                apart += !all as usize;
                all
            }
            Op::Else => open.last().is_some_and(|o| o.1),
            Op::EndIf | Op::EndLoop => {
                let all = open.pop().is_some_and(|o| o.1);
                apart -= !all as usize;
                tail &= !(all && *op == Op::EndLoop);
                all
            }
            Op::BreakIf(c) | Op::NextIf(c) => {
                let all = whole && s.regs[c.0 as usize].flat() != Same::No;
                // Il ciclo da cui si salta è l'ultimo aperto.
                if !all && open.iter().rfind(|o| o.0).is_some_and(|o| o.1) {
                    tail |= matches!(op, Op::NextIf(_));
                    return Way::Jump(apart > 0);
                }
                all
            }
            _ => whole,
        };
        if whole { Way::Whole } else { Way::Apart }
    };
    ops.iter().enumerate().map(&mut way).collect()
}

/// A blocchi.
pub(crate) fn blocks(p: Code<'_>) -> Plan {
    let ops = p.ops();
    let s = shape::of(p, Near::Block);
    let ways = ways(ops, &s);
    let writes = opt::writes(ops);
    let n = s.regs.len().max(writes.len());
    // Ciò che si conta una volta per blocco: è uguale per tutti, e lo è tutto ciò che legge. Una variabile, se la cambiano tutti insieme.
    let mut near: Vec<bool> = s.regs.iter().map(|s| s.flat() != Same::No).collect();
    near.resize(n, false);
    let mut more = true;
    while core::mem::take(&mut more) {
        for (op, way) in ops.iter().zip(&ways) {
            let Some(d) = op.dst().map(|d| d.0 as usize).filter(|d| near[*d]) else { continue };
            if op.src().any(|r| !near[r.0 as usize]) || writes[d] > 1 && *way != Way::Whole {
                (near[d], more) = (false, true);
            }
        }
    }
    // Per ogni registro: 0 si conta una volta per lancio, 1 anche, ma ogni vettore ha il suo; 2 a ogni blocco.
    let mut level = vec![2u8; n];
    for op in ops {
        let Some(d) = op.dst().map(|d| d.0 as usize).filter(|d| writes[*d] == 1) else { continue };
        let up = op.src().map(|r| level[r.0 as usize]).max().unwrap_or(0);
        level[d] = match *op {
            Op::Sys(_, Sys::Lid) => 1,
            Op::Load(_, Mem::Buf(b), _) if up == 0 && !written(ops, Mem::Buf(b)) => 0,
            Op::Sys(..) => 2,
            ref o if opt::pure(o) => up,
            _ => 2,
        };
        near[d] |= level[d] == 0;
    }
    let (mut first, mut early, mut marks) = ([const { Ops::new() }; 2], vec![0u32; ops.len()], 0);
    let mut cut = Cut { named: vec![0; n], now: 1, ..Cut::default() };
    let mut depth = 0;
    // I segni messi da quando la strada è cominciata: per le letture di ogni blocco, e per quelle del lancio.
    let mut seen = [0u32; 2];
    for (i, op) in ops.iter().enumerate() {
        let whole = ways[i] == Way::Whole;
        depth += matches!(op, Op::If(_) | Op::Loop) as i32 - matches!(op, Op::EndIf | Op::EndLoop) as i32;
        let d = match *op {
            Op::Barrier => {
                cut.close();
                continue;
            }
            Op::If(_) | Op::Else | Op::EndIf | Op::Loop | Op::EndLoop | Op::BreakIf(_) | Op::NextIf(_) => {
                seen = [0; 2];
                if whole {
                    cut.fork(*op, i);
                    continue;
                }
                if let Way::Jump(deep) = ways[i] {
                    cut.tail.get_or_insert(deep);
                }
                None
            }
            _ => op.dst().map(|d| d.0 as usize).filter(|d| near[*d] || level[*d] < 2),
        };
        let Some(d) = d else {
            cut.each(*op, i);
            continue;
        };
        let l = level[d] as usize;
        if matches!(op, Op::Load(..)) && (!whole || l == 0 && depth > 0) {
            // Si legge prima di sapere se qualcuno ci arriva.
            let k = (l == 0) as usize;
            if seen[k] == 0 {
                marks += 1;
                seen[k] = marks;
                let check = (Op::Barrier, marks as usize);
                if whole { cut.once.push(check) } else { cut.each.push(check) }
            }
            early[i] = seen[k];
        }
        if l < 2 {
            first[l].push((*op, i));
            continue;
        }
        if cut.named[d] == cut.now {
            cut.close(); // i vettori vogliono il valore di prima
        }
        cut.once.push((*op, i));
    }
    cut.close();
    let [once, each] = first;
    let mut pieces = vec![Piece::new(Kind::Once, once), Piece::new(Kind::Each(None), each)];
    pieces.append(&mut cut.pieces);
    settle(pieces, 2, None, None, s, near, early, marks)
}

/// Sceglie la casa dei valori che passano da un pezzo all'altro, e in ogni pezzo chi sta nei registri. Il pezzo `stays` non si fa a ogni
/// giro: ciò che conta resta a casa sua anche per i prossimi.
fn settle(mut pieces: Vec<Piece>, launch: usize, row: Option<usize>, stays: Option<usize>, shapes: Shapes, near: Vec<bool>, early: Vec<u32>, marks: u32) -> Plan {
    const NONE: usize = usize::MAX;
    const MANY: usize = usize::MAX - 1;
    // Tutto in fila come verrà eseguito: il giro dei blocchi, o delle righe, è un ciclo.
    let (mut all, mut spans) = (Vec::new(), Vec::new());
    for (k, p) in pieces.iter().enumerate() {
        if k == launch {
            all.push(Op::Loop);
        }
        spans.push(all.len()..all.len() + p.ops.len());
        all.extend(p.ops.iter().map(|o| o.0));
    }
    all.push(Op::EndLoop);
    let mut writes = opt::writes(&all);
    let n = near.len().max(writes.len());
    writes.resize(n, 0);
    let life = opt::lives(&all, n, |_| false);
    // In quale pezzo sta ogni valore.
    let mut whose = vec![NONE; n];
    for (k, p) in pieces.iter().enumerate() {
        for r in p.ops.iter().flat_map(|(o, _)| o.src().chain(o.dst())) {
            let w = &mut whose[r.0 as usize];
            *w = if *w == NONE || *w == k { k } else { MANY };
        }
    }
    let mut home: Vec<Option<Place>> = vec![None; n];
    for op in &all {
        if let Op::Const(d, v) = *op {
            if writes[d.0 as usize] == 1 {
                home[d.0 as usize] = Some(Place::Konst(v));
            }
        }
    }
    let mut order: Vec<usize> = (0..n).filter(|&r| whose[r] == MANY && home[r].is_none()).collect();
    let mut kept = life.clone();
    for d in stays.iter().flat_map(|&k| &pieces[k].ops).filter_map(|o| o.0.dst()) {
        kept[d.0 as usize] = (spans[launch].start, all.len());
    }
    order.sort_by_key(|&r| kept[r].0);
    let (shared, own): (Vec<_>, Vec<_>) = order.into_iter().partition(|&r| near[r]);
    let mut real = vec![0; n];
    let (slots, owns) = (opt::places(&shared, &kept, &mut real), opt::places(&own, &kept, &mut real));
    shared.iter().for_each(|&r| home[r] = Some(Place::Slot(real[r])));
    own.iter().for_each(|&r| home[r] = Some(Place::Own(real[r])));
    let mut most = 0;
    let mut index = vec![NONE; n];
    for (piece, span) in pieces.iter_mut().zip(spans).filter(|p| p.0.kind != Kind::Fork) {
        // I nomi del pezzo, da zero.
        let mut ops = all[span.clone()].to_vec();
        let mut names = Vec::new();
        for r in ops.iter().flat_map(|o| o.src().chain(o.dst())).map(|r| r.0 as usize) {
            if index[r] == NONE {
                index[r] = names.len();
                names.push(r);
            }
        }
        ops.iter_mut().for_each(|o| o.map(|r| R(index[r.0 as usize] as u32)));
        names.iter().for_each(|&r| index[r] = NONE);
        // Chi arriva da prima, e chi è riscritto per intero prima di essere letto.
        let born = |v: usize| whose[names[v]] != MANY || life[names[v]].0 > span.start;
        let mut fresh = vec![None; names.len()];
        let (mut uses, mut defs) = (vec![0u64; names.len()], vec![0u64; names.len()]);
        let (mut depth, mut deep, mut split) = (0u32, 0, false);
        for op in &ops {
            deep += matches!(op, Op::Loop | Op::If(_)) as i32 - matches!(op, Op::EndLoop | Op::EndIf) as i32;
            depth += matches!(op, Op::Loop) as u32;
            split |= matches!(op, Op::NextIf(_));
            for r in op.src().map(|r| r.0 as usize) {
                uses[r] += 1 << (3 * depth.min(12));
                fresh[r].get_or_insert(false);
            }
            if let Some(r) = op.dst().map(|r| r.0 as usize) {
                defs[r] += 1 << (3 * depth.min(12));
                fresh[r].get_or_insert(deep == 0 && !split);
            }
            depth -= matches!(op, Op::EndLoop) as u32;
        }
        let mut life = opt::lives(&ops, names.len(), |v| !born(v));
        // Quanto fa risparmiare tenere un valore in un registro.
        let each = piece.kind != Kind::Once;
        let mut gain = vec![0u64; names.len()];
        let mut fixed = vec![false; names.len()];
        for (v, &r) in names.iter().enumerate() {
            gain[v] = match home[r] {
                Some(Place::Konst(_)) => 0,
                None => uses[v] + defs[v],
                // Uguale per tutti: sta bene anche in memoria. Se sta in un registro ci sta per tutto il pezzo.
                Some(Place::Slot(_)) if each => {
                    fixed[v] = true;
                    life[v] = (0, ops.len() + 1);
                    uses[v] / 2
                }
                Some(_) => uses[v].saturating_sub((fresh[v] == Some(false) && !born(v)) as u64),
            };
        }
        let mut order: Vec<usize> = (0..names.len()).filter(|&v| gain[v] > 0).collect();
        order.sort_by_key(|&v| life[v].0);
        // Un registro torna libero dopo l'ultima lettura; se mancano resta in memoria chi, per quanto vive, serve meno.
        let end = |v: usize| life[v].1.max(life[v].0 + (life[v].0 == life[v].1) as usize);
        let mut regs = [(None::<usize>, 0usize); (EXEC - FREE) as usize];
        let mut given = vec![None; names.len()];
        for v in order {
            let from = life[v].0;
            for r in &mut regs {
                if let Some(u) = r.0.filter(|&u| end(u) <= from) {
                    *r = (None, end(u));
                }
            }
            // Meglio quello appena lasciato: di solito è di chi si sta leggendo.
            let free = (0..regs.len()).filter(|&k| regs[k].0.is_none()).max_by_key(|&k| (regs[k].1, regs.len() - k));
            let worth = |u: usize| (gain[u] as f32) / (life[u].1 - life[u].0 + 1) as f32;
            let k = free.or_else(|| {
                let k = (0..regs.len()).min_by(|&a, &b| worth(regs[a].0.unwrap()).total_cmp(&worth(regs[b].0.unwrap())))?;
                (worth(regs[k].0?) < worth(v)).then_some(k)
            });
            if let Some(k) = k {
                if let Some(u) = regs[k].0.replace(v) {
                    given[u] = None;
                }
                given[v] = Some(k as u8 + FREE);
            }
        }
        // Chi serve solo qui e non ha un registro passa dal quadro.
        let mut left: Vec<usize> = (0..names.len()).filter(|&v| home[names[v]].is_none() && given[v].is_none()).collect();
        left.sort_by_key(|&v| life[v].0);
        let mut spot = vec![0; names.len()];
        most = opt::places(&left, &life, &mut spot).max(most);
        piece.place.extend(left.iter().map(|&v| (names[v], Place::Slot(slots + spot[v]))));
        for (v, x) in given.iter().enumerate().filter_map(|(v, x)| Some((v, (*x)?))) {
            piece.place.push((names[v], Place::X(x)));
            if fixed[v] || !born(v) && fresh[v] == Some(false) {
                piece.load[!fixed[v] as usize].push(names[v]);
            }
        }
    }
    Plan { pieces, launch, row, hinge: None, shapes, early, marks, home, slots: slots + most, own: owns }
}
