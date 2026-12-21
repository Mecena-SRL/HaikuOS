//! Nota → HTML (esporta, Browser, Anteprima). I `[[collegamenti]]` diventano `nota.md`.
use crate::*;
use alloc::format;

fn esc(s: &str, o: &mut String) {
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("<br>"),
            c => o.push(c),
        }
    }
}

const TAGS: [(u16, &str); 6] = [(BOLD, "strong"), (ITALIC, "em"), (STRIKE, "del"), (MARK, "mark"), (CODE, "code"), (MATH, "var")];

fn spans(v: &[Span], o: &mut String) {
    for s in v {
        let href = |o: &mut String, l: &str| {
            let l = match l.split_once('#') {
                _ if s.st & (WIKI | EMBED) == 0 => String::from(l),
                Some((n, h)) => format!("{n}.md#{h}"),
                None => format!("{l}.md"),
            };
            esc(&l, o);
        };
        if s.st & IMAGE != 0 {
            o.push_str("<img src=\"");
            href(o, &s.link);
            o.push_str("\" alt=\"");
            esc(&s.text, o);
            o.push_str("\">");
            continue;
        }
        let a = s.st & (LINK | WIKI | EMBED | TAG) != 0;
        if a {
            o.push_str(if s.st & TAG != 0 { "<a class=\"tag\" href=\"#" } else { "<a href=\"" });
            href(o, &s.link);
            o.push_str("\">");
        }
        for (b, t) in TAGS {
            if s.st & b != 0 {
                o.push_str(&format!("<{t}>"));
            }
        }
        esc(&s.text, o);
        for (b, t) in TAGS.iter().rev() {
            if s.st & b != 0 {
                o.push_str(&format!("</{t}>"));
            }
        }
        if a {
            o.push_str("</a>");
        }
    }
}

/// Corpo HTML della nota (senza `<html>`).
pub fn html(n: &Note) -> String {
    let mut o = String::new();
    // Elenchi aperti: (profondità, ordinato).
    let mut lists: Vec<(u8, bool)> = Vec::new();
    let mut q = 0u8;
    let mut table = false;
    for b in &n.blocks {
        let (depth, ord) = match b.kind {
            Kind::Item(d, num, _) => (d as i32, num > 0),
            _ => (-1, false),
        };
        while lists.last().is_some_and(|l| l.0 as i32 > depth || l.0 as i32 == depth && l.1 != ord) {
            o.push_str(if lists.pop().unwrap().1 { "</ol>" } else { "</ul>" });
        }
        if table && !matches!(b.kind, Kind::Row(false, _)) {
            o.push_str("</table>");
            table = false;
        }
        while q > b.quote {
            o.push_str("</blockquote>");
            q -= 1;
        }
        while q < b.quote {
            o.push_str("<blockquote>");
            q += 1;
        }
        let tag = |o: &mut String, t: &str| {
            o.push_str(&format!("<{t}>"));
            spans(&b.spans, o);
            o.push_str(&format!("</{t}>"));
        };
        match &b.kind {
            Kind::P => tag(&mut o, "p"),
            Kind::H(l) => tag(&mut o, &format!("h{l}")),
            Kind::Item(d, num, task) => {
                if lists.last().map(|l| l.0) != Some(*d) {
                    lists.push((*d, *num > 0));
                    o.push_str(if *num > 0 { "<ol>" } else { "<ul>" });
                }
                o.push_str("<li>");
                if *task > 0 {
                    o.push_str(if *task == 2 { "<input type=\"checkbox\" checked disabled> " } else { "<input type=\"checkbox\" disabled> " });
                }
                spans(&b.spans, &mut o);
                o.push_str("</li>");
            }
            Kind::Code(lang) => {
                o.push_str(&format!("<pre><code class=\"language-{lang}\">"));
                for c in b.text().chars() {
                    if c == '\n' { o.push('\n') } else { esc(c.encode_utf8(&mut [0; 4]), &mut o) }
                }
                o.push_str("</code></pre>");
            }
            Kind::Math => {
                o.push_str("<div class=\"math\">");
                esc(&b.text(), &mut o);
                o.push_str("</div>");
            }
            Kind::Row(head, al) => {
                if !table {
                    o.push_str("<table>");
                    table = true;
                }
                o.push_str("<tr>");
                let mut col = 0;
                let mut i = 0;
                while i < b.spans.len() {
                    let e = b.spans[i + 1..].iter().position(|s| s.st & CELL != 0).map_or(b.spans.len(), |p| p + i + 1);
                    let t = if *head { "th" } else { "td" };
                    let a = ["", " align=\"left\"", " align=\"center\"", " align=\"right\""][(al >> (2 * col.min(15))) as usize & 3];
                    o.push_str(&format!("<{t}{a}>"));
                    let cell: Vec<Span> = b.spans[i..e].iter().map(|s| Span { st: s.st & !CELL, ..s.clone() }).collect();
                    spans(&cell, &mut o);
                    o.push_str(&format!("</{t}>"));
                    col += 1;
                    i = e;
                }
                o.push_str("</tr>");
            }
            Kind::Rule => o.push_str("<hr>"),
            Kind::Callout(k) => {
                o.push_str(&format!("<p class=\"callout {k}\"><b>"));
                if b.spans.is_empty() { esc(k, &mut o) } else { spans(&b.spans, &mut o) }
                o.push_str("</b></p>");
            }
        }
    }
    while let Some(l) = lists.pop() {
        o.push_str(if l.1 { "</ol>" } else { "</ul>" });
    }
    if table {
        o.push_str("</table>");
    }
    for _ in 0..q {
        o.push_str("</blockquote>");
    }
    o
}
