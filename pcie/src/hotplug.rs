//! Hotplug nativo PCIe (PCIe Base Spec §6.7): macchina a stati di uno slot. Il kernel legge Slot
//! Status, passa qui il valore e scrive ciò che torna (bit da cancellare, nuovo Slot Control).
//!
//! - Inserimento: cambia la presenza (o il collegamento) → `Added`. Lo slot si accende.
//! - Pulsante di attenzione (QEMU `device_del`, pulsante vero sugli slot dei server): richiesta di
//!   rimozione → il monolite ferma il driver e revoca le quote, poi `power_off` spegne lo slot.
//!   Linux aspetta 5 s per un ripensamento; qui si spegne subito (**da verificare** sui PC veri).
//! - Rimozione a sorpresa (cavo Thunderbolt staccato): la presenza sparisce → `Removed`.
use crate::express::slot::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Added,
    /// Richiesta di rimozione (pulsante): il dispositivo c'è ancora.
    RemoveRequested,
    Removed,
    /// Guasto di alimentazione dello slot.
    PowerFault,
}

/// Cosa scrivere sulla porta dopo un evento.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub event: Option<Event>,
    /// Bit di Slot Status da cancellare (scrivendoli a 1).
    pub clear: u16,
    /// Nuovo Slot Control, se cambia.
    pub control: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub cap: u32,
    pub present: bool,
    /// Rimozione chiesta e non ancora conclusa.
    pub leaving: bool,
    /// La porta sa dire se il collegamento è attivo (Link Capabilities bit 20).
    dll: bool,
}

fn indicators(ctl: u16, power: u16, attn: u16) -> u16 {
    (ctl & !(C_POWER_IND | C_ATTN_IND)) | power << 8 | attn << 6
}

impl Slot {
    pub fn new(cap: u32, dll_reporting: bool, status: u16) -> Self {
        Slot { cap, present: status & S_PRESENT != 0, leaving: false, dll: dll_reporting }
    }

    /// Slot Control per ricevere gli eventi: presenza, collegamento, pulsante, interrupt.
    /// Il completamento dei comandi non genera interrupt: si attende leggendolo (`S_CMD_DONE`).
    pub fn enable(&self, ctl: u16) -> u16 {
        let mut c = (ctl & !C_CMD_EN) | C_PRESENCE_EN | C_HP_INT_EN;
        if self.cap & ATTN_BUTTON != 0 {
            c |= C_ATTN_EN;
        }
        if self.dll {
            c |= C_DLL_EN;
        }
        if self.present {
            c = self.power_on(c);
        }
        c
    }

    /// Accende lo slot e l'indicatore di alimentazione, spegne quello di attenzione.
    pub fn power_on(&self, ctl: u16) -> u16 {
        let c = if self.cap & POWER_CTL != 0 { ctl & !C_POWER_OFF } else { ctl };
        if self.cap & POWER_IND != 0 { indicators(c, IND_ON, IND_OFF) } else { c }
    }

    /// Spegne lo slot (dopo la revoca): in QEMU questo stacca davvero il dispositivo.
    pub fn power_off(&self, ctl: u16) -> u16 {
        let c = if self.cap & POWER_CTL != 0 { ctl | C_POWER_OFF } else { ctl };
        if self.cap & POWER_IND != 0 { indicators(c, IND_OFF, IND_OFF) } else { c }
    }

    /// Un passo: `status` = Slot Status letto, `link_active` = Data Link Layer Link Active.
    pub fn on_status(&mut self, status: u16, link_active: bool, ctl: u16) -> Step {
        let clear = status & S_EVENTS;
        let now = status & S_PRESENT != 0 || (self.dll && link_active);
        let mut s = Step { clear, ..Step::default() };
        if status & S_POWER_FAULT != 0 {
            s.event = Some(Event::PowerFault);
            s.control = Some(self.power_off(ctl));
            return s;
        }
        if !self.present && now {
            self.present = true;
            self.leaving = false;
            s.event = Some(Event::Added);
            let c = self.power_on(ctl);
            s.control = (c != ctl).then_some(c);
        } else if self.present && (!now || status & S_PRESENCE_CHANGED != 0) {
            // Presenza cambiata ma ancora presente: tolto e rimesso (o scambiato) tra due letture.
            // Vale come rimozione, così le finestre del vecchio non passano al nuovo; il giro dopo
            // lo vede come aggiunto.
            self.present = false;
            self.leaving = false;
            s.event = Some(Event::Removed);
        } else if self.present && status & S_ATTN != 0 && !self.leaving {
            self.leaving = true;
            s.event = Some(Event::RemoveRequested);
            if self.cap & POWER_IND != 0 {
                s.control = Some(indicators(ctl, IND_BLINK, IND_OFF));
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Slot di `pcie-root-port` in QEMU: pulsante, alimentazione, indicatori, hotplug.
    const QEMU: u32 = ATTN_BUTTON | POWER_CTL | ATTN_IND | POWER_IND | HOTPLUG;

    #[test]
    fn ciclo_completo_come_qemu() {
        let mut s = Slot::new(QEMU, true, 0);
        let ctl = s.enable(C_POWER_OFF);
        assert_eq!(ctl & (C_PRESENCE_EN | C_HP_INT_EN | C_ATTN_EN | C_DLL_EN), C_PRESENCE_EN | C_HP_INT_EN | C_ATTN_EN | C_DLL_EN);
        assert_eq!(ctl & C_CMD_EN, 0);
        // device_add: presenza cambiata, presente, collegamento su.
        let st = s.on_status(S_PRESENCE_CHANGED | S_PRESENT | S_DLL_CHANGED, true, ctl);
        assert_eq!(st.event, Some(Event::Added));
        assert_eq!(st.clear, S_PRESENCE_CHANGED | S_DLL_CHANGED);
        let on = st.control.unwrap();
        assert_eq!((on & C_POWER_OFF, (on >> 8) & 3), (0, IND_ON));
        // Stato ripetuto senza eventi: nulla.
        assert_eq!(s.on_status(S_PRESENT, true, on).event, None);
        // device_del: pulsante.
        let st = s.on_status(S_ATTN | S_PRESENT, true, on);
        assert_eq!((st.event, st.clear), (Some(Event::RemoveRequested), S_ATTN));
        assert_eq!((st.control.unwrap() >> 8) & 3, IND_BLINK);
        assert_eq!(s.on_status(S_ATTN | S_PRESENT, true, on).event, None, "una richiesta sola");
        let off = s.power_off(on);
        assert_eq!((off & C_POWER_OFF != 0, (off >> 8) & 3), (true, IND_OFF));
        // QEMU stacca: presenza sparita.
        let st = s.on_status(S_PRESENCE_CHANGED | S_DLL_CHANGED, false, off);
        assert_eq!(st.event, Some(Event::Removed));
        assert!(!s.present && !s.leaving);
    }

    #[test]
    fn scambio_tra_due_letture() {
        let mut s = Slot::new(HOTPLUG, true, S_PRESENT);
        assert_eq!(s.on_status(S_PRESENCE_CHANGED | S_PRESENT, true, 0).event, Some(Event::Removed));
        assert_eq!(s.on_status(S_PRESENT, true, 0).event, Some(Event::Added));
    }

    #[test]
    fn sorpresa_e_guasto() {
        // Slot Thunderbolt: niente pulsante né alimentazione, rimozione a sorpresa.
        let mut s = Slot::new(HOTPLUG | SURPRISE, true, S_PRESENT);
        assert!(s.present);
        assert_eq!(s.on_status(S_DLL_CHANGED, false, 0).event, Some(Event::Removed));
        // Senza riporto del collegamento conta solo la presenza.
        let mut s = Slot::new(HOTPLUG, false, 0);
        assert_eq!(s.on_status(0, true, 0).event, None);
        let st = s.on_status(S_POWER_FAULT | S_PRESENT, false, 0);
        assert_eq!(st.event, Some(Event::PowerFault));
    }
}
