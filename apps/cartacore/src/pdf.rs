//! PDF uguale alla pagina: le stesse righe, gli stessi posti e gli stessi caratteri dello schermo
//! (A4 al 100%). Grassetto, corsivo e sottolineato si fanno come a video.
use super::*;
use core::fmt::Write;

/// Codici WinAnsi 128-159 che usiamo: (codice, lettera).
const WIN: [(u8, char); 8] = [(0x80, '€'), (0x85, '…'), (0x91, '‘'), (0x92, '’'), (0x93, '“'), (0x94, '”'), (0x96, '–'), (0x97, '—')];

fn codice(c: char) -> u8 {
    match c {
        ' '..='~' | '\u{A0}'..='ÿ' => c as u8,
        '\t' => b' ',
        '•' => 0x95,
        _ => WIN.iter().find(|w| w.1 == c).map_or(b'?', |w| w.0),
    }
}

impl Carta {
    /// Il documento in PDF. `fonts`: i file TrueType del testo e dei titoli, gli stessi dello schermo
    /// (le larghezze sono quelle date con `give`).
    pub fn pdf(&mut self, fonts: [&[u8]; 3]) -> Vec<u8> {
        // Impaginato come su uno schermo largo, al 100%; poi tutto torna com'era.
        let era = (self.t.m.w, self.pages, self.zoom);
        (self.t.m.w, self.pages, self.zoom) = (4000, Some(true), Some(100));
        self.layout();
        let pagine = self.flussi();
        let n = pagine.len();
        let mut o: Vec<u8> = b"%PDF-1.4\n".to_vec();
        let mut dove = Vec::new();
        // 1 catalogo, 2 pagine, poi per carattere (font, descrittore, file), le immagini, e per pagina
        // (pagina, contenuto).
        // I caratteri dietro il testo scelto, i titoli (serif) e il passo fisso: tutti fino all'ultimo usato.
        let usate = self.t.side.runs.iter().flatten().map(|&k| Self::faccia(k, false)).max().unwrap_or(0);
        let facce = 1 + usate.max(self.lay.iter().any(|v| v.head) as usize);
        let figure = self.t.side.figure.len();
        let base = 3 + facce * 3 + figure;
        let mut obj = |o: &mut Vec<u8>, testa: &str, flusso: Option<&[u8]>| {
            dove.push(o.len());
            o.extend(format!("{} 0 obj\n{testa}\n", dove.len()).bytes());
            if let Some(f) = flusso {
                o.extend_from_slice(b"stream\n");
                o.extend_from_slice(f);
                o.extend_from_slice(b"\nendstream\n");
            }
            o.extend_from_slice(b"endobj\n");
        };
        obj(&mut o, "<< /Type /Catalog /Pages 2 0 R >>", None);
        let kids: String = (0..n).map(|k| format!("{} 0 R ", base + k * 2)).collect();
        let res: String = (0..facce).map(|f| format!("/F{f} {} 0 R ", 3 + f * 3)).collect();
        let imm: String = (0..figure).map(|i| format!("/Im{i} {} 0 R ", 3 + facce * 3 + i)).collect();
        obj(&mut o, &format!("<< /Type /Pages /Count {n} /Kids [{kids}] /MediaBox [0 0 595 842] /Resources << /Font << {res}>> /XObject << {imm}>> >> >>"), None);
        for f in 0..facce {
            let nome = ["Inter", "SourceSerif4", "JetBrainsMono"][f];
            let larghe: String = (32..=255u8)
                .map(|c| {
                    let ch = WIN.iter().find(|w| w.0 == c).map_or(if c == 0x95 { '•' } else { c as char }, |w| w.1);
                    format!("{} ", slot(ch).and_then(|i| self.adv[f].get(i)).map_or(500, |&w| w as u32 * 1000 / 4096))
                })
                .collect();
            obj(&mut o, &format!("<< /Type /Font /Subtype /TrueType /BaseFont /{nome} /FirstChar 32 /LastChar 255 /Widths [{larghe}] /Encoding /WinAnsiEncoding /FontDescriptor {} 0 R >>", 4 + f * 3), None);
            obj(&mut o, &format!("<< /Type /FontDescriptor /FontName /{nome} /Flags 32 /FontBBox [-600 -300 1400 1100] /ItalicAngle 0 /Ascent 969 /Descent -242 /CapHeight 727 /StemV 80 /FontFile2 {} 0 R >>", 5 + f * 3), None);
            obj(&mut o, &format!("<< /Length {0} /Length1 {0} >>", fonts[f].len()), Some(fonts[f]));
        }
        for i in &self.t.side.figure {
            obj(&mut o, &format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>", i.w, i.h, i.jpg.len()), Some(&i.jpg));
        }
        for (k, p) in pagine.iter().enumerate() {
            obj(&mut o, &format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>", base + k * 2 + 1), None);
            obj(&mut o, &format!("<< /Length {} >>", p.len()), Some(p));
        }
        let xref = o.len();
        let mut coda = format!("xref\n0 {}\n0000000000 65535 f \n", dove.len() + 1);
        for d in &dove {
            let _ = writeln!(coda, "{d:010} 00000 n ");
        }
        let _ = write!(coda, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", dove.len() + 1);
        o.extend(coda.bytes());
        (self.t.m.w, self.pages, self.zoom) = era;
        self.layout();
        o
    }

    /// I comandi di ogni pagina, in punti dello schermo (y in giù).
    fn flussi(&self) -> Vec<Vec<u8>> {
        // 794×1123 punti di schermo sono 595×842 del PDF.
        let mut pagine = alloc::vec![b"0.75 0 0 -0.75 0 842 cm\n".to_vec(); self.npages];
        let margine = self.page().2;
        // Intestazione e piè di ogni pagina, in grigio.
        for (p, o) in pagine.iter_mut().enumerate() {
            let size = self.body();
            for (piede, t) in [(false, self.t.side.testa.clone()), (true, self.piede_di(p))] {
                let y = self.bordo_y(p, piede) - self.page_top(p) + size * 97 / 100;
                o.extend(format!("BT /F0 {size} Tf 0.4 0.4 0.4 rg 1 0 0 -1 {margine} {y} Tm (").bytes());
                for ch in t.chars() {
                    let c = codice(ch);
                    if matches!(c, b'(' | b')' | b'\\') {
                        o.push(b'\\');
                    }
                    o.push(c);
                }
                o.extend_from_slice(b") Tj ET\n");
            }
        }
        for (i, v) in self.lay.iter().enumerate() {
            let Some(o) = pagine.get_mut(v.page as usize) else { continue };
            for [x, y, w, h] in self.riquadri(i) {
                let (x, y) = (margine + x, y - self.page_top(v.page as usize));
                o.extend(format!("0.8 0.8 0.8 rg {x} {y} {w} 1 re {x} {} {w} 1 re {x} {y} 1 {h} re {} {y} 1 {h} re f\n", y + h - 1, x + w - 1).bytes());
            }
            let su = v.y - self.page_top(v.page as usize);
            let y = su + v.su + (v.h - v.su - v.size * 5 / 4) / 2 + v.size * 97 / 100;
            let l: Vec<char> = self.t.lines[v.row].chars().collect();
            let runs = &self.t.side.runs[v.row];
            let segno = |j: usize| runs.get(j).map_or(0, |&k| if v.head { k & (RUN_C | RUN_X) | RUN_B } else { k & !RUN_N });
            let mut a = v.a;
            while a < v.b {
                let k = segno(a);
                let mut b = a + 1;
                // Giustificato: ogni parola ha il suo posto.
                while b < v.b && segno(b) == k && figure::figura(l[b]).is_none() && figure::figura(l[a]).is_none() && !(v.gap > 0 && (l[b] == ' ') != (l[a] == ' ')) {
                    b += 1;
                }
                let (x, fine) = (margine + self.x_in(v, a), margine + self.x_in(v, b));
                let c = self.t.side.tinta(k).unwrap_or(0x0D1B2E);
                let rgb = format!("{:.3} {:.3} {:.3}", (c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0);
                if let Some((i, (w, h))) = figure::figura(l[a]).and_then(|i| Some((i, self.misure(i)?))) {
                    o.extend(format!("q {w} 0 0 {} {x} {} cm /Im{i} Do Q\n", -h, su + v.h - 4).bytes());
                } else if l[a..b].iter().any(|&c| !c.is_whitespace()) {
                    // Il grassetto: contorno e un filo di spazio in più, come `cw`.
                    let size = self.px(k, v.base);
                    let grasso = if k & RUN_B != 0 { size as f32 / 22.0 } else { 0.0 };
                    let storto = if k & RUN_I != 0 { "0.21" } else { "0" };
                    let modo = if grasso > 0.0 { 2 } else { 0 };
                    o.extend(format!("BT /F{} {} Tf {rgb} rg {rgb} RG {grasso:.2} w {modo} Tr {grasso:.2} Tc 1 0 {storto} -1 {x} {y} Tm (", Self::faccia(k, v.head), size).bytes());
                    for &ch in &l[a..b] {
                        let c = codice(ch);
                        if matches!(c, b'(' | b')' | b'\\') {
                            o.push(b'\\');
                        }
                        o.push(c);
                    }
                    o.extend_from_slice(b") Tj ET\n");
                }
                if k & RUN_S != 0 {
                    o.extend(format!("{rgb} rg {x} {} {} 1 re f\n", y - self.px(k, v.base) * 3 / 10, fine - x).bytes());
                }
                if k & RUN_U != 0 {
                    o.extend(format!("{rgb} rg {x} {} {} 1 re f\n", y + 2, fine - x).bytes());
                }
                a = b;
            }
        }
        pagine
    }
}
