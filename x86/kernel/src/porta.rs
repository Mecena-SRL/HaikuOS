use haiku_net::MTU as FRAME_MAX;

/// Una scheda: invio e ricezione di frame Ethernet.
pub trait Port {
    fn name(&self) -> &'static str;
    fn mac(&self) -> [u8; 6];
    fn tx(&mut self, frame: &[u8]) -> bool;
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize>;
    /// Manda gli interrupt di ricezione al core `apic` con vettore `vec` (MSI/MSI-X). Falso se la
    /// scheda non lo sa fare: allora la sveglia resta il timer.
    fn route_irq(&mut self, _apic: u32, _vec: u8) -> bool {
        false
    }
    /// Tunnel: il server risponde.
    fn ready(&self) -> bool {
        true
    }
    /// Pacchetti IP nudi, senza Ethernet (tunnel).
    fn ip_only(&self) -> bool {
        false
    }
    /// Byte ricevuti e mandati, da chi li conta.
    fn byte(&self) -> [u64; 2] {
        [0; 2]
    }
}
