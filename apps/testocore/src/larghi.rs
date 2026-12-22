//! Quanto è largo un testo nel carattere del sistema, saputo dal cuore senza chiederlo alla scrivania:
//! serve dove la misura del testo decide il posto (le bolle di Messaggi, un campo che cresce).
use crate::Metrics;
use alloc::vec::Vec;

/// Da spazio a `~`, in duecentesimi di corpo (Inter Regular, `fonts/Inter/Inter-Regular-Latin.ttf`).
#[rustfmt::skip]
const LARGHI: [u8; 95] = [
    56, 58, 93, 127, 128, 196, 129, 60, 73, 73, 100, 132, 58, 92, 58, 72, 126, 81, 122,
    124, 129, 119, 124, 113, 124, 124, 58, 60, 132, 132, 132, 102, 193, 138, 131, 146, 144, 120,
    118, 149, 149, 54, 114, 134, 113, 181, 151, 153, 128, 153, 129, 128, 129, 149, 138, 197, 136,
    136, 126, 73, 72, 73, 94, 91, 65, 112, 122, 114, 122, 117, 74, 123, 118, 48, 48, 110,
    48, 175, 118, 120, 122, 122, 75, 106, 65, 118, 112, 164, 109, 112, 110, 85, 67, 85, 132,
];

fn largo_di(c: char) -> i32 {
    let c = match c {
        'À'..='Å' => 'A',
        'È'..='Ë' => 'E',
        'Ì'..='Ï' => 'I',
        'Ò'..='Ö' => 'O',
        'Ù'..='Ü' => 'U',
        'à'..='å' => 'a',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        '’' | '‘' | '·' => 'i',
        '“' | '”' => 's',
        _ => c,
    };
    match c {
        ' '..='~' => LARGHI[c as usize - 32] as i32,
        '\0'..='\u{1FFF}' => 124,
        _ => 200,
    }
}

impl Metrics {
    /// Quanto è largo `s` a corpo `fs`, arrotondato in su.
    pub fn largo(&self, s: &str, fs: i32) -> i32 {
        if self.cells {
            return s.chars().count() as i32 * self.adv64 / 64;
        }
        (s.chars().map(largo_di).sum::<i32>() * fs + 199) / 200
    }

    /// Le righe di `s` in `w` punti: a capo fra le parole, dentro solo quelle più lunghe della riga.
    pub fn a_capo<'a>(&self, s: &'a str, w: i32, fs: i32) -> Vec<&'a str> {
        let mut v = Vec::new();
        for par in s.split('\n') {
            // Dove comincia la riga, dopo l'ultimo spazio, quanto è già larga.
            let (mut da, mut parola, mut x) = (0, 0, 0);
            for (i, c) in par.char_indices() {
                let l = if self.cells { self.adv64 / 64 * 200 / fs.max(1) } else { largo_di(c) };
                if (x + l) * fs > w * 200 && i > da && c != ' ' {
                    let e = if parola > da { parola } else { i };
                    v.push(par[da..e].trim_end());
                    x = self.largo(&par[e..i], fs) * 200 / fs.max(1);
                    da = e;
                }
                x += l;
                if c == ' ' {
                    parola = i + 1;
                }
            }
            v.push(&par[da..]);
        }
        v
    }
}
