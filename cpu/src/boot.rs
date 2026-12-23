//! Prova d'avvio comune a x86-64 e ARM64: monolite → federazione → canale `mk` → microkernel del
//! pacchetto → core. Il kernel dà solo `compute` (fa girare un lavoro vero sui core scelti) e
//! stampa il risultato.
use crate::fed::{Federation, Link};
use crate::pkg::{Task, Work, ANY_NODE};
use haiku_mk::bus::MSG_BYTES;
use haiku_mk::ledger::{Ledger, Quota, Res};
use haiku_mk::proto::Msg;

pub const MAX: usize = 8;

/// Lavoro messo: (id, pacchetto, CPU logica).
pub type Placed = (u32, u8, u16);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// Lavori pesanti chiesti, messi, e su quanti pacchetti.
    pub heavy: u8,
    pub placed: u8,
    pub spread: u8,
    /// Pacchetti vivi all'inizio.
    pub alive: u8,
    /// Il calcolo sui core scelti ha dato il risultato atteso.
    pub computed: bool,
    /// Thread in uso arrivati al monolite come `Msg::Usage`, e se il registro li ha presi.
    pub threads: u16,
    pub monolith: bool,
    /// Pacchetto guastato (con almeno due vivi), lavori ripartiti, in attesa, persi.
    pub victim: Option<u8>,
    pub moved: u32,
    pub waiting: u32,
    pub lost: u32,
    /// Dopo la chiusura nessun lavoro resta.
    pub closed: bool,
}

impl Check {
    /// Tutti messi e calcolati; con più pacchetti vivi, su almeno due (risorse unite). Un pacchetto
    /// con meno core liberi (uno ha un lavoro fisso) può ricevere un lavoro in meno.
    pub fn place_ok(&self) -> bool {
        self.placed == self.heavy && self.computed && self.spread >= self.alive.min(self.heavy).min(2)
    }
    pub fn fault_ok(&self) -> bool {
        self.lost == 0
    }
}

/// `compute(&[(lavoro, pacchetto, cpu)])` fa girare un calcolo su ogni CPU scelta e dice se torna.
/// `cpus` = CPU logiche date al registro del monolite.
pub fn run<L: Link>(fed: &mut Federation, links: &mut [L], cpus: u16, compute: &mut dyn FnMut(&[Placed]) -> bool) -> Check {
    let s0 = fed.summary();
    // Metà dei core fisici: si spargono su tutti i pacchetti e, se uno si guasta, gli altri hanno
    // di solito posto per i suoi lavori.
    let heavy = (s0.physical as usize / 2).clamp(1, MAX);
    let mut c = Check { heavy: heavy as u8, alive: s0.alive, ..Check::default() };
    let mut placed = [(0u32, 0u8, 0u16); MAX];
    let mut n = 0;
    for i in 0..heavy as u32 {
        if let Ok((p, cpu)) = fed.place(links, Task { id: 100 + i, work: Work::Heavy, group: 0, load: 600, need: 0, node: ANY_NODE }) {
            placed[n] = (100 + i, p, cpu);
            n += 1;
        }
    }
    let placed = &placed[..n];
    c.placed = n as u8;
    let mut on = [0u8; crate::fed::MAX_PKG];
    for &(_, p, _) in placed {
        on[p as usize % on.len()] += 1;
    }
    c.spread = on.iter().filter(|&&k| k != 0).count() as u8;
    c.computed = compute(placed);

    // L'uso va al monolite nel formato del protocollo, come per le app.
    let mut l: Ledger<2> = Ledger::new(Res { cpu_threads: cpus, gpu_pct: 100, ram_kb: 1024, vram_kb: 0 }, 10, Res::default());
    let _ = l.admit(1, Res { cpu_threads: 1, ..Res::default() });
    let _ = l.request(1, Res { cpu_threads: cpus, ..Res::default() });
    c.threads = fed.usage();
    let mut wire = [0u8; MSG_BYTES];
    Msg::Usage { app: 1, used: Res { cpu_threads: c.threads, ..Res::default() } }.encode(&mut wire);
    c.monolith = match Msg::decode(&wire) {
        Ok(m @ Msg::Usage { used, .. }) => {
            let _ = l.handle(1, m);
            used.cpu_threads == c.threads && l.held(1).is_some()
        }
        _ => false,
    };

    // Guasto: il pacchetto con più lavori smette di rispondere; nessun lavoro va perso.
    if s0.alive >= 2 {
        let victim = (0..links.len().min(on.len())).max_by_key(|&p| on[p]).unwrap_or(0);
        links[victim].kill();
        c.victim = Some(victim as u8);
        c.moved = fed.check(links);
        c.waiting = fed.waiting() as u32;
        let gone = placed.iter().filter(|(id, _, _)| fed.where_is(*id).is_none()).count() as u32;
        c.lost = gone.saturating_sub(c.waiting);
        if fed.summary().alive + 1 != s0.alive || c.moved + c.waiting != on[victim] as u32 {
            c.lost = c.lost.max(1);
        }
    }
    for &(id, _, _) in placed {
        let _ = fed.end(links, id);
    }
    c.closed = fed.summary().tasks == 0;
    c
}

/// Scrive `v` in decimale.
pub fn dec(v: u32, out: &mut dyn FnMut(&str)) {
    let mut b = [0u8; 10];
    let mut i = b.len();
    let mut v = v;
    loop {
        i -= 1;
        b[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out(core::str::from_utf8(&b[i..]).unwrap_or("?"));
}

/// Scrive `v` in esadecimale con `0x`.
pub fn hex(v: u32, out: &mut dyn FnMut(&str)) {
    let d = b"0123456789abcdef";
    let mut b = [0u8; 8];
    for (i, c) in b.iter_mut().enumerate() {
        *c = d[(v >> (28 - 4 * i) & 0xF) as usize];
    }
    let t = core::str::from_utf8(&b).unwrap_or("?").trim_start_matches('0');
    out("0x");
    out(if t.is_empty() { "0" } else { t });
}

/// Righe `[cpu]` della federazione: pacchetti, CPU, classi, nodi.
pub fn describe(fed: &Federation, nodes: u8, mem_mb: &dyn Fn(u8) -> u64, out: &mut dyn FnMut(&str)) {
    let s = fed.summary();
    out("[cpu] ");
    dec(s.packages as u32, out);
    out(if s.packages == 1 { " pacchetto, " } else { " pacchetti, " });
    dec(s.logical as u32, out);
    out(" CPU logiche, ");
    dec(s.physical as u32, out);
    out(" core fisici");
    if s.eff != 0 {
        out(" (");
        dec(s.perf as u32, out);
        out(" P + ");
        dec(s.eff as u32, out);
        out(" E)");
    }
    out(", nodi NUMA ");
    dec(nodes as u32, out);
    out(if s.common_isa != 0 { ", istruzioni uguali\n" } else { ", istruzioni diverse tra i pacchetti\n" });
    for p in 0..s.packages as usize {
        let Some(h) = fed.hello(p) else { continue };
        out("[cpu] pacchetto ");
        dec(p as u32, out);
        out(": ");
        dec(h.logical as u32, out);
        out(" logiche, ");
        dec(h.physical as u32, out);
        out(" core");
        if h.eff != 0 {
            out(" (");
            dec(h.perf as u32, out);
            out(" P + ");
            dec(h.eff as u32, out);
            out(" E)");
        }
        out(", nodo ");
        dec(h.node as u32, out);
        let mb = mem_mb(h.node);
        if mb != 0 {
            out(", ");
            dec(mb as u32, out);
            out(" MB");
        }
        out("\n");
    }
}

/// Righe `[cpu] ok|ERRORE` della prova d'avvio.
pub fn report(c: &Check, out: &mut dyn FnMut(&str)) {
    out(if c.place_ok() { "[cpu] ok: " } else { "[cpu] ERRORE: " });
    dec(c.placed as u32, out);
    out(" lavori pesanti su ");
    dec(c.spread as u32, out);
    out(if c.spread == 1 { " pacchetto" } else { " pacchetti" });
    out(if c.computed { ", calcolati sui core scelti\n" } else { ", calcolo sbagliato\n" });
    out(if c.monolith { "[cpu] ok: monolite informato, " } else { "[cpu] ERRORE: monolite, " });
    dec(c.threads as u32, out);
    out(" thread in uso\n");
    if let Some(v) = c.victim {
        out(if c.fault_ok() { "[cpu] ok: pacchetto " } else { "[cpu] ERRORE: pacchetto " });
        dec(v as u32, out);
        out(" guasto, ");
        dec(c.moved, out);
        out(" lavori ripartiti sugli altri");
        if c.waiting != 0 {
            out(", ");
            dec(c.waiting, out);
            out(" in attesa di posto");
        }
        out("\n");
    }
    out(if c.closed { "[cpu] ok: lavori chiusi, risorse libere\n" } else { "[cpu] ERRORE: lavori rimasti\n" });
}

/// Quello che la prova dei flussi chiede al kernel: un'app vera con `threads` thread senza fine, ognuno
/// col suo contatore tenuto **in un registro** e copiato in memoria (se un passaggio di core perdesse
/// il contesto, il contatore ripartirebbe da zero).
pub trait Flow {
    fn now_ms(&self) -> u64;
    /// Un battito: `Organizer::step`.
    fn beat(&mut self);
    fn count(&self, t: usize) -> u64;
    /// CPU su cui il thread gira davvero, e (pacchetto, CPU) dove la federazione lo vuole.
    fn on(&self, t: usize) -> (Option<u16>, Option<(u8, u16)>);
    fn alive(&self) -> u8;
    /// `Federation::even`.
    fn even(&self) -> bool;
    fn kill(&mut self, pkg: u8);
    fn stats(&self) -> crate::run::Stats;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub threads: u8,
    /// Processore guastato mentre i thread giravano (con almeno due), e ms per liberarne i core.
    pub victim: Option<u8>,
    pub ms: u32,
    /// Il microkernel è ripartito e il carico è tornato anche là, se ce n'è abbastanza da dividere
    /// (`shared`; altrimenti i thread restano insieme).
    pub back: bool,
    pub shared: bool,
    pub stats: crate::run::Stats,
    /// Tutti i thread sono sempre andati avanti, nessun contesto perso.
    pub ok: bool,
    /// Primo passo non riuscito, per la diagnosi.
    pub why: &'static str,
}

/// Thread in corso che cambiano processore da soli: guasto, ripresa sugli altri, ritorno.
pub fn flow(k: &mut dyn Flow, threads: usize) -> Moved {
    const WAIT: u64 = 3000;
    let threads = threads.min(crate::apps::THREADS);
    let mut last = [0u64; crate::apps::THREADS];
    let mut sane = true;
    let mut until = |k: &mut dyn Flow, done: &mut dyn FnMut(&dyn Flow) -> bool| -> bool {
        let t0 = k.now_ms();
        loop {
            k.beat();
            for (t, l) in last.iter_mut().enumerate().take(threads) {
                let c = k.count(t);
                sane &= c >= *l;
                *l = c;
            }
            if done(k) {
                return true;
            }
            if k.now_ms() > t0 + WAIT {
                return false;
            }
        }
    };
    let counts = |k: &dyn Flow| -> [u64; crate::apps::THREADS] { core::array::from_fn(|t| if t < threads { k.count(t) } else { 0 }) };
    let ahead = |k: &dyn Flow, from: &[u64]| (0..threads).all(|t| k.count(t) > from[t]);
    let mut m = Moved { threads: threads as u8, ..Moved::default() };
    let mut why = "";
    let mut must = |done: bool, step: &'static str| {
        if !done && why.is_empty() {
            why = step;
        }
    };
    must(until(k, &mut |k| ahead(k, &[0; crate::apps::THREADS])), "partenza");
    let all = k.alive();
    if all >= 2 {
        // Il processore con più thread smette di rispondere.
        let mut n = [0u8; crate::fed::MAX_PKG];
        for p in (0..threads).filter_map(|t| k.on(t).1.map(|x| x.0)) {
            n[p as usize % n.len()] += 1;
        }
        let v = (0..n.len()).max_by_key(|&p| n[p]).unwrap_or(0) as u8;
        // Chi è a metà di uno spostamento gira ancora altrove: quel core non è del processore `v`.
        let cores = (0..threads).map(|t| k.on(t)).filter(|x| x.0.is_some_and(|c| x.1 == Some((v, c)))).filter_map(|x| x.0).fold(0u128, |a, c| a | 1 << (c & 127));
        let t0 = k.now_ms();
        k.kill(v);
        m.victim = Some(v);
        must(until(k, &mut |k| k.alive() < all && (0..threads).all(|t| k.on(t).0.is_none_or(|c| cores & 1 << (c & 127) == 0))), "core non liberati");
        m.ms = (k.now_ms() - t0) as u32;
        let from = counts(k);
        must(until(k, &mut |k| ahead(k, &from)), "thread fermi dopo il guasto");
        let shared = |k: &dyn Flow| (0..threads).any(|t| k.on(t).1.is_some_and(|x| x.0 == v) && k.on(t).0.is_some());
        m.back = until(k, &mut |k| k.alive() == all && (shared(k) || k.even()));
        m.shared = shared(k);
        must(m.back, "carico non ridiviso");
    }
    let from = counts(k);
    must(until(k, &mut |k| ahead(k, &from)), "thread fermi alla fine");
    m.stats = k.stats();
    must(sane, "contesto perso");
    m.why = why;
    m.ok = why.is_empty();
    m
}

/// Riga `[cpu]` della prova dei flussi.
pub fn flow_report(m: &Moved, out: &mut dyn FnMut(&str)) {
    out(if m.ok { "[cpu] ok: organizzatore, " } else { "[cpu] ERRORE: organizzatore, " });
    dec(m.threads as u32, out);
    out(" thread in corso");
    if let Some(v) = m.victim {
        out("; processore ");
        dec(v as u32, out);
        out(" guasto, liberato in ");
        dec(m.ms, out);
        out(" ms e thread ripresi sugli altri");
        out(match (m.back, m.shared) {
            (true, true) => "; ripartito, carico diviso di nuovo",
            (true, false) => "; ripartito, i thread restano insieme",
            _ => "; NON ripartito",
        });
    }
    out(" (");
    dec(m.stats.moves, out);
    out(" spostamenti, ");
    dec(m.stats.turns, out);
    out(" turni)");
    if !m.ok {
        out(": ");
        out(if m.why.is_empty() { "chiusura" } else { m.why });
    }
    out("\n");
}
