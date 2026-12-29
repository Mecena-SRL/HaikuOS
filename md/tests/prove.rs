use haiku_md::{html::html, parse, props, toggle, vault::*, Kind, Val, *};

const NOTA: &str = "---
title: Progetto Alba
stato: in corso
scadenza: 2027-01-15
priorità: 2
tags: [lavoro, haiku/os]
aliases:
  - Alba
---
# Alba

Un **forte** e *lieve* ~~via~~ ==qui== `x` $e^2$ [sito](https://a.it) #idea vedi [[Mercato|il mercato]].
seconda riga

- [ ] scrivere
- [x] pensare
  1. dentro
> [!tip] Attenzione
> corpo del riquadro

| A | B |
|:--|--:|
| 1 | **2** |

```rust
fn main() {}
```

$$
a+b
$$
Titolo due
---
";

#[test]
fn blocchi() {
    let n = parse(NOTA);
    let k: Vec<&Kind> = n.blocks.iter().map(|b| &b.kind).collect();
    assert_eq!(k, [&Kind::H(1), &Kind::P, &Kind::Item(0, 0, 1), &Kind::Item(0, 0, 2), &Kind::Item(1, 1, 0), &Kind::Callout("tip".into()), &Kind::P,
        &Kind::Row(true, 1 | 3 << 2), &Kind::Row(false, 1 | 3 << 2), &Kind::Code("rust".into()), &Kind::Math, &Kind::H(2)]);
    assert_eq!(n.blocks[6].quote, 1);
    assert_eq!(n.blocks[9].text(), "fn main() {}");
    assert_eq!(n.blocks[10].text(), "a+b");
    let p = &n.blocks[1];
    let st: Vec<(&str, u16)> = p.spans.iter().map(|s| (s.text.as_str(), s.st)).collect();
    assert!(st.contains(&("forte", BOLD)) && st.contains(&("lieve", ITALIC)) && st.contains(&("via", STRIKE)));
    assert!(st.contains(&("qui", MARK)) && st.contains(&("x", CODE)) && st.contains(&("e^2", MATH)));
    assert!(st.contains(&("#idea", TAG)) && st.contains(&("il mercato", WIKI)) && st.contains(&("sito", LINK)));
    assert!(p.text().ends_with("mercato. seconda riga"));
    // Ogni blocco sa dove sta nel sorgente.
    assert_eq!(&NOTA[n.blocks[0].at.clone()], "# Alba\n");
    let pos = NOTA.find("pensare").unwrap();
    assert_eq!(n.block_at(pos), Some(3));
}

#[test]
fn proprieta_e_task() {
    let n = parse(NOTA);
    assert_eq!(n.title(), "Progetto Alba");
    assert_eq!(n.get("scadenza"), Some(&Val::Date(20270115)));
    assert_eq!(n.get("priorità"), Some(&Val::Num(2.0)));
    assert_eq!(n.get("aliases"), Some(&Val::List(vec!["Alba".into()])));
    assert_eq!(n.tags(), ["lavoro", "haiku/os", "idea"]);
    assert_eq!(n.links(), ["Mercato"]);
    assert_eq!(n.tasks(), [(2, false), (3, true)]);
    let s = toggle(NOTA, &n, 2).unwrap();
    assert!(s.contains("- [x] scrivere") && s.len() == NOTA.len());
    let s = props::set(NOTA, "stato", "fatto");
    assert_eq!(parse(&s).get("stato"), Some(&Val::Text("fatto".into())));
    let s = props::set(&s, "aliases", "[A, B]");
    assert_eq!(parse(&s).get("aliases"), Some(&Val::List(vec!["A".into(), "B".into()])));
    assert!(!s.contains("  - Alba"));
    assert_eq!(parse(&props::set("ciao\n", "k", "1")).get("k"), Some(&Val::Num(1.0)));
}

#[test]
fn in_linea_ai_margini() {
    let t = |s: &str| inline(s).iter().map(|x| (x.text.clone(), x.st)).collect::<Vec<_>>();
    assert_eq!(t("2 * 3 * 4"), [("2 * 3 * 4".into(), 0)]);
    assert_eq!(t("snake_case_name"), [("snake_case_name".into(), 0)]);
    assert_eq!(t("costa 5$ o 6$"), [("costa 5$ o 6$".into(), 0)]);
    assert_eq!(t("\\*no\\*"), [("*no*".into(), 0)]);
    assert_eq!(t("#1 e C#"), [("#1 e C#".into(), 0)]);
    assert_eq!(t("vai su https://x.it/a."), [("vai su ".into(), 0), ("https://x.it/a".into(), LINK), (".".into(), 0)]);
    let e = inline("![[Foto.png]] e ![gatto](g.png)");
    assert_eq!((e[0].st, e[0].link.as_str()), (EMBED, "Foto.png"));
    assert_eq!((e[2].st, e[2].link.as_str(), e[2].text.as_str()), (IMAGE, "g.png", "gatto"));
    let b = inline("[**forte** link](a.md)");
    assert_eq!(b[0].st, BOLD | LINK);
}

#[test]
fn raccolta_e_viste() {
    let mut v = Vault::default();
    v.add("Lavoro/Alba.md", NOTA);
    v.add("Lavoro/Mercato.md", "---\nstato: fatto\npriorità: 1\ntags: lavoro\n---\nTorna ad [[alba]] e a [[Nuova idea]].");
    v.add("Diario.md", "Oggi #lavoro/riunione con [[Progetto Alba]]? no, con [[Alba#Titolo due]].");
    assert_eq!(v.resolve("alba"), Some(0));
    assert_eq!(v.resolve("Lavoro/Mercato"), Some(1));
    assert_eq!(v.backlinks(0), [1, 2]);
    assert_eq!(v.edges(), [(0, 1), (1, 0), (2, 0)]);
    assert_eq!(v.missing(), ["Nuova idea", "Progetto Alba"]);
    assert_eq!(v.tags().get("lavoro"), Some(&3));
    assert_eq!(v.search("riunione"), [2]);
    assert_eq!(v.search("mercato"), [1, 0]);

    let q = View::parse("from: #lavoro\nwhere: stato != archivio\nsort: -priorità\ngroup: stato\nshow: nome, stato\nas: board");
    assert_eq!(q.layout, Layout::Board);
    // Il Diario entra per #lavoro/riunione e non ha stato: colonna senza nome.
    assert_eq!(q.run(&v), [("in corso".into(), vec![0]), ("fatto".into(), vec![1]), (String::new(), vec![2])]);
    let q = View::parse("from: Lavoro/\nwhere: scadenza < 2027-02-01");
    assert_eq!(q.run(&v), [(String::new(), vec![0])]);
    let q = View::parse("where: tags has haiku/os and tasks > 0");
    assert_eq!(q.run(&v)[0].1, [0]);
    let q = View::parse("from: #lavoro\ngroup: stato: da fare, In corso");
    assert_eq!(q.run(&v), [("da fare".into(), vec![]), ("In corso".into(), vec![0]), ("fatto".into(), vec![1]), (String::new(), vec![2])]);
    let q = View::parse("sort: priorità");
    assert_eq!(q.run(&v)[0].1, [1, 0, 2]);
}

#[test]
fn verso_html() {
    let h = html(&parse(NOTA));
    for pezzo in ["<h1>Alba</h1>", "<strong>forte</strong>", "<a href=\"Mercato.md\">il mercato</a>", "<ul><li><input type=\"checkbox\" disabled> scrivere</li>",
        "<ol><li>dentro</li></ol></ul>", "<blockquote><p class=\"callout tip\">", "<th align=\"left\">A</th>", "<td align=\"right\"><strong>2</strong></td>",
        "<pre><code class=\"language-rust\">fn main() {}</code></pre>", "<h2>Titolo due</h2>"] {
        assert!(h.contains(pezzo), "manca {pezzo} in {h}");
    }
    assert!(html(&parse("[[A#b]]")).contains("A.md#b"));
}

#[test]
fn non_si_rompe() {
    // Pezzi scelti per far inciampare il lettore, mescolati a caso: niente panico.
    let p = ["**", "*", "_", "~~", "==", "`", "$", "[[", "]]", "![", "](", ")", "[", "#", "> ", "- [ ] ", "1. ", "|", "\n", "\n\n", "---\n", "```\n", "$$\n", "è", "😀", " ", "a", "  ", "\\", "<http", ">", "https://", "[!x]", ":--|", "\t"];
    let mut x = 12345u32;
    for _ in 0..3000 {
        let mut s = String::new();
        for _ in 0..(x % 40) {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            s.push_str(p[(x as usize) % p.len()]);
        }
        let n = parse(&s);
        let _ = (html(&n), n.links(), n.tags());
        for b in &n.blocks {
            assert!(b.at.end <= s.len());
        }
    }
}

#[test]
fn lavagna_json_canvas() {
    use haiku_md::canvas::*;
    // Come lo scrive Obsidian, con un campo che non conosciamo e un'escape.
    let src = r##"{"nodes":[{"id":"a1","type":"text","text":"# Idea\nprova \"virgolette\" \u00e8","x":-40,"y":20,"width":250,"height":60,"color":"4"},
      {"id":"b2","type":"file","file":"Progetti/Alba.md","x":300,"y":0,"width":400,"height":400,"styleAttributes":{}},
      {"id":"g","type":"group","label":"Gruppo","x":-100,"y":-100,"width":900,"height":600}],
      "edges":[{"id":"e","fromNode":"a1","fromSide":"right","toNode":"b2","toSide":"left","label":"porta a"}]}"##;
    let c = Canvas::parse(src);
    assert_eq!(c.nodes.len(), 3);
    assert_eq!(c.nodes[0].text, "# Idea\nprova \"virgolette\" è");
    assert_eq!((c.nodes[0].x, c.nodes[0].w, c.nodes[0].color.as_str()), (-40, 250, "4"));
    assert_eq!(c.nodes[1].kind, NodeKind::File);
    assert_eq!(c.edges[0].label, "porta a");
    // Riscritto e riletto: uguale (i gruppi vanno in testa).
    let mut again = Canvas::parse(&c.write());
    again.nodes.rotate_left(1);
    assert_eq!(again, c);
    let mut c = c;
    assert!(c.link("b2", "a1"));
    assert!(!c.link("b2", "a1"));
    c.remove(0);
    assert!(c.edges.is_empty());
    assert_eq!(Canvas::parse("non è json"), Canvas::default());
    assert_eq!(Canvas::parse("{\"nodes\":[{\"id\":"), Canvas::default());
}

#[test]
fn grafo_disposto() {
    let mut v = Vault::default();
    v.add("A.md", "[[B]] [[C]]");
    v.add("B.md", "[[C]]");
    v.add("C.md", "");
    v.add("Sola.md", "niente");
    let p = v.layout(80);
    assert_eq!(p, v.layout(80));
    let d = |a: usize, b: usize| ((p[a].0 - p[b].0) as i64).pow(2) + ((p[a].1 - p[b].1) as i64).pow(2);
    // Le collegate stanno più vicine fra loro che alla nota sola, e nessuna si sovrappone.
    assert!(d(0, 1) < d(0, 3) && d(1, 2) < d(1, 3), "{p:?}");
    assert!((0..4).all(|i| (i + 1..4).all(|j| d(i, j) > 400)), "{p:?}");
    assert!(Vault::default().layout(10).is_empty());
}

#[test]
fn formule_e_totali() {
    let mut v = Vault::default();
    v.add("A.md", "---\nprezzo: 10\nquantità: 3\ncosto: 12\n---\n");
    v.add("B.md", "---\nprezzo: 2.5\nquantità: 4\n---\n");
    v.add("C.md", "niente");
    let q = View::parse("formula: totale = prezzo * quantità; margine = (totale - costo) / 2; giro = giro + 1\nwhere: totale > 5\nsort: -totale\ncalc: sum(totale), avg(prezzo), count, max(margine), sum(nessuno)");
    assert_eq!(q.run(&v), [(String::new(), vec![0, 1])]);
    let e = &v.notes[0];
    assert_eq!(q.value(e, "totale"), Some(Val::Num(30.0)));
    assert_eq!(q.value(e, "margine"), Some(Val::Num(9.0)));
    assert_eq!(q.value(&v.notes[1], "margine"), None, "senza costo non si calcola");
    assert_eq!(q.value(e, "giro"), None, "le formule che si chiamano da sole finiscono");
    let t: Vec<String> = q.totals(&v.notes, &[0, 1]).iter().map(|t| t.2.show()).collect();
    assert_eq!(t, ["40", "6.25", "2", "9", "—"]);
    let bad = View::parse("formula: x = prezzo * / 2\n");
    assert_eq!(bad.value(e, "x"), None);
}

#[test]
fn obsidian_commenti_blocchi_e_lavagna() {
    let n = haiku_md::parse("Uno %%nascosto%% due ^ab12\n\n%%\n# no\n%%\n\nTre x^2\n");
    let t: Vec<String> = n.blocks.iter().map(|b| b.text()).collect();
    assert_eq!(t, ["Uno  due", "Tre x^2"]);
    let src = r#"{"nodes":[{"id":"g","type":"group","x":0,"y":0,"width":100,"height":100,"background":"a.png"}],"edges":[{"id":"e","fromNode":"g","fromSide":"right","toNode":"g","toEnd":"none"}],"metadata":{"v":[1]}}"#;
    let c = haiku_md::canvas::Canvas::parse(src);
    let out = c.write();
    for k in [r#""background":"a.png""#, r#""fromSide":"right""#, r#""toEnd":"none""#, r#""metadata":{"v":[1]}"#] {
        assert!(out.contains(k), "{out}");
    }
    assert_eq!(haiku_md::canvas::Canvas::parse(&out), c);
}
