//! Le dita sullo schermo a tocco di un computer, tradotte in ciò che fa già il mouse: un colpetto è un
//! clic, due sono un doppio clic, un dito che scorre trascina, un dito fermo mezzo secondo è il tasto
//! destro, due dita fanno scorrere o, se si allargano e si stringono, ingrandiscono (Ctrl e rotella). Il telefono ha anche i suoi gesti (`Desk::gesto`).
use super::*;
use crate::input::Dito;

/// Quanto può tremare un dito fermo, e quanto lontano cade il secondo di due colpetti.
const TREMA: i32 = 8;
const VICINO: i32 = 24;
/// Dito fermo che vale il tasto destro.
const LUNGO: u32 = 500;
/// Punti di dito per un passo di rotella.
const PASSO: i32 = 12;
/// Punti di allargamento per un passo di pizzico.
const PIZZICO: i32 = 24;

#[derive(Clone, Copy, PartialEq, Default)]
enum Gesto {
    #[default]
    Niente,
    /// Un dito appena giù in (x, y): non si sa ancora che cosa farà.
    Forse(i32, i32, u32),
    /// Tiene premuto il sinistro.
    Trascina,
    /// Due dita: l'ultima altezza di mezzo contata e l'ultima distanza.
    Scorre(i32, i32),
    /// Già fatto quel che c'era da fare: si aspetta che le dita si alzino.
    Finito,
}

#[derive(Default)]
pub(super) struct Dita {
    /// Il dito che comanda e gli altri appoggiati.
    primo: Option<u8>,
    altri: Vec<u8>,
    /// Dove stanno il primo dito e il secondo (il primo degli altri).
    dove: [(i32, i32); 2],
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
        // I tasti disegnati rispondono appena toccati, anche con più dita: non sono gesti.
        match e {
            Dito::Giu(id, x, y) => {
                let (x, y) = self.dal_vetro(x, y);
                if self.tasti_giu(id, x, y) {
                    return;
                }
            }
            Dito::Su(id) if self.tasti_su(id) => return,
            _ => {}
        }
        match e {
            Dito::Giu(id, x, y) => {
                if self.dita.primo.is_some() {
                    self.dita.altri.push(id);
                    if self.dita.altri.len() == 1 {
                        self.dita.dove[1] = self.dal_vetro(x, y);
                    }
                    if let Gesto::Forse(..) = self.dita.g {
                        let (y, d) = tra(self.dita.dove);
                        self.dita.g = Gesto::Scorre(y, d);
                    }
                    return;
                }
                let (mut x, mut y) = self.dal_vetro(x, y);
                // Il secondo colpetto non cade mai nello stesso punto: vale quello del primo.
                if let Some((a, b, _)) = self.dita.colpo.filter(|c| self.now.wrapping_sub(c.2) < 450 && (x - c.0).abs().max((y - c.1).abs()) <= VICINO) {
                    (x, y) = (a, b);
                }
                (self.dita.primo, self.dita.g) = (Some(id), Gesto::Forse(x, y, self.now));
                self.dita.dove[0] = (x, y);
                self.pointer(x, y);
                self.ptr_hide = true;
            }
            Dito::Muovi(id, x, y) if self.dita.primo == Some(id) => {
                let (x, y) = self.dal_vetro(x, y);
                self.dita.dove[0] = (x, y);
                match self.dita.g {
                    Gesto::Forse(x0, y0, _) if (x - x0).abs().max((y - y0).abs()) > TREMA => {
                        // Si trascina da dove il dito è sceso.
                        self.dita.g = Gesto::Trascina;
                        self.press(x0, y0);
                        self.pointer(x, y);
                    }
                    Gesto::Trascina => self.pointer(x, y),
                    _ => {}
                }
                self.ptr_hide = true;
            }
            Dito::Muovi(id, x, y) => {
                if self.dita.altri.first() == Some(&id) {
                    self.dita.dove[1] = self.dal_vetro(x, y);
                }
            }
            Dito::Su(id) if self.dita.primo == Some(id) => {
                match self.dita.g {
                    Gesto::Forse(x, y, _) => {
                        self.press(x, y);
                        self.release(x, y);
                        self.dita.colpo = Some((x, y, self.now));
                        self.tasti_serve(x, y);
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
            Dito::Su(id) => {
                // Cambiato il secondo dito, non si confronta più con quello di prima.
                if self.dita.altri.first() == Some(&id) && matches!(self.dita.g, Gesto::Scorre(..)) {
                    self.dita.g = Gesto::Finito;
                }
                self.dita.altri.retain(|&a| a != id);
            }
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

    /// Un dito fermo da mezzo secondo apre il menu di quel che ha sotto. Le due dita si guardano qui, quando
    /// sono arrivate tutte e due.
    pub(super) fn dita_tick(&mut self) {
        match self.dita.g {
            Gesto::Forse(x, y, t) if self.now.wrapping_sub(t) >= LUNGO => {
                self.dita.g = Gesto::Finito;
                self.right_click(x, y);
            }
            Gesto::Scorre(y0, d0) => {
                let (y, d) = tra(self.dita.dove);
                let (su, apre) = (y - y0, d - d0);
                // Un dito fermo e uno che scorre resta uno scorrimento: si ingrandisce se la distanza cambia molto più dell'altezza.
                if apre.abs() >= PIZZICO && apre.abs() * 2 > su.abs() * 5 {
                    let n = apre / PIZZICO;
                    self.dita.g = Gesto::Scorre(y, d0 + n * PIZZICO);
                    let ctrl = core::mem::replace(&mut self.mods.ctrl, true);
                    self.wheel(n * 3);
                    self.mods.ctrl = ctrl;
                } else if su.abs() >= PASSO {
                    let n = su / PASSO;
                    self.dita.g = Gesto::Scorre(y0 + n * PASSO, d);
                    self.wheel(n);
                }
            }
            _ => {}
        }
    }
}

/// L'altezza di mezzo tra due dita e quanto sono lontane (senza radici: basta per vedere se cambia).
fn tra([a, b]: [(i32, i32); 2]) -> (i32, i32) {
    ((a.1 + b.1) / 2, (a.0 - b.0).abs() + (a.1 - b.1).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_dita_scorrono_o_ingrandiscono() {
        let mut d = Desk::new(1280, 800, 256);
        d.dito(Dito::Giu(1, 30000, 30000));
        d.dito(Dito::Giu(2, 36000, 30000));
        // Parallele: si scorre, la distanza resta.
        d.dito(Dito::Muovi(1, 30000, 34000));
        d.dito(Dito::Muovi(2, 36000, 34000));
        d.dita_tick();
        let Gesto::Scorre(y, via) = d.dita.g else { panic!() };
        assert!(y > 300 && via < 130);
        // Si allargano: cambia la distanza contata, l'altezza no.
        d.dito(Dito::Muovi(1, 27000, 34000));
        d.dito(Dito::Muovi(2, 39000, 34000));
        d.dita_tick();
        let Gesto::Scorre(y2, via2) = d.dita.g else { panic!() };
        assert!((y2 - y).abs() < PASSO && via2 > via + 90 && !d.mods.ctrl);
    }
}
