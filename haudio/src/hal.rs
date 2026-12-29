//! Contratto dei driver audio: ogni scheda, interna o esterna, è un gruppo di porte. Una porta aperta
//! è un anello di fotogrammi che la scheda legge (uscita) o scrive (ingresso) al suo passo, e una
//! posizione che cresce e basta. Il motore non sa altro; il driver non sa di chi è il suono.

use crate::fmt::Fmt;
use crate::midi::Msg;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// La porta non esiste o non fa ciò che si chiede.
    Unsupported,
    /// La scheda non risponde.
    Lost,
    /// Memoria, o troppi suoni per questa app.
    NoSpace,
}

/// Che cosa c'è attaccato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Speaker,
    Headphones,
    Line,
    /// Digitale: ottica o coassiale.
    Digital,
    Hdmi,
    Mic,
    Usb,
    Bluetooth,
    Virtual,
}

impl Kind {
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Speaker => "altoparlanti",
            Kind::Headphones => "cuffie",
            Kind::Line => "linea",
            Kind::Digital => "digitale",
            Kind::Hdmi => "HDMI",
            Kind::Mic => "microfono",
            Kind::Usb => "USB",
            Kind::Bluetooth => "Bluetooth",
            Kind::Virtual => "virtuale",
        }
    }
}

/// Frequenze che hanno un bit in `Port::rates`.
pub const RATES: [u32; 16] =
    [8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 64_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000, 705_600, 768_000];

/// La maschera di queste frequenze (quelle che `RATES` non ha si saltano).
pub fn rates(hz: &[u32]) -> u16 {
    RATES.iter().enumerate().filter(|(_, r)| hz.contains(r)).fold(0, |m, (i, _)| m | 1 << i)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub rate: u32,
    pub ch: u8,
    pub fmt: Fmt,
}

impl Config {
    pub const fn new(rate: u32, ch: u8, fmt: Fmt) -> Config {
        Config { rate, ch, fmt }
    }
    /// Byte per fotogramma.
    pub const fn frame(&self) -> usize {
        self.ch as usize * self.fmt.bytes()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Port {
    pub input: bool,
    pub kind: Kind,
    /// Canali: il massimo, e un bit per ogni numero permesso (bit 0 = mono).
    pub ch: u32,
    /// Uscite numerate, da studio: non si sa a che cosa siano collegate. Se no l'ordine è quello di `Link`.
    pub loose: bool,
    /// Bit di `RATES`.
    pub rates: u16,
    /// Bit di `Fmt::bit`.
    pub fmts: u8,
    /// Qualcosa è collegato (vero anche se la porta non sa dirlo).
    pub plugged: bool,
    /// Fotogrammi che la scheda tiene in pancia oltre la posizione che dichiara.
    pub fifo: u16,
}

impl Port {
    /// La configurazione permessa più vicina a `want`: mai meno qualità se si può evitare.
    pub fn fit(&self, want: Config) -> Option<Config> {
        let has = |i: usize| self.rates >> i & 1 != 0;
        let all = || (0..RATES.len()).filter(|&i| has(i)).map(|i| RATES[i]);
        // La stessa frequenza, poi la più piccola della stessa famiglia o comunque più alta, poi la massima.
        let rate = all()
            .find(|&r| r == want.rate)
            .or_else(|| all().find(|&r| r > want.rate && r % want.rate == 0))
            .or_else(|| all().find(|&r| r > want.rate))
            .or_else(|| all().next_back())?;
        let ch = (want.ch.max(1) as u32..=32).find(|c| self.ch >> (c - 1) & 1 != 0).or_else(|| self.ch.checked_ilog2().map(|b| b + 1))? as u8;
        let ok = |f: &Fmt| self.fmts & f.bit() != 0;
        let fmt = Fmt::ALL
            .into_iter()
            .filter(ok)
            .filter(|f| f.bits() >= want.fmt.bits())
            .min_by_key(|f| (*f != want.fmt, f.bits(), f.bytes()))
            .or_else(|| Fmt::ALL.into_iter().filter(ok).max_by_key(|f| f.bits()))?;
        Some(Config { rate, ch, fmt })
    }
}

/// RAM contigua, azzerata e allineata alla pagina, che la scheda vede a `bus`. La prende e la rende
/// solo `Bus`.
#[derive(Debug)]
pub struct Mem {
    pub at: usize,
    pub bus: u64,
    pub len: usize,
}

impl Mem {
    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: `Bus::dma` dà memoria valida di chi tiene questo valore.
        unsafe { core::slice::from_raw_parts_mut(self.at as *mut u8, self.len) }
    }
    /// Parola da 32 bit scritta o letta anche dalla scheda.
    pub fn put(&mut self, off: usize, v: u32) {
        assert!(off + 4 <= self.len);
        // SAFETY: dentro la memoria, allineata come chiede chi la usa.
        unsafe { ((self.at + off) as *mut u32).write_volatile(v) }
    }
    pub fn get(&self, off: usize) -> u32 {
        assert!(off + 4 <= self.len);
        // SAFETY: come `put`.
        unsafe { ((self.at + off) as *const u32).read_volatile() }
    }
}

/// Ciò che un driver chiede al kernel: registri (`size` 1, 2 o 4 byte), memoria e orologio.
pub trait Bus: Send {
    fn read(&self, off: usize, size: u8) -> u32;
    fn write(&self, off: usize, size: u8, v: u32);
    fn dma(&mut self, bytes: usize) -> Option<Mem>;
    fn free(&mut self, m: Mem);
    fn now_us(&self) -> u64;
}

/// Conta i byte di un anello che gira, dal punto in cui si trova la scheda.
#[derive(Default)]
pub struct Lap {
    last: usize,
    total: u64,
}

impl Lap {
    /// La scheda è a `now` su `size`: byte passati in tutto. Un passo indietro (letto mentre girava)
    /// non conta.
    pub fn go(&mut self, now: usize, size: usize) -> u64 {
        let step = (now % size + size - self.last) % size;
        if step < size / 4 * 3 {
            (self.last, self.total) = (now % size, self.total + step as u64);
        }
        self.total
    }
}

/// Aspetta che `ok` sia vero, al massimo `us` microsecondi. Mai dal giro del motore.
pub fn wait(b: &dyn Bus, us: u64, ok: impl Fn(&dyn Bus) -> bool) -> bool {
    let end = b.now_us() + us;
    loop {
        if ok(b) {
            return true;
        }
        if b.now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Una scheda. `pos`, `ring` e `commit` si chiamano dal giro del motore, dentro l'interrupt: poche
/// letture di registri, niente attese, niente memoria. Il resto dal ciclo principale.
pub trait Card: Send {
    fn name(&self) -> &str;

    fn ports(&self) -> &[Port];

    /// La configurazione più vicina a `want`. Da rifare per chi non ha tutte le combinazioni.
    fn fit(&self, port: usize, want: Config) -> Option<Config> {
        self.ports().get(port)?.fit(want)
    }

    /// Apre la porta con una configurazione uscita da `fit` e parte: l'uscita suona silenzio.
    fn open(&mut self, port: usize, c: Config) -> Result<(), Error>;

    fn close(&mut self, port: usize);

    /// L'anello intero: un numero esatto di fotogrammi, da 20 ms in su.
    fn ring(&mut self, port: usize) -> &mut [u8];

    /// Fotogrammi passati dall'apertura. Non torna mai indietro.
    fn pos(&mut self, port: usize) -> Result<u64, Error>;

    /// Uscita: l'anello è pronto fino al fotogramma `upto` escluso. Ingresso: letto fino a `upto`.
    fn commit(&mut self, _port: usize, _upto: u64) {}

    /// Quanto passa ancora, in µs, dopo che la scheda ha preso un fotogramma: chi tiene la bocca a tempo col suono
    /// ne tiene conto, ma il motore non deve scrivere più avanti (al contrario di `Port::fifo`).
    fn after(&self, _port: usize) -> u32 {
        0
    }

    /// L'uscita ha un volume suo, che segue quello del computer: il motore non abbassa niente.
    fn own_volume(&self, _port: usize) -> bool {
        false
    }

    /// Un microfono nudo, senza niente che lo pulisca: il motore toglie ciò che sta sotto la voce e lo alza di 20 dB.
    fn raw_mic(&self, _port: usize) -> bool {
        false
    }

    /// Le prese MIDI: vero per quelle da cui arriva (tastiere), falso per quelle dove si manda.
    fn keys(&self) -> &[bool] {
        &[]
    }

    /// Prossimo messaggio MIDI arrivato, con la sua presa. Ogni giro si chiama finché non ce ne sono più.
    fn hear(&mut self) -> Option<(u8, Msg)> {
        None
    }

    /// Manda un messaggio da una presa, prima di `hear` dello stesso giro. Falso: coda piena, si riprova.
    fn say(&mut self, _key: u8, _m: Msg) -> bool {
        true
    }

    /// Vero: adesso può non avere porte, ma gliene possono nascere (chip che si presentano dopo). Il posto è suo.
    fn late(&self) -> bool {
        false
    }

    /// Falso: la scheda è stata staccata. Il motore la chiude e la toglie.
    fn alive(&self) -> bool {
        true
    }

    /// La macchina si è svegliata: la scheda va riaccesa. Le porte aperte le riapre il motore.
    fn wake(&mut self) {}

    /// Lavoro lento (prese collegate, dispositivi tolti). Vero se le porte sono cambiate.
    fn poll(&mut self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_configurazione_piu_vicina() {
        let p = Port { input: false, kind: Kind::Line, ch: 0b1000_1010, loose: false, rates: rates(&[44_100, 48_000, 96_000]), fmts: Fmt::S16.bit() | Fmt::S32.bit(), plugged: true, fifo: 0 };
        let c = Config::new;
        for (want, got) in [
            (c(44_100, 2, Fmt::S16), c(44_100, 2, Fmt::S16)),
            (c(22_050, 1, Fmt::U8), c(44_100, 2, Fmt::S16)),
            (c(8_000, 3, Fmt::F32), c(48_000, 4, Fmt::S32)),
            (c(88_200, 6, Fmt::S24), c(96_000, 8, Fmt::S32)),
            (c(192_000, 16, Fmt::F64), c(96_000, 8, Fmt::S32)),
        ] {
            assert_eq!(p.fit(want), Some(got), "{want:?}");
        }
        assert_eq!(Port { rates: 0, ..p }.fit(c(48_000, 2, Fmt::S16)), None);
    }
}
