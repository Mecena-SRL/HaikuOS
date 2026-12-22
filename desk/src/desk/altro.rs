//! L'altro schermo, quello che guardano gli altri: un proiettore, una TV, un secondo monitor. La scrivania resta tutta su
//! questo; di là va solo ciò che un'app mostra (`App::fuori`, oggi Scena mentre presenta), e a riposo è nero.
use super::*;

impl Desk {
    /// Lo dice chi ha gli schermi: la misura dell'altro in pixel, `None` se non c'è (o non c'è più).
    pub fn set_altro(&mut self, misura: Option<(i32, i32)>) {
        if self.altro.map(|a| a.0) != misura {
            self.altro = misura.map(|m| (m, None));
        }
    }

    /// Disegna in `px` ciò che va sull'altro schermo. Falso: è già quello, non c'è niente da mandare. `px` prende la sua
    /// misura la prima volta che serve: uno schermo mai usato non occupa memoria.
    pub fn altro(&mut self, px: &mut Vec<u32>) -> bool {
        let Some(((w, h), prima)) = self.altro else { return false };
        let i = self.wins.iter().rposition(|w| w.app.fuori().is_some());
        let ora = i.and_then(|i| self.wins[i].app.fuori().map(|n| (self.wins[i].id, n)));
        // Il nero del riposo si manda solo dopo qualcosa: lo schermo appena trovato è nero da sé.
        if ora == prima {
            return false;
        }
        self.altro = Some(((w, h), ora));
        px.resize((w * h) as usize, 0);
        match i {
            Some(i) => {
                let mut p = Painter::new(px, w, h, w as usize, 256, Some(&mut self.fonts));
                self.wins[i].app.disegna_fuori(&mut p, Rect::new(0, 0, w, h));
            }
            None => px.fill(0),
        }
        true
    }
}
