//! Geometria per schermo piccolo (verticale, touch). Solo calcoli: nessun disegno.
//! Regola: ogni bersaglio tattile è almeno `MIN_TOUCH` pixel per lato.

/// Lato minimo di un bersaglio tattile (pixel).
pub const MIN_TOUCH: u32 = 48;
/// Altezza della barra a schede in basso.
pub const TAB_BAR_H: u32 = 64;
/// Altezza del display del numero sopra la tastiera.
pub const DISPLAY_H: u32 = 160;
/// Altezza di una riga di lista (contatto o messaggio).
pub const ROW_H: u32 = 72;

/// Profilo di schermo. Valori di partenza, da verificare sull'hardware reale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub w: u32,
    pub h: u32,
}

/// Profilo di partenza: 480x800 verticale.
pub const PHONE_PORTRAIT: Screen = Screen { w: 480, h: 800 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn contains(&self, px: u32, py: u32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Phone,
    Messages,
    Contacts,
}

/// Le tre schede in basso, a larghezza uguale.
pub fn tab_bar(s: Screen) -> [(Tab, Rect); 3] {
    let w = s.w / 3;
    let y = s.h - TAB_BAR_H;
    [
        (
            Tab::Phone,
            Rect {
                x: 0,
                y,
                w,
                h: TAB_BAR_H,
            },
        ),
        (
            Tab::Messages,
            Rect {
                x: w,
                y,
                w,
                h: TAB_BAR_H,
            },
        ),
        (
            Tab::Contacts,
            Rect {
                x: 2 * w,
                y,
                w: s.w - 2 * w,
                h: TAB_BAR_H,
            },
        ),
    ]
}

/// Area sopra la barra a schede.
pub fn content(s: Screen) -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: s.w,
        h: s.h - TAB_BAR_H,
    }
}

/// Tastiera 3x4 (1 2 3 / 4 5 6 / 7 8 9 / * 0 #) sotto il display del numero.
/// Ritorna i tasti con la loro etichetta. Ogni cella è almeno `MIN_TOUCH`.
pub fn keypad(s: Screen) -> [(char, Rect); 12] {
    let c = content(s);
    let top = c.y + DISPLAY_H;
    let cell_w = c.w / 3;
    let cell_h = (c.h - DISPLAY_H) / 4;
    const KEYS: [char; 12] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];
    let mut out = [(
        '0',
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        },
    ); 12];
    for (i, k) in KEYS.iter().enumerate() {
        let (r, col) = ((i / 3) as u32, (i % 3) as u32);
        out[i] = (
            *k,
            Rect {
                x: col * cell_w,
                y: top + r * cell_h,
                w: cell_w,
                h: cell_h,
            },
        );
    }
    out
}

/// Righe visibili in un'area di lista (almeno una riga intera).
pub fn visible_rows(area: Rect) -> u32 {
    (area.h / ROW_H).max(1)
}

/// Bersaglio del tasto Chiama / Chiudi, sul display della scheda Telefono.
pub fn call_button(s: Screen) -> Rect {
    Rect { x: s.w - 160, y: 96, w: 144, h: 56 }
}

/// Riga `i` di una lista (la riga 0 è l'intestazione, sotto la lista parte da 1).
pub fn row(i: u32, s: Screen) -> Rect {
    Rect { x: 0, y: ROW_H * (i + 1), w: s.w, h: ROW_H - 2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypad_cells_are_touch_sized() {
        for (_, r) in keypad(PHONE_PORTRAIT) {
            assert!(r.w >= MIN_TOUCH && r.h >= MIN_TOUCH, "{r:?}");
            assert!(r.y + r.h <= PHONE_PORTRAIT.h - TAB_BAR_H);
        }
    }

    #[test]
    fn tabs_fill_the_bottom_bar() {
        let t = tab_bar(PHONE_PORTRAIT);
        assert_eq!(t[2].1.x + t[2].1.w, PHONE_PORTRAIT.w);
        assert!(t
            .iter()
            .all(|(_, r)| r.h >= MIN_TOUCH && r.y + r.h == PHONE_PORTRAIT.h));
    }

    #[test]
    fn rows_fit_and_never_zero() {
        assert!(visible_rows(content(PHONE_PORTRAIT)) >= 9);
        assert_eq!(
            visible_rows(Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1
            }),
            1
        );
    }
}
