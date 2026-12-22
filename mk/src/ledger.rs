//! Registro delle risorse del monolite: chi tiene quanta CPU, GPU, RAM e VRAM.
//! `no_std`, senza heap, solo interi. Regole in docs/monolith-resources.md.
//!
//! - All'avvio l'app riceve il minimo (`admit`). Cresce su richiesta (`request`), anche in parte.
//! - Una riserva fissa (5-10% di ogni risorsa) non viene mai concessa: OS e altre app non si bloccano.
//! - `pin` tiene una quota pronta per l'app anche se non la usa.
//! - `idle` (o `tick` con l'uso misurato) restringe la quota verso il minimo: le risorse tornano libere.
//! Invariante: quota OS + riserva + somma delle quote delle app <= totale, per ogni risorsa.

/// Quantità di risorse. CPU in thread hardware, GPU in percento dei core, RAM e VRAM in KB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Res {
    pub cpu_threads: u16,
    pub gpu_pct: u8,
    pub ram_kb: u32,
    pub vram_kb: u32,
}

const R: usize = 4;
/// Posto della CPU in `Res::arr`.
const CPU: usize = 0;

impl Res {
    fn arr(self) -> [u32; R] {
        [self.cpu_threads as u32, self.gpu_pct as u32, self.ram_kb, self.vram_kb]
    }
    fn of(a: [u32; R]) -> Self {
        Res { cpu_threads: a[0] as u16, gpu_pct: a[1] as u8, ram_kb: a[2], vram_kb: a[3] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaError {
    /// Id di app fuori dal registro o non ammessa.
    UnknownApp,
    /// Tutti gli slot sono occupati.
    Full,
    /// Il minimo chiesto non entra senza toccare la riserva.
    NoRoom,
}

/// Interfaccia che il layer di sandbox usa (mk/src/sandbox.rs). Grant = quota totale ora concessa.
pub trait Quota {
    fn admit(&mut self, app: u8, min: Res) -> Result<Res, QuotaError>;
    fn request(&mut self, app: u8, want: Res) -> Result<Res, QuotaError>;
    /// Restringe al minimo e restituisce la quota risultante (vuota se l'app non esiste).
    fn idle(&mut self, app: u8) -> Res;
    fn release(&mut self, app: u8);
}

/// Tick di fila sotto la metà della quota prima di restringerla.
pub const IDLE_TICKS: u8 = 4;

#[derive(Clone, Copy, Default)]
struct Slot {
    live: bool,
    min: [u32; R],
    pin: [u32; R],
    held: [u32; R],
    used: [u32; R],
    calm: u8,
}

pub struct Ledger<const N: usize> {
    total: [u32; R],
    reserve: [u32; R],
    os: [u32; R],
    apps: [Slot; N],
}

impl<const N: usize> Ledger<N> {
    /// `reserve_pct` viene stretto in 5..=10. `os` è la quota fissa del sistema.
    /// Se OS + riserva superano il totale, l'OS viene ridotto: la riserva resta.
    /// Con un solo thread la riserva di CPU è zero: sistema e app fanno a turno sullo stesso core (il timer
    /// lo ridà al sistema), e tenerlo da parte vorrebbe dire nessuna app.
    pub fn new(total: Res, reserve_pct: u8, os: Res) -> Self {
        let p = reserve_pct.clamp(5, 10) as u64;
        let t = total.arr();
        let mut reserve = t.map(|v| ((v as u64 * p + 99) / 100) as u32);
        if t[CPU] == 1 {
            reserve[CPU] = 0;
        }
        let mut o = os.arr();
        for i in 0..R {
            o[i] = o[i].min(t[i] - reserve[i]);
        }
        Self { total: t, reserve, os: o, apps: [Slot::default(); N] }
    }

    /// Libero per le app adesso (esclusi OS e riserva).
    pub fn free(&self) -> Res {
        Res::of(self.free_arr())
    }

    pub fn reserve(&self) -> Res {
        Res::of(self.reserve)
    }

    /// Quota attuale di un'app.
    pub fn held(&self, app: u8) -> Option<Res> {
        self.slot(app).map(|s| Res::of(s.held))
    }

    /// Somma delle quote delle app, per la verifica dell'invariante.
    pub fn granted(&self) -> Res {
        let mut s = [0u32; R];
        for a in self.apps.iter().filter(|a| a.live) {
            for i in 0..R {
                s[i] += a.held[i];
            }
        }
        Res::of(s)
    }

    /// Tiene `amount` pronto per l'app anche se non lo usa: non scende sotto questo valore.
    pub fn pin(&mut self, app: u8, amount: Res) -> Result<Res, QuotaError> {
        let free = self.free_arr();
        let s = self.slot_mut(app)?;
        let want = amount.arr();
        for i in 0..R {
            if want[i] > s.held[i] && want[i] - s.held[i] > free[i] {
                return Err(QuotaError::NoRoom);
            }
        }
        for i in 0..R {
            s.pin[i] = want[i];
            s.held[i] = s.held[i].max(want[i]);
        }
        Ok(Res::of(s.held))
    }

    /// Uso misurato (dal driver o dallo scheduler). Restringe dopo `IDLE_TICKS` tick sotto metà quota.
    /// `on_shrink(app, nuova_quota)` riceve ogni restringimento: il chiamante manda `Revoke`.
    pub fn tick(&mut self, mut on_shrink: impl FnMut(u8, Res)) {
        for (id, s) in self.apps.iter_mut().enumerate().filter(|(_, s)| s.live) {
            let low = (0..R).all(|i| s.used[i] as u64 * 2 <= s.held[i] as u64);
            let target = Self::target(s);
            if !low || target == s.held {
                s.calm = 0;
                continue;
            }
            s.calm += 1;
            if s.calm >= IDLE_TICKS {
                s.held = target;
                s.calm = 0;
                on_shrink(id as u8, Res::of(target));
            }
        }
    }

    pub fn report(&mut self, app: u8, used: Res) -> Result<(), QuotaError> {
        self.slot_mut(app)?.used = used.arr();
        Ok(())
    }

    /// Quota verso cui restringere: uso + 25%, mai sotto minimo e quota fissa, mai sopra l'attuale.
    fn target(s: &Slot) -> [u32; R] {
        core::array::from_fn(|i| s.used[i].saturating_add(s.used[i] / 4).max(s.min[i]).max(s.pin[i]).min(s.held[i]))
    }

    fn free_arr(&self) -> [u32; R] {
        let g = self.granted().arr();
        core::array::from_fn(|i| self.total[i] - self.reserve[i] - self.os[i] - g[i])
    }

    fn slot(&self, app: u8) -> Option<&Slot> {
        self.apps.get(app as usize).filter(|s| s.live)
    }

    fn slot_mut(&mut self, app: u8) -> Result<&mut Slot, QuotaError> {
        self.apps.get_mut(app as usize).filter(|s| s.live).ok_or(QuotaError::UnknownApp)
    }
}

impl<const N: usize> Quota for Ledger<N> {
    /// Ammette l'app con il minimo, tutto o niente. `app` è lo slot deciso dal monolite.
    fn admit(&mut self, app: u8, min: Res) -> Result<Res, QuotaError> {
        let free = self.free_arr();
        let s = self.apps.get_mut(app as usize).ok_or(QuotaError::UnknownApp)?;
        if s.live {
            return Err(QuotaError::Full);
        }
        let m = min.arr();
        if (0..R).any(|i| m[i] > free[i]) {
            return Err(QuotaError::NoRoom);
        }
        *s = Slot { live: true, min: m, held: m, ..Slot::default() };
        Ok(min)
    }

    /// `want` è la quota totale desiderata. Sopra: concede quanto entra (anche in parte).
    /// Sotto: restringe subito, mai sotto minimo e quota fissa.
    fn request(&mut self, app: u8, want: Res) -> Result<Res, QuotaError> {
        let free = self.free_arr();
        let s = self.slot_mut(app)?;
        let w = want.arr();
        for i in 0..R {
            let floor = s.min[i].max(s.pin[i]);
            s.held[i] = if w[i] > s.held[i] { s.held[i] + (w[i] - s.held[i]).min(free[i]) } else { w[i].max(floor) };
        }
        s.calm = 0;
        Ok(Res::of(s.held))
    }

    /// L'app dichiara di essere ferma: torna subito al minimo (o alla quota fissa).
    fn idle(&mut self, app: u8) -> Res {
        let Ok(s) = self.slot_mut(app) else { return Res::default() };
        s.held = core::array::from_fn(|i| s.min[i].max(s.pin[i]));
        s.used = [0; R];
        Res::of(s.held)
    }

    fn release(&mut self, app: u8) {
        if let Some(s) = self.apps.get_mut(app as usize) {
            *s = Slot::default();
        }
    }
}

impl<const N: usize> Ledger<N> {
    /// Il monolite applica un messaggio ricevuto su endpoint 0 da `from` e restituisce la risposta.
    /// Request e Release valgono solo per l'app mittente: nessuno chiede o libera la quota di altri.
    /// Usage può arrivare anche da un driver o dallo scheduler (il canale decide chi può scrivere).
    pub fn handle(&mut self, from: u8, m: crate::proto::Msg) -> Option<crate::proto::Msg> {
        use crate::proto::Msg::*;
        match m {
            Request { req, app, .. } if app != from => Some(Deny { req, app, reason: QuotaError::UnknownApp as u8 }),
            Release { app } if app != from => None,
            Request { req, app, want } => Some(match self.request(app, want) {
                Ok(got) => Grant { req, app, got },
                Err(e) => Deny { req, app, reason: e as u8 },
            }),
            Usage { app, used } => self.report(app, used).err().map(|e| Deny { req: 0, app, reason: e as u8 }),
            Release { app } => {
                self.release(app);
                None
            }
            // Grant, Revoke e Deny partono dal monolite; il guasto lo gestisce il supervisore.
            _ => None,
        }
    }
}

/// Prova all'avvio, uguale su x86-64 e ARM64, sulle risorse vere della macchina: due app sul
/// canale, crescita, concessione parziale, riserva intatta, restringimento con `Revoke`, rilascio.
pub fn selftest(total: Res) -> bool {
    use crate::bus::{Bus, MSG_BYTES};
    use crate::proto::Msg;
    // Slot 0 libero: gli id coincidono con gli endpoint del canale (0 = monolite).
    let mut l: Ledger<3> = Ledger::new(total, 10, Res::default());
    let mut bus: Bus<3, 4> = Bus::new(4);
    for (f, t) in [(1, 0), (2, 0), (0, 1), (0, 2)] {
        let _ = bus.allow(f, t);
    }
    let min = Res { cpu_threads: 0, gpu_pct: 0, ram_kb: 64, vram_kb: 0 };
    if l.admit(1, min).is_err() || l.admit(2, min).is_err() {
        return false;
    }
    let mut b = [0u8; MSG_BYTES];
    // Entrambe chiedono tutto: la prima prende il libero, la seconda il resto (zero), mai la riserva.
    for app in [1u8, 2] {
        let n = Msg::Request { req: app as u32, app, want: total }.encode(&mut b);
        let _ = bus.send(app, 0, &b[..n]);
    }
    while let Some(m) = bus.recv(0) {
        if let Some(r) = Msg::decode(m.payload()).ok().and_then(|x| l.handle(m.from, x)) {
            let n = r.encode(&mut b);
            let _ = bus.send(0, m.from, &b[..n]);
        }
    }
    let granted = matches!(bus.recv(1).map(|m| Msg::decode(m.payload())), Some(Ok(Msg::Grant { .. })));
    let no_overdraw = l.free() == Res::default() && l.reserve().arr().iter().zip(total.arr()).enumerate().all(|(i, (r, t))| t == 0 || *r > 0 || (i == CPU && t == 1));
    // La prima app usa poco: dopo IDLE_TICKS il monolite restringe e libera.
    let _ = l.report(1, min);
    let mut revoked = false;
    for _ in 0..IDLE_TICKS {
        l.tick(|app, _| revoked |= app == 1);
    }
    l.release(1);
    l.release(2);
    granted && no_overdraw && revoked && l.granted() == Res::default()
}
