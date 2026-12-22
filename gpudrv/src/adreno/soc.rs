//! Corrente e orologi della GPU nell'APQ8064, il chip del Nexus 7 2013. Registri, valori e ordine, non
//! codice, da Linux (`drivers/clk/qcom/mmcc-msm8960.c`, GPL-2.0) e dal kernel Android di quei tablet
//! (`arch/arm/mach-msm/{clock-8960,footswitch-8x60}.c`, GPL-2.0).
//!
//! La GPU va a 128 MHz: di più vorrebbe una tensione più alta, che si chiede a un altro processore.

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;

use super::chip::Hw;
use super::Regs;

/// Chi accende il chip intero, e chi la parte grafica.
const GCC: u32 = 0x0090_0000;
const MMCC: u32 = 0x0400_0000;

/// L'interruttore della corrente: acceso, uscite bloccate, ricorda qualcosa anche da spento.
const SWITCH: u32 = MMCC + 0x188;
const ON: u32 = 1 << 8;
const CLAMP: u32 = 1 << 5;
const RETAIN: u32 = 1 << 9;

/// L'orologio della GPU: chi lo accende e quale dei suoi due banchi usa, e da dove prendono il passo.
const CORE: u32 = MMCC + 0x80;
const BRANCH: u32 = 1;
const ROOT: u32 = 1 << 2;
const BANK: u32 = 1 << 11;
const SOURCE: u32 = MMCC + 0x8c;
const CORE_STILL: (u32, u32) = (0x1c8, 4);

/// Una frequenza: sorgente, e per quanto si divide. Il quarzo a 27 MHz è la 0, i 384 MHz del chip la 2.
const RESET: (u32, u32) = (0, 15);
const REST: (u32, u32) = (0, 1);
const WORK: (u32, u32) = (2, 3);
/// Picosecondi di un giro mentre lavora.
pub const TICK_PS: u32 = 7813;

/// Gli altri orologi: i registri della GPU, la sua strada per la RAM, la memoria interna della parte
/// grafica, i registri della protezione. Di ognuno il bit che lo accende, quello che lo lascia fermare da
/// solo, quello che dice se è fermo.
const CLOCKS: [[(u32, u32); 3]; 4] = [
    [(0x08, 3), (0x38, 27), (0x1dc, 4)],
    [(0x244, 25), (0x244, 24), (0x240, 30)],
    [(0x08, 6), (0x38, 12), (0x1dc, 10)],
    [(0x08, 15), (0x08, 26), (0x1dc, 22)],
];

/// I bit che tengono ferma una parte: la strada per la RAM, i registri, il motore; poi la protezione, che
/// non si ferma mai.
const RESETS: [(u32, u32); 4] = [(0x208, 17), (0x20c, 10), (0x210, 12), (0x20c, 31)];

impl<H: Host, R: Regs> Hw<H, R> {
    /// Dà corrente alla GPU e la fa ricominciare da capo, qualunque cosa stesse facendo.
    pub fn power(&mut self) -> Result<(), Error> {
        // Tutta la corrente dopo 31 giri.
        self.set(SWITCH, RETAIN, ON | 31);
        self.pause(1);
        // La sorgente a 384 MHz: la usa tutto il chip, noi diciamo che serve.
        self.set(GCC + 0x34c0, 0, 1 << 8);
        let mut run = self.until(1000, |h| h.io.r32(GCC + 0x3158) >> 16 & 1 == 1);
        // Da fermo, e piano: chi è tenuto fermo deve accorgersene. La memoria interna non si perde mai.
        self.set(CORE, 0xe0ff_0010 | ROOT | BRANCH, 0xc0ff_0000);
        self.clock(RESET);
        self.set(CORE, 0, ROOT);
        self.set(CORE, 0, BRANCH);
        for [on, auto, _] in CLOCKS {
            self.set(MMCC + auto.0, 1 << auto.1, 0);
            self.set(MMCC + on.0, 0, 1 << on.1);
        }
        for (at, bit) in CLOCKS.map(|c| c[2]).into_iter().chain([CORE_STILL]) {
            run &= self.until(1000, |h| h.io.r32(MMCC + at) >> bit & 1 == 0);
        }
        // Toccare i registri di una parte senza orologio ferma anche la CPU, per sempre.
        if !run {
            let [a, b, c] = [0x1c8, 0x1dc, 0x240].map(|r| self.io.r32(MMCC + r));
            self.io.note(format_args!("un orologio non parte: {a:#x} {b:#x} {c:#x}"));
            return Err(Error::Lost);
        }
        self.hold();
        self.pause(10);
        self.set(SWITCH, CLAMP, 0);
        for (at, bit) in RESETS.into_iter().rev() {
            self.set(MMCC + at, 1 << bit, 0);
        }
        self.clock(WORK);
        self.pause(30);
        Ok(())
    }

    /// Tiene ferma la GPU.
    pub fn hold(&mut self) {
        for (at, bit) in RESETS.into_iter().take(3) {
            self.set(MMCC + at, 0, 1 << bit);
        }
    }

    pub fn speed(&mut self, fast: bool) {
        self.clock(if fast { WORK } else { REST });
    }

    /// Prepara il banco che non è in uso e poi li scambia. Da spenti non si scambiano: si prepara quello in
    /// uso.
    fn clock(&mut self, (from, n): (u32, u32)) {
        let core = self.io.r32(CORE);
        let on = core & ROOT > 0;
        // Del banco: chi ne azzera il contatore, dove vanno la divisione e la sorgente, il contatore acceso
        // e il suo modo, il registro della divisione.
        let (zero, div, source, count, md) = match (core & BANK > 0) == on {
            true => (23, 18, 3, 8, 0x84),
            false => (22, 14, 0, 5, 0x88),
        };
        // Uno su `n`; se `n` è uno il contatore non serve.
        let (one, less, how) = if n > 1 { (1 << 4 | !n & 15, !(n - 1) & 15, 5) } else { (0, 0, 0) };
        let ns = self.io.r32(SOURCE) & !(15 << div | 7 << source) | 1 << zero;
        self.io.w32(SOURCE, ns);
        self.io.w32(MMCC + md, one);
        let ns = ns | less << div | from << source;
        self.io.w32(SOURCE, ns);
        let core = core & !(7 << count) | how << count;
        self.io.w32(CORE, core);
        self.io.w32(SOURCE, ns & !(1 << zero));
        if on {
            self.io.w32(CORE, core ^ BANK);
        }
    }
}
