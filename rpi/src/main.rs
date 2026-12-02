//! Kernel di HaikuOS per Raspberry Pi 3 (BCM2837) a 64 bit, e Pi 4 con la feature `pi4`.
//! Primo passo del telefono vero: console sulla mini UART, modulo SIM7600 sulla PL011 (GPIO 14/15),
//! sensori e radio sull'I2C1 (GPIO 2/3). MMU spenta: un core, polling, nessun heap.
//! I driver dei chip sono quelli di `sim/src`, provati sull'host.
#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::fmt::Write;
use core::panic::PanicInfo;
use core::ptr::{read_volatile as rd, write_volatile as wr};

use haiku_mk as resource;
#[allow(dead_code)]
#[path = "../../sim/src/radio.rs"]
mod radio;
#[allow(dead_code)]
#[path = "../../sim/src/baseband.rs"]
mod baseband;
#[allow(dead_code)]
#[path = "../../sim/src/sim7600.rs"]
mod sim7600;
#[allow(dead_code)]
#[path = "../../sim/src/gnss.rs"]
mod gnss;
#[allow(dead_code)]
#[path = "../../sim/src/i2c.rs"]
mod i2c;
#[allow(dead_code)]
#[path = "../../sim/src/bsc.rs"]
mod bsc;
#[allow(dead_code)]
#[path = "../../sim/src/imu.rs"]
mod imu;
#[allow(dead_code)]
#[path = "../../sim/src/radio_fm.rs"]
mod radio_fm;

mod fb;

use baseband::LinkBaseband;
use haiku_strumenti::{Canale, Punto, Strumenti};
use radio::{Radio, RadioError, State};
use sim7600::{AtPort, Sim7600, Voce};

#[cfg(not(feature = "pi4"))]
const PERI: usize = 0x3F00_0000;
#[cfg(feature = "pi4")]
const PERI: usize = 0xFE00_0000;
#[cfg(not(feature = "pi4"))]
const CORE_HZ: u32 = 250_000_000;
#[cfg(feature = "pi4")]
const CORE_HZ: u32 = 500_000_000;
const GPIO: usize = PERI + 0x20_0000;
const PL011: usize = PERI + 0x20_1000;
const AUX: usize = PERI + 0x21_5000;
const BSC1: usize = PERI + 0x80_4000;

// Avvio: solo il core 0; da EL2 (firmware e QEMU) scende a EL1; FP acceso; .bss azzerata.
global_asm!(
    ".section .text.boot",
    ".global _start",
    "_start:",
    "mrs x0, mpidr_el1",
    "and x0, x0, #3",
    "cbnz x0, 9f",
    "mrs x0, CurrentEL",
    "lsr x0, x0, #2",
    "cmp x0, #2",
    "b.ne 1f",
    "mov x0, #(1 << 31)",          // HCR_EL2.RW: EL1 a 64 bit
    "msr hcr_el2, x0",
    "mov x0, #3",
    "msr cnthctl_el2, x0",         // contatore accessibile da EL1
    "msr cntvoff_el2, xzr",
    "mov x0, #0x3c5",              // EL1h, interrupt mascherati
    "msr spsr_el2, x0",
    "adr x0, 1f",
    "msr elr_el2, x0",
    "eret",
    "1:",
    "mov x0, #(3 << 20)",
    "msr cpacr_el1, x0",           // FP/SIMD a EL1
    "isb",
    "ldr x0, =__stack_top",
    "mov sp, x0",
    "ldr x0, =__bss_start",
    "ldr x1, =__bss_end",
    "2: cmp x0, x1",
    "b.hs 3f",
    "str xzr, [x0], #8",
    "b 2b",
    "3: bl kmain",
    "9: wfe",
    "b 9b",
);

fn r32(a: usize) -> u32 {
    unsafe { rd(a as *const u32) }
}
fn w32(a: usize, v: u32) {
    unsafe { wr(a as *mut u32, v) }
}

/// Funzione alternativa `alt` (0b100 = ALT0) per un pin GPIO.
fn gpio_alt(pin: usize, alt: u32) {
    let reg = GPIO + (pin / 10) * 4;
    let sh = (pin % 10) * 3;
    w32(reg, r32(reg) & !(7 << sh) | alt << sh);
}

// ---------- Console: mini UART ----------

struct Console;

impl Console {
    fn init() {
        w32(AUX + 0x04, r32(AUX + 0x04) | 1); // AUX_ENABLES: mini UART
        w32(AUX + 0x60, 0); // CNTL: fermo
        w32(AUX + 0x4C, 3); // LCR: 8 bit
        w32(AUX + 0x68, CORE_HZ / (8 * 115_200) - 1); // BAUD
        w32(AUX + 0x60, 3); // CNTL: RX e TX
    }
}

impl Write for Console {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                while r32(AUX + 0x54) & 0x20 == 0 {}
                w32(AUX + 0x40, b'\r' as u32);
            }
            while r32(AUX + 0x54) & 0x20 == 0 {}
            w32(AUX + 0x40, b as u32);
        }
        Ok(())
    }
}

macro_rules! log {
    ($($a:tt)*) => {{ let _ = writeln!(Console, $($a)*); }};
}

// ---------- Modulo telefonico: PL011 ----------

struct Pl011;

impl Pl011 {
    fn init() {
        w32(PL011 + 0x30, 0); // CR: spenta
        w32(PL011 + 0x44, 0x7FF); // ICR
        w32(PL011 + 0x24, 26); // IBRD: 48 MHz / (16 * 115200) = 26,04
        w32(PL011 + 0x28, 3); // FBRD
        w32(PL011 + 0x2C, 0x70); // LCRH: 8N1, FIFO
        w32(PL011 + 0x30, 0x301); // CR: UARTEN, TXE, RXE
    }
}

impl AtPort for Pl011 {
    fn write(&mut self, bytes: &[u8]) -> Result<(), RadioError> {
        for &b in bytes {
            let mut giri = 0u32;
            while r32(PL011 + 0x18) & (1 << 5) != 0 {
                giri += 1;
                if giri > 1_000_000 {
                    return Err(RadioError::Backend);
                }
            }
            w32(PL011, b as u32);
        }
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let mut n = 0;
        while n < buf.len() && r32(PL011 + 0x18) & (1 << 4) == 0 {
            buf[n] = r32(PL011) as u8;
            n += 1;
        }
        n
    }
}

// ---------- I2C1 ----------

struct Mm(usize);

impl bsc::Mmio for Mm {
    fn rd(&mut self, off: usize) -> u32 {
        r32(self.0 + off)
    }
    fn wr(&mut self, off: usize, v: u32) {
        w32(self.0 + off, v)
    }
}

fn ms() -> u64 {
    let (c, f): (u64, u64);
    unsafe {
        asm!("mrs {}, cntpct_el0", out(reg) c);
        asm!("mrs {}, cntfrq_el0", out(reg) f);
    }
    c * 1000 / f.max(1)
}

fn testo(b: &[u8]) -> &str {
    core::str::from_utf8(b).unwrap_or("?")
}

#[no_mangle]
extern "C" fn kmain() -> ! {
    Console::init();
    log!("HaikuOS su Raspberry Pi: avvio");
    gpio_alt(14, 0b100); // TXD0
    gpio_alt(15, 0b100); // RXD0
    gpio_alt(2, 0b100); // SDA1
    gpio_alt(3, 0b100); // SCL1
    Pl011::init();

    let mut schermo = fb::Schermo::init(PERI);
    log!("[schermo] {}", if schermo.is_some() { "480x800" } else { "assente" });
    let mut st = Strumenti::new();

    // Sensori e radio: presenti solo sulla scheda vera (in QEMU l'I2C non c'è).
    let mut bus = bsc::Bsc::new(Mm(BSC1), CORE_HZ);
    let mut imu = match imu::Icm20948::init(&mut bus, imu::ADDR) {
        Ok(s) => Some(s),
        Err(e) => {
            log!("[imu] assente ({:?})", e);
            None
        }
    };
    let mut fm = match radio_fm::Si4735::accendi(&mut bus, radio_fm::ADDR, radio_fm::Banda::Fm) {
        Ok(mut r) => {
            let mut l = [radio_fm::Stazione::default(); 16];
            let n = r.scansione(&mut bus, &mut l).unwrap_or(0);
            let mut c = [Canale::default(); 16];
            for (d, s) in c.iter_mut().zip(&l[..n]) {
                *d = Canale { freq: s.freq, rssi: s.rssi };
            }
            st.stazioni(&c[..n]);
            if let Some(s) = l[..n].iter().max_by_key(|s| s.rssi) {
                if let Ok(s) = r.sintonizza(&mut bus, s.freq) {
                    (st.freq, st.rssi) = (s.freq, s.rssi);
                }
            }
            st.radio_presente = true;
            log!("[fm] {} stazioni", n);
            Some(r)
        }
        Err(e) => {
            log!("[fm] assente ({:?})", e);
            None
        }
    };
    let mut ruotata = false;
    let mut ridisegna = true;
    let mut t_sensori = 0;

    let mut radio = Radio::new(LinkBaseband::new(Sim7600::new(Pl011)));
    log!("[modem] accensione");
    if radio.power(true).is_err() {
        log!("[modem] porta seriale ferma");
    }
    let mut stato = radio.state();
    let mut azioni_fatte = false;
    let t0 = ms();
    loop {
        // Sensori ogni 200 ms: bussola, verso dello schermo; nome RDS della stazione.
        if ms() - t_sensori > 200 {
            t_sensori = ms();
            if let Some(Ok(m)) = imu.as_mut().map(|s| s.leggi(&mut bus)) {
                st.acc = m.acc_mg;
                st.giro = m.gyro_mdps;
                st.mag = m.mag_dut;
                let r = match imu::verso(m.acc_mg) {
                    imu::Verso::OrizzontaleSinistra | imu::Verso::OrizzontaleDestra => true,
                    imu::Verso::Verticale | imu::Verso::Capovolto => false,
                    imu::Verso::Piatto => ruotata,
                };
                ridisegna |= r != ruotata || st.pagina == haiku_strumenti::Pagina::Bussola;
                ruotata = r;
            }
            if let Some(r) = fm.as_mut() {
                if r.leggi_rds(&mut bus).is_ok() {
                    if let Some(n) = r.rds.nome() {
                        ridisegna |= !st.nome_ok;
                        st.nome.copy_from_slice(n);
                        st.nome_ok = true;
                    }
                }
            }
        }
        if ridisegna {
            ridisegna = false;
            if let Some(s) = schermo.as_mut() {
                let (w, h) = if ruotata { (fb::H, fb::W) } else { (fb::W, fb::H) };
                st.disegna(&mut s.tela(ruotata), w as i32, h as i32);
                s.mostra(ruotata);
                log!("[schermo] {:?}{}", st.pagina, if st.ultimo.is_some() { " con fix" } else { "" });
            }
        }
        radio.pump();
        if radio.state() != stato {
            stato = radio.state();
            log!("[radio] {:?}", stato);
        }
        let modem = radio.backend_mut().link_mut();
        while let Some(v) = modem.poll_voce() {
            match v {
                Voce::Squillo(n) => log!("[voce] squillo da {}", testo(n.as_bytes())),
                Voce::InCorso => {
                    log!("[voce] in corso");
                    let _ = modem.audio(false, 4); // cuffie sul jack del modulo
                }
                Voce::Fine => log!("[voce] fine"),
                Voce::SmsInviato => {
                    log!("[sms] inviato");
                    if cfg!(feature = "prova-modem") {
                        let _ = modem.dial(b"+390000001");
                    }
                }
                Voce::SmsFallito => log!("[sms] fallito"),
                Voce::Sms { da, testo: t } => log!("[sms] da {}: {}", testo(da.as_bytes()), testo(t.as_bytes())),
                Voce::Dati => log!("[dati] connesso"),
                Voce::DatiFallito => log!("[dati] fallito"),
                Voce::Posizione(f) => {
                    log!("[gps] {} {} quota {:?} cm", f.lat_e7, f.lon_e7, f.quota_cm);
                    st.posizione(Punto { lat_e7: f.lat_e7, lon_e7: f.lon_e7, quota_cm: f.quota_cm, velocita_cms: f.velocita_cms, sats: f.sats });
                    ridisegna = st.pagina == haiku_strumenti::Pagina::Posizione;
                }
                Voce::Operatore { nome, codice, .. } => log!("[rete] {} {}", testo(nome.as_bytes()), testo(codice.as_bytes())),
            }
        }
        // Prova in QEMU (feature `prova-modem`): appena in rete, GPS, SMS e chiamata verso il modem finto.
        if cfg!(feature = "prova-modem") && !azioni_fatte && matches!(stato, State::Registered(_)) {
            azioni_fatte = true;
            let _ = modem.gps(true);
            let _ = modem.send_sms(b"+390000000", b"Ciao dal Raspberry Pi");
        }
        if cfg!(feature = "prova-modem") && ms() - t0 > 20_000 {
            log!("[prova] fine");
            loop {
                unsafe { asm!("wfe") };
            }
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    log!("PANIC: {}", info);
    loop {
        unsafe { asm!("wfe") };
    }
}
