//! La scrivania fuori dal kernel (docs/scrivania-fuori.md), in prova: `apps/scrivania` gira in ring 3
//! su pagine da 2 MB, disegna nel buffer di schermo mappato e chiede il resto con `int 0x80`.
use alloc::boxed::Box;
use core::arch::asm;
use haiku_desk::custodia::Disco;
use haiku_desk::servizio::Modo;
use web::http::Stream;
use haiku_desk::suono::{Cosa, Voce};
use crate::kfs::SERVIZIO;

use crate::processo::Processo;
use crate::{console, fb, rtc, timer, user};

static mut SCHERMO: Option<&'static fb::Fb> = None;
static mut PROC: Option<Processo> = None;

/// Carica e avvia il programma se QEMU lo passa (`-fw_cfg name=opt/prova/scrivania`). Se manca torna,
/// e parte la scrivania interna.
pub fn run(f: &'static fb::Fb, wheel: bool) {
    let Some((_, elf)) = crate::fwcfg::file("scrivania").into_iter().next() else { return };
    let screen = f.w as usize * f.h as usize * 4;
    match Processo::carica(0, &elf, (fb::BACK as u64, screen), &[], &[]) {
        Some(p) => {
            let stride = f.w as u64;
            let arg = f.w as u64 | (f.h as u64) << 16 | stride << 32 | (wheel as u64) << 48;
            let (cr3, entry, rsp) = (p.cr3, p.entry, p.rsp);
            // SAFETY: un thread solo, prima di partire.
            unsafe {
                *core::ptr::addr_of_mut!(SCHERMO) = Some(f);
                *core::ptr::addr_of_mut!(PROC) = Some(p);
            }
            drop(elf);
            user::run_desk(cr3, entry, rsp, arg);
            console::puts("[ERRORE] scrivania fuori dal kernel fermata\n");
        }
        None => console::puts("[ERRORE] scrivania fuori dal kernel: non si carica\n"),
    }
}

/// Byte del processo in `[va, va+len)`, visti dal kernel.
fn bytes(va: u64, len: u64) -> Option<&'static [u8]> {
    // Un testo vuoto ha un indirizzo qualsiasi.
    if len == 0 {
        return Some(&[]);
    }
    // SAFETY: scritto prima della partenza.
    unsafe { (*core::ptr::addr_of!(PROC)).as_ref()?.bytes(va, len) }
}

/// I documenti salvati, uno dopo l'altro: lunghezza del nome, dei dati, nome, dati. Torna i byte che
/// servono; scrive in `[va, va+len)` solo se ci stanno tutti.
fn docs(va: u64, len: u64) -> u64 {
    let files = crate::kfs::carta_files();
    let need: usize = files.iter().map(|(n, d)| 8 + n.len() + d.len()).sum();
    if let Some(mut out) = bytes(va, len).filter(|_| need as u64 <= len).map(|o| o.as_ptr() as *mut u8) {
        for (n, d) in &files {
            for part in [&(n.len() as u32).to_le_bytes()[..], &(d.len() as u32).to_le_bytes(), n.as_bytes(), d] {
                // SAFETY: `need <= len` byte dentro la memoria del processo, fermo in questa chiamata.
                unsafe {
                    core::ptr::copy_nonoverlapping(part.as_ptr(), out, part.len());
                    out = out.add(part.len());
                }
            }
        }
    }
    need as u64
}

/// `open(modo, percorso)`: il primo byte è il modo (0 leggi, 1 nuovo, 2 sostituisci, 3 modifica).
fn apri(va: u64, len: u64) -> Option<u64> {
    let (&m, path) = bytes(va, len.min(512))?.split_first()?;
    let modo = [Modo::Leggi, Modo::Nuovo, Modo::Sostituisci, Modo::Modifica].into_iter().nth(m as usize)?;
    let path = core::str::from_utf8(path).ok()?;
    let h = (SERVIZIO.apri)(path, modo)?;
    if modo != Modo::Leggi {
        console::puts("[scrivania] scrivo ");
        console::puts(path);
        console::puts("\n");
    }
    Some(h)
}

/// `read` (`scrivi` falso) e `write`: `args` punta a `[da, indirizzo, lunghezza]`. Torna i byte fatti.
fn pezzo(h: u64, args: u64, scrivi: bool) -> Option<u64> {
    let a = bytes(args, 24)?;
    let v = |i: usize| u64::from_le_bytes(core::array::from_fn(|k| a[8 * i + k]));
    let (off, buf) = (v(0), bytes(v(1), v(2))?);
    if scrivi {
        return (SERVIZIO.scrivi)(h, off, buf).then_some(buf.len() as u64);
    }
    // SAFETY: memoria del processo, fermo in questa chiamata; nessun altro la guarda.
    let buf = unsafe { core::slice::from_raw_parts_mut(buf.as_ptr() as *mut u8, buf.len()) };
    (SERVIZIO.leggi)(h, off, buf).map(|n| n as u64)
}

/// I suoni aperti dal processo (solo campioni: chi calcola il suono o suona dal vivo resta muto).
static mut VOCI: [Option<alloc::boxed::Box<dyn Voce>>; 8] = [const { None }; 8];

/// 0x130 apri(hz, canali), 0x131 scrivi(maniglia | campioni << 32, indirizzo), 0x132 (maniglia,
/// cosa | valore << 8): 0 posto, 1 ms, 2 vai, 3 suona, 4 vuota, 5 chiudi.
fn suono(nr: u64, a: u64, b: u64) -> Option<u64> {
    // SAFETY: un thread solo.
    let voci = unsafe { &mut *core::ptr::addr_of_mut!(VOCI) };
    if nr == 0x130 {
        let i = voci.iter().position(Option::is_none)?;
        voci[i] = Some(crate::snd::open(Cosa::Campioni(u32::try_from(a).ok()?, u8::try_from(b).ok()?))?);
        return Some(i as u64);
    }
    let posto = voci.get_mut((a & 0xffff_ffff) as usize)?;
    let v = posto.as_mut()?;
    if nr == 0x131 {
        let m = bytes(b, (a >> 32) * 4)?;
        let q: alloc::vec::Vec<i32> = m.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        v.scrivi(&q);
        return Some(0);
    }
    let x = (b >> 8) as u32;
    Some(match b & 0xff {
        0 => v.posto() as u64,
        1 => v.ms() as u64,
        2 => {
            v.vai(x);
            0
        }
        3 => {
            v.suona(x != 0);
            0
        }
        4 => v.vuota() as u64,
        _ => {
            *posto = None;
            0
        }
    })
}

/// 0x134: le porte come testo in `[a, a+b)`, torna i byte che servono.
fn porte(a: u64, b: u64) -> u64 {
    let t = haiku_desk::porte::in_testo(&(crate::snd::PORTS.porte)());
    if let Some(m) = bytes(a, t.len() as u64).filter(|_| t.len() as u64 <= b) {
        // SAFETY: memoria del processo, fermo in questa chiamata.
        unsafe { core::ptr::copy_nonoverlapping(t.as_ptr(), m.as_ptr() as *mut u8, t.len()) };
    }
    t.len() as u64
}

/// 0x135: `[a, a+len)` è `numero\tscheda`, vuoto = fa il motore; `b` bit 32 = ingresso.
fn scegli(a: u64, b: u64) {
    let t = bytes(a, (b & 0xffff_ffff).min(256)).and_then(|t| core::str::from_utf8(t).ok()).unwrap_or("");
    let s = t.split_once('\t').and_then(|(n, s)| Some((s.into(), n.parse().ok()?)));
    (crate::snd::PORTS.scegli)(b >> 32 != 0, s.as_ref());
}

/// Le connessioni aperte dal processo. La rete resta nel kernel finché non è un servizio a sé.
static mut RETE: [Option<Box<dyn Stream>>; 16] = [const { None }; 16];

/// TCP e TLS vogliono più pila dei 16 KB di una trappola: se la prestano da qui.
#[repr(align(16))]
struct Pila([u8; 256 << 10]);
static mut PILA: Pila = Pila([0; 256 << 10]);

fn su_pila<F: FnMut()>(mut f: F) {
    extern "C" fn salta<F: FnMut()>(f: &mut F) {
        f()
    }
    // SAFETY: un thread solo e nessuna chiamata dentro l'altra; `r12` si salva per la chiamata.
    unsafe {
        let top = core::ptr::addr_of!(PILA) as u64 + size_of::<Pila>() as u64;
        // Interrupt accesi, come nella scrivania interna: la rete conta sul timer e sulle schede.
        asm!("mov r12, rsp", "mov rsp, {top}", "sti", "call {f}", "cli", "mov rsp, r12",
            top = in(reg) top, f = sym salta::<F>, in("rdi") &mut f, out("r12") _, clobber_abi("C"));
    }
}

/// 0x138 apri(«chi\thost\tporta\ttls»), 0x139 scrivi e 0x13A leggi (maniglia | byte << 32, indirizzo),
/// 0x13B chiudi, 0x13C è HTTP/2?
fn rete(nr: u64, a: u64, b: u64) -> Option<u64> {
    // SAFETY: un thread solo.
    let flussi = unsafe { &mut *core::ptr::addr_of_mut!(RETE) };
    if nr == 0x138 {
        let i = flussi.iter().position(Option::is_none)?;
        let mut c = core::str::from_utf8(bytes(a, b.min(512))?).ok()?.split('\t');
        let (chi, host, porta, tls) = (c.next()?, c.next()?, c.next()?.parse().ok()?, c.next()? == "1");
        flussi[i] = Some(crate::netio::desk_connect(chi, host, porta, tls).ok()?);
        return Some(i as u64);
    }
    let posto = flussi.get_mut((a & 0xffff_ffff) as usize)?;
    let s = posto.as_mut()?;
    match nr {
        0x139 => s.write_all(bytes(b, a >> 32)?).ok().map(|()| 0),
        0x13A => {
            let m = bytes(b, a >> 32)?;
            // SAFETY: memoria del processo, fermo in questa chiamata; nessun altro la guarda.
            s.read(unsafe { core::slice::from_raw_parts_mut(m.as_ptr() as *mut u8, m.len()) }).ok().map(|n| n as u64)
        }
        0x13B => {
            *posto = None;
            Some(0)
        }
        _ => Some(u64::from(s.alpn() == Some(b"h2"))),
    }
}

/// Richiesta `File` di un'app, tra la domanda della misura (0x156) e la copia (0x157).
static mut RICHIESTA: alloc::vec::Vec<u8> = alloc::vec::Vec::new();

/// Gli `N` numeri che il processo ha messo a `va`.
fn numeri<const N: usize>(va: u64) -> Option<[u64; N]> {
    let m = bytes(va, 8 * N as u64)?;
    Some(core::array::from_fn(|i| u64::from_le_bytes(core::array::from_fn(|k| m[8 * i + k]))))
}

/// Byte del processo, da scrivere.
fn scrivibili(va: u64, len: u64) -> Option<&'static mut [u8]> {
    let m = bytes(va, len)?;
    // SAFETY: memoria del processo, fermo in questa chiamata; nessun altro la guarda.
    Some(unsafe { core::slice::from_raw_parts_mut(m.as_ptr() as *mut u8, m.len()) })
}

/// Le app isolate chieste dalla scrivania fuori (`haiku_desk::apps::iso::Hooks`): 0x150 fotogramma
/// `[prog, permessi, ridotta, indirizzo, byte]`, 0x151 permessi chiesti, 0x152 tasto, 0x153 chiudi,
/// 0x154 ha tasti non letti, 0x155 numero della bitmap, 0x156/0x157 richiesta `File`, 0x158 risposta
/// (programma | byte << 32, indirizzo o 0), 0x159 bitmap `[prog, indirizzo, pixel, larghezza, altezza, riga, numero]`.
fn app(nr: u64, a: u64, b: u64) -> Option<u64> {
    let prog = a as u8;
    Some(match nr {
        0x150 => {
            let [prog, allow, bg, va, len] = numeri(a)?;
            u64::from(user::iso_frame(prog as u8, allow as u32, bg != 0, scrivibili(va, len)?))
        }
        0x151 => user::iso_wants(prog) as u64,
        0x152 => u64::from(user::iso_key(prog, b as u32)),
        0x153 => {
            user::iso_close(prog);
            0
        }
        0x154 => u64::from(user::iso_deaf(prog)),
        0x155 => user::iso_seq(prog)? as u64,
        0x156 => {
            let (op, h, off, d) = user::iso_req(prog)?;
            let t = [&[op][..], &h.to_le_bytes(), &off.to_le_bytes(), &d].concat();
            let n = t.len() as u64;
            // SAFETY: un thread solo.
            unsafe { *core::ptr::addr_of_mut!(RICHIESTA) = t };
            n
        }
        0x157 => {
            // SAFETY: un thread solo.
            let t = core::mem::take(unsafe { &mut *core::ptr::addr_of_mut!(RICHIESTA) });
            scrivibili(a, t.len() as u64).filter(|_| t.len() as u64 <= b)?.copy_from_slice(&t);
            0
        }
        0x158 => {
            let r = if b == 0 { None } else { Some(bytes(b, a >> 32)?) };
            user::iso_answer(prog, r);
            0
        }
        _ => {
            let [prog, va, cap] = numeri(a)?;
            let mut misure = [0u64; 4];
            let c_e = user::iso_surface(prog as u8, &mut |px, w, h, riga, seq| {
                misure = [w as u64, h as u64, riga as u64, seq as u64];
                let n = riga * h as usize;
                if let Some(m) = scrivibili(va, 4 * n as u64).filter(|_| n <= px.len() && n as u64 <= cap) {
                    for (d, p) in m.chunks_exact_mut(4).zip(px) {
                        d.copy_from_slice(&p.to_le_bytes());
                    }
                }
            });
            let out = scrivibili(a + 24, 32)?;
            for (d, v) in out.chunks_exact_mut(8).zip(misure) {
                d.copy_from_slice(&v.to_le_bytes());
            }
            u64::from(c_e)
        }
    })
}

/// 0x13D: stato di rete e VPN come testo in `[a, a+b)`, torna i byte che servono.
fn stato_rete(a: u64, b: u64) -> u64 {
    let t = haiku_desk::net::in_testo(&crate::netio::desk_stato(), &crate::netio::desk_fusione(), &crate::nicpci::senza_driver(), crate::vpn::stato());
    if let Some(m) = scrivibili(a, t.len() as u64).filter(|_| t.len() as u64 <= b) {
        m.copy_from_slice(t.as_bytes());
    }
    t.len() as u64
}

/// 0x106: batteria in % (255 = nessuna), bit 8 sa dormire, bit 9 coperchio noto, bit 10 aperto.
fn alimentazione() -> u64 {
    crate::mac::lid();
    let carica = crate::battery::status().first().map_or(255, |b| b.percent as u64);
    let lid = crate::battery::lid_open().map_or(0, |a| 0x200 | (a as u64) << 10);
    carica | (crate::acpi::can_suspend().is_some() as u64) << 8 | lid
}

/// 0x107: 0 spegni, 1 riavvia, 2 sospendi (vero dopo il risveglio). La scrivania ha già salvato.
fn alimenta(cosa: u64) -> u64 {
    match cosa {
        0 => {
            crate::acpi::poweroff();
            0
        }
        1 => {
            crate::acpi::reboot();
            0
        }
        _ => {
            let mut fatto = false;
            su_pila(|| fatto = crate::acpi::suspend());
            user::arma_scrivania();
            u64::from(fatto)
        }
    }
}

/// 0x13E `[cosa, p1, byte1, p2, byte2]`: la casa di chi usa il computer per `haiku_desk::custodia`. 0 di chi è,
/// 1 elenco, 2 leggi i primi `byte2`, 3 scrivi, 4 cartella, 5 sposta, 6 togli, 7 numero, 8 file intero `byte2`,
/// 9 cerca fra i cancellati, 10 i prossimi della ricerca `byte2`, 11 rimetti dalla copia `byte2` (con il bit 32: perché no).
/// Testi e byte si ritirano con la 0x157, e la chiamata ne torna la misura.
fn casa(a: u64) -> Option<u64> {
    let [cosa, p1, l1, p2, l2] = numeri(a)?;
    let uno = core::str::from_utf8(bytes(p1, l1.min(1024))?).ok()?;
    let mut d = crate::kfs::CasaDisco;
    let t = match cosa {
        0 => d.casa().into_bytes(),
        1 => {
            let mut t = alloc::vec::Vec::new();
            for v in d.lista(uno) {
                t.extend_from_slice(&v.size.to_le_bytes());
                t.extend_from_slice(&v.mtime.to_le_bytes());
                t.push(v.cartella as u8);
                t.extend_from_slice(&(v.rel.len() as u16).to_le_bytes());
                t.extend_from_slice(v.rel.as_bytes());
            }
            t
        }
        2 => d.leggi(uno, l2 as usize)?,
        3 => return d.scrivi(uno, bytes(p2, l2)?).then_some(0),
        4 => return d.cartella(uno).then_some(0),
        5 => return d.sposta(uno, core::str::from_utf8(bytes(p2, l2.min(1024))?).ok()?).then_some(0),
        6 => return d.togli(uno).then_some(0),
        7 => return Some(d.numero(uno)),
        9 => return d.cerca_cancellati(uno),
        10 => haiku_desk::custodia::in_byte(&d.cancellati(l2)?),
        11 => return Some(d.rimetti(uno, l2).map_or_else(|e| 1 << 32 | haiku_desk::custodia::PERCHE.iter().position(|p| *p == e).unwrap_or(0) as u64, u64::from)),
        _ => crate::kfs::casa_leggi(l2).ok()?,
    };
    let n = t.len() as u64;
    // SAFETY: un thread solo.
    unsafe { *core::ptr::addr_of_mut!(RICHIESTA) = t };
    Some(n)
}

/// Le chiamate del processo (gli stessi numeri in `apps/scrivania`). Arriva con gli interrupt spenti.
pub fn call(nr: u64, a: u64, b: u64) -> u64 {
    match nr {
        // Un byte di tastiera o mouse (bit 8 = mouse), o niente.
        0x100 => crate::input::byte().map_or(u64::MAX, |(v, mouse)| v as u64 | (mouse as u64) << 8),
        0x101 => timer::now_us(),
        0x102 => {
            let (y, mo, d, h, mi, s) = rtc::datetime();
            (y as u64) << 40 | (mo as u64) << 32 | (d as u64) << 24 | (h as u64) << 16 | (mi as u64) << 8 | s as u64
        }
        0x103 => {
            let v = |n: u32| (a >> n & 0xffff) as i32;
            // SAFETY: scritto prima della partenza.
            if let Some(f) = unsafe { *core::ptr::addr_of!(SCHERMO) } {
                let (x, y) = (v(0).min(f.w), v(16).min(f.h));
                f.flush_rect(x, y, v(32).min(f.w - x), v(48).min(f.h - y));
                // Il processo torna subito a disegnare nello stesso buffer: la scheda deve averlo letto.
                crate::gpus::sync();
            }
            0
        }
        // Niente da fare: il lavoro periodico del kernel, poi CPU ferma fino al prossimo tick.
        0x104 => {
            crate::snd::poll();
            crate::nic::poll_all();
            crate::pcie::poll();
            // Un turno di un'app può girare qui: serve più pila, e dopo si torna alle proprie tabelle.
            su_pila(crate::cpumk::organize);
            user::arma_scrivania();
            crate::unimem::idle();
            // SAFETY: il timer è attivo; l'interrupt in ring 0 torna qui.
            unsafe { core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack)) };
            0
        }
        0x105 => {
            if let Some(t) = bytes(a, b.min(512)).and_then(|t| core::str::from_utf8(t).ok()) {
                console::puts(t);
            }
            0
        }
        0x106 => alimentazione(),
        0x107 => alimenta(a),
        0x110 => docs(a, b),
        // Servizio dei file a pezzi (docs/servizio-file.md). Errore = `u64::MAX`.
        0x120 => apri(a, b).unwrap_or(u64::MAX),
        0x121 => pezzo(a, b, false).unwrap_or(u64::MAX),
        0x122 => pezzo(a, b, true).unwrap_or(u64::MAX),
        0x123 => u64::from((SERVIZIO.chiudi)(a, b != 0)),
        0x124 => (SERVIZIO.misura)(a).unwrap_or(u64::MAX),
        0x130..=0x132 => suono(nr, a, b).unwrap_or(u64::MAX),
        0x133 => {
            crate::snd::volume(a.min(100) as i32);
            0
        }
        0x134 => porte(a, b),
        0x13D => stato_rete(a, b),
        0x13E => {
            let mut r = None;
            su_pila(|| r = casa(a));
            r.unwrap_or(u64::MAX)
        }
        0x150..=0x159 => {
            let mut r = None;
            su_pila(|| r = app(nr, a, b));
            user::arma_scrivania();
            r.unwrap_or(u64::MAX)
        }
        0x138..=0x13C => {
            let mut r = None;
            su_pila(|| r = rete(nr, a, b));
            r.unwrap_or(u64::MAX)
        }
        0x135 => {
            scegli(a, b);
            0
        }
        _ => u64::MAX,
    }
}
