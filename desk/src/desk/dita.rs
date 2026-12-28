//! Le dita sullo schermo a tocco di un computer, tradotte in ciò che fa già il mouse: un colpetto è un
//! clic, due sono un doppio clic, un dito che scorre trascina, un dito fermo mezzo secondo è il tasto
//! destro, due dita fanno scorrere. Il telefono ha anche i suoi gesti (`Desk::gesto`).
use super::*;
use crate::input::Dito;

/// Quanto può tremare un dito fermo, e quanto lontano cade il secondo di due colpetti.
const TREMA: i32 = 8;
const VICINO: i32 = 24;
/// Dito fermo che vale il tasto destro.
const LUNGO: u32 = 500;
/// Punti di dito per un passo di rotella.
const PASSO: i32 = 12;

#[derive(Clone, Copy, PartialEq, Default)]
enum Gesto {
    #[default]
    Niente,
    /// Un dito appena giù in (x, y): non si sa ancora che cosa farà.
    Forse(i32, i32, u32),
    /// Tiene premuto il sinistro.
    Trascina,
    /// Due dita: l'ultima altezza contata.
    Scorre(i32),
    /// Già fatto quel che c'era da fare: si aspetta che le dita si alzino.
    Finito,
}

#[derive(Default)]
pub(super) struct Dita {
    /// Il dito che comanda e gli altri appoggiati.
    primo: Option<u8>,
    altri: Vec<u8>,
    g: Gesto,
    /// L'ultimo colpetto: dove e quando.
    colpo: Option<(i32, i32, u32)>,
    /// Pulsanti del puntatore assoluto.
    tasti: (bool, bool),
}

impl Desk {
    fn dal_vetro(&self, x: u16, y: u16) -> (i32, i32) {
        (x as i32 * (self.w - 1) / 65535, y as i32 * (self.h - 1) / 65535)
    }

    /// Un evento dello schermo a tocco o di un puntatore assoluto.
    pub fn dito(&mut self, e: Dito) {
        self.cambiato = Some(self.now);
        self.lone = 0;
        match e {
            Dito::Giu(id, x, y) => {
                if self.dita.primo.is_some() {
                    self.dita.altri.push(id);
                    if let Gesto::Forse(_, y0, _) = self.dita.g {
                        self.dita.g = Gesto::Scorre(y0);
                    }
                    return;
                }
                let (mut x, mut y) = self.dal_vetro(x, y);
                // Il secondo colpetto non cade mai nello stesso punto: vale quello del primo.
                if let Some((a, b, _)) = self.dita.colpo.filter(|c| self.now.wrapping_sub(c.2) < 450 && (x - c.0).abs().max((y - c.1).abs()) <= VICINO) {
                    (x, y) = (a, b);
                }
                (self.dita.primo, self.dita.g) = (Some(id), Gesto::Forse(x, y, self.now));
                self.pointer(x, y);
                self.ptr_hide = true;
            }
            Dito::Muovi(id, x, y) if self.dita.primo == Some(id) => {
                let (x, y) = self.dal_vetro(x, y);
                match self.dita.g {
                    Gesto::Forse(x0, y0, _) if (x - x0).abs().max((y - y0).abs()) > TREMA => {
                        // Si trascina da dove il dito è sceso.
                        self.dita.g = Gesto::Trascina;
                        self.press(x0, y0);
                        self.pointer(x, y);
                    }
                    Gesto::Trascina => self.pointer(x, y),
                    Gesto::Scorre(y0) if (y - y0).abs() >= PASSO => {
                        let n = (y - y0) / PASSO;
                        self.dita.g = Gesto::Scorre(y0 + n * PASSO);
                        self.wheel(n);
                    }
                    _ => {}
                }
                self.ptr_hide = true;
            }
            Dito::Muovi(..) => {}
            Dito::Su(id) if self.dita.primo == Some(id) => {
                match self.dita.g {
                    Gesto::Forse(x, y, _) => {
                        self.press(x, y);
                        self.release(x, y);
                        self.dita.colpo = Some((x, y, self.now));
                    }
                    Gesto::Trascina => self.release(self.mx, self.my),
                    _ => {}
                }
                self.dita.primo = None;
                // Finché un altro dito resta giù non comincia niente di nuovo.
                self.dita.g = Gesto::Niente;
                if let Some(id) = self.dita.altri.pop() {
                    (self.dita.primo, self.dita.g) = (Some(id), Gesto::Finito);
                }
            }
            Dito::Su(id) => self.dita.altri.retain(|&a| a != id),
            Dito::Via => {
                if self.dita.g == Gesto::Trascina || self.dita.tasti.0 {
                    self.release(self.mx, self.my);
                }
                self.dita = Dita::default();
            }
            Dito::Punta { x, y, sinistro, destro, ruota } => {
                let (x, y) = self.dal_vetro(x, y);
                self.pointer(x, y);
                if (sinistro, destro) != self.dita.tasti {
                    self.dita.tasti = (sinistro, destro);
                    self.event(Event::Button { left: sinistro, right: destro, middle: false });
                }
                if ruota != 0 {
                    self.event(Event::Wheel(ruota));
                }
            }
        }
    }

    /// Un dito fermo da mezzo secondo apre il menu di quel che ha sotto.
    pub(super) fn dita_tick(&mut self) {
        if let Gesto::Forse(x, y, t) = self.dita.g {
            if self.now.wrapping_sub(t) >= LUNGO {
                self.dita.g = Gesto::Finito;
                self.right_click(x, y);
            }
        }
    }
}
