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

/// Una riga grigia scura con la base in `y`, col carattere del testo.
fn scritta(o: &mut Vec<u8>, x: i32, y: i32, size: i32, t: &str) {
    o.extend(format!("BT /F0 {size} Tf 0 Tr 0 Tc 0.25 0.27 0.32 rg 1 0 0 -1 {x} {y} Tm (").bytes());
    for ch in t.chars() {
        let c = codice(ch);
        if matches!(c, b'(' | b')' | b'\\') {
            o.push(b'\\');
        }
        o.push(c);
    }
    o.extend_from_slice(b") Tj ET\n");
}

impl Carta {
    /// Il documento in PDF. `fonts`: i file del testo, dei titoli, del passo fisso e delle famiglie installate,
    /// gli stessi dello schermo (le larghezze sono quelle date con `give`).
    pub fn pdf(&mut self, fonts: &[&[u8]]) -> Vec<u8> {
        // Impaginato come su uno schermo largo, al 100%; poi tutto torna com'era.
        let era = (self.t.m.w, self.pages, self.zoom);
        (self.t.m.w, self.pages, self.zoom) = (4000, Some(true), Some(100));
        self.layout();
        let pagine = self.flussi();
        let n = pagine.len();
        let (fw, fh) = self.foglio();
        let (fw, fh) = (fw * 3 / 4, fh * 3 / 4);
        let mut o: Vec<u8> = b"%PDF-1.4\n".to_vec();
        let mut dove = Vec::new();
        // 1 catalogo, 2 pagine, poi per carattere (font, descrittore, file), le immagini, e per pagina
        // (pagina, contenuto).
        // I caratteri dietro il testo scelto, i titoli (serif) e il passo fisso: tutti fino all'ultimo usato.
        let mut usate: Vec<usize> = self.t.side.runs.iter().flatten().map(|&k| self.faccia(k, false)).filter(|&f| f < fonts.len()).collect();
        usate.push(0);
        usate.extend(self.lay.iter().any(|v| v.head).then_some(1));
        usate.sort_unstable();
        usate.dedup();
        let facce = usate.len();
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
        let res: String = usate.iter().enumerate().map(|(i, f)| format!("/F{f} {} 0 R ", 3 + i * 3)).collect();
        let imm: String = (0..figure).map(|i| format!("/Im{i} {} 0 R ", 3 + facce * 3 + i)).collect();
        obj(&mut o, &format!("<< /Type /Pages /Count {n} /Kids [{kids}] /MediaBox [0 0 {fw} {fh}] /Resources << /Font << {res}>> /XObject << {imm}>> >> >>"), None);
        for (i, &f) in usate.iter().enumerate() {
            let nome = ["Inter", "SourceSerif4", "JetBrainsMono"].get(f).map_or_else(|| format!("Installato{f}"), |s| String::from(*s));
            let larghe: String = (32..=255u8)
                .map(|c| {
                    let ch = WIN.iter().find(|w| w.0 == c).map_or(if c == 0x95 { '•' } else { c as char }, |w| w.1);
                    format!("{} ", slot(ch).and_then(|i| self.adv.get(f)?.get(i)).map_or(500, |&w| w as u32 * 1000 / 4096))
                })
                .collect();
            let cff = fonts[f].starts_with(b"OTTO");
            obj(&mut o, &format!("<< /Type /Font /Subtype /TrueType /BaseFont /{nome} /FirstChar 32 /LastChar 255 /Widths [{larghe}] /Encoding /WinAnsiEncoding /FontDescriptor {} 0 R >>", 4 + i * 3), None);
            obj(&mut o, &format!("<< /Type /FontDescriptor /FontName /{nome} /Flags 32 /FontBBox [-600 -300 1400 1100] /ItalicAngle 0 /Ascent 969 /Descent -242 /CapHeight 727 /StemV 80 /{} {} 0 R >>", if cff { "FontFile3" } else { "FontFile2" }, 5 + i * 3), None);
            let tipo = if cff { " /Subtype /OpenType" } else { "" };
            obj(&mut o, &format!("<< /Length {0} /Length1 {0}{tipo} >>", fonts[f].len()), Some(fonts[f]));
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
        let su = format!("0.75 0 0 -0.75 0 {} cm\n", self.foglio().1 * 3 / 4);
        let mut pagine = alloc::vec![su.into_bytes(); self.npages];
        let margine = self.page().2;
        // Intestazione e piè di ogni pagina, in grigio.
        for (p, o) in pagine.iter_mut().enumerate() {
            let size = self.body();
            for (piede, t) in [(false, self.t.side.testa.clone()), (true, self.piede_di(p))] {
                scritta(o, margine, self.bordo_y(p, piede) - self.page_top(p) + size * 97 / 100, size, &t);
            }
        }
        // Le note in fondo, col loro filo.
        let piccolo = self.corpo_nota();
        for (y, _, righe) in &self.piedi {
            let p = (0..self.npages).rfind(|&p| self.page_top(p) <= *y).unwrap_or(0);
            let y = y - self.page_top(p);
            pagine[p].extend(format!("0.8 0.8 0.8 rg {margine} {} 120 0.5 re f\n", y - 4).bytes());
            for (i, r) in righe.iter().enumerate() {
                scritta(&mut pagine[p], margine, y + i as i32 * (piccolo * 7 / 5) + piccolo, piccolo, r);
            }
        }
        for (i, v) in self.lay.iter().enumerate() {
            let Some(o) = pagine.get_mut(v.page as usize) else { continue };
            for [x, y, w, h] in self.riquadri(i) {
                let (x, y) = (margine + x, y - self.page_top(v.page as usize));
                o.extend(format!("0.8 0.8 0.8 rg {x} {y} {w} 1 re {x} {} {w} 1 re {x} {y} 1 {h} re {} {y} 1 {h} re f\n", y + h - 1, x + w - 1).bytes());
            }
            let su = v.y - self.page_top(v.page as usize);
            if v.voce > 0 && v.voce <= self.t.lines.len() {
                let (livello, testo, pagina) = self.voce(v.voce - 1);
                let y = su + (v.h - v.size * 5 / 4) / 2 + v.size * 97 / 100;
                let tw = self.page().0 - 2 * margine;
                let n = format!("{pagina}");
                let largo = |t: &str| t.chars().map(|c| self.cw(c, v.size, false, 0)).sum::<i32>() / 64;
                let x = margine + (livello as i32 - 1) * v.size * 3 / 2;
                scritta(o, x, y, v.size, &testo);
                let (da, a) = (x + largo(&testo) + 6, margine + tw - largo(&n) - 6);
                if a > da {
                    scritta(o, da, y, v.size, &" .".repeat(((a - da) / largo(" .").max(1)) as usize));
                }
                scritta(o, margine + tw - largo(&n), y, v.size, &n);
            }
            let y = su + v.su + (v.h - v.su - v.size * 5 / 4) / 2 + v.size * 97 / 100;
            let l: Vec<char> = self.t.lines[v.row].chars().collect();
            let runs = &self.t.side.runs[v.row];
            let segno = |j: usize| runs.get(j).map_or(0, |&k| if v.head { k & (RUN_C | RUN_X) | RUN_B } else { k & !RUN_N });
            let mut a = v.a;
            while a < v.b {
                let k = segno(a);
                let mut b = a + 1;
                // Giustificato: ogni parola ha il suo posto.
                let solo = |c: char| figure::figura(c).is_some() || nota_piede(c).is_some();
                while b < v.b && segno(b) == k && !solo(l[a]) && !solo(l[b]) && !(v.gap > 0 && (l[b] == ' ') != (l[a] == ' ')) {
                    b += 1;
                }
                let (x, fine) = (margine + self.x_in(v, a), margine + self.x_in(v, b));
                let c = self.t.side.tinta(k).unwrap_or(if k & RUN_K != 0 { 0x2B59E8 } else { 0x0D1B2E });
                let rgb = format!("{:.3} {:.3} {:.3}", (c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0);
                if let Some((i, (w, h))) = figure::figura(l[a]).and_then(|i| Some((i, self.misure(i)?))) {
                    o.extend(format!("q {w} 0 0 {} {x} {} cm /Im{i} Do Q\n", -h, su + v.h - 4).bytes());
                } else if let Some(n) = nota_piede(l[a]) {
                    scritta(o, x, y - v.size / 3, v.size * 2 / 3, &format!("{}", self.richiamo(n)));
                } else if l[a..b].iter().any(|&c| !c.is_whitespace()) {
                    // Il grassetto: contorno e un filo di spazio in più, come `cw`.
                    let size = self.px(k, v.base);
                    let grasso = if k & RUN_B != 0 { size as f32 / 22.0 } else { 0.0 };
                    let storto = if k & RUN_I != 0 { "0.21" } else { "0" };
                    let modo = if grasso > 0.0 { 2 } else { 0 };
                    o.extend(format!("BT /F{} {} Tf {rgb} rg {rgb} RG {grasso:.2} w {modo} Tr {grasso:.2} Tc 1 0 {storto} -1 {x} {y} Tm (", self.faccia(k, v.head), size).bytes());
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
                if k & (RUN_U | RUN_K) != 0 {
                    o.extend(format!("{rgb} rg {x} {} {} 1 re f\n", y + 2, fine - x).bytes());
                }
                a = b;
            }
        }
        pagine
    }
}
