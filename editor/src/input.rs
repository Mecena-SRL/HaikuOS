//! Input a bitset: 16 tasti logici, con pressione, rilascio e tenuto per frame. Senza heap.

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Keys {
    now: u16,
    prev: u16,
}

impl Keys {
    /// Aggiorna lo stato del tasto `bit` (0..16).
    pub fn set(&mut self, bit: u8, down: bool) {
        let m = 1u16 << (bit & 15);
        if down {
            self.now |= m;
        } else {
            self.now &= !m;
        }
    }

    /// Premuto in questo frame.
    pub fn pressed(&self, bit: u8) -> bool {
        let m = 1u16 << (bit & 15);
        self.now & m != 0 && self.prev & m == 0
    }

    /// Rilasciato in questo frame.
    pub fn released(&self, bit: u8) -> bool {
        let m = 1u16 << (bit & 15);
        self.now & m == 0 && self.prev & m != 0
    }

    /// Tenuto premuto.
    pub fn held(&self, bit: u8) -> bool {
        self.now & (1u16 << (bit & 15)) != 0
    }

    /// Da chiamare una volta a fine frame.
    pub fn end_frame(&mut self) {
        self.prev = self.now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressed_held_released() {
        let mut k = Keys::default();
        k.set(3, true);
        assert!(k.pressed(3) && k.held(3) && !k.released(3));
        k.end_frame();
        assert!(!k.pressed(3) && k.held(3));
        k.set(3, false);
        assert!(k.released(3) && !k.held(3));
    }
}
