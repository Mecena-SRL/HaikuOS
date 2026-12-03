//! Utsushi (映): montaggio video. Documento: il progetto, una sequenza di clip (file e
//! intervallo in ms). Per ora si monta la lista; il rendering del filmato non c'è ancora.
use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};
use alloc::{format, string::String, vec::Vec};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clip {
    pub path: String,
    /// Intervallo usato del file, in ms.
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Project {
    pub clips: Vec<Clip>,
}

impl Project {
    pub fn ms(&self) -> u32 {
        self.clips.iter().map(|c| c.to - c.from).sum()
    }
    /// Una riga per clip: percorso, inizio, fine.
    pub fn to_text(&self) -> String {
        self.clips.iter().map(|c| format!("{}\t{}\t{}\n", c.path, c.from, c.to)).collect()
    }
    pub fn from_text(s: &str) -> Result<Project, String> {
        let clip = |l: &str| match l.split('\t').collect::<Vec<_>>()[..] {
            [p, a, b] => match (a.parse(), b.parse()) {
                (Ok(from), Ok(to)) if from <= to => Ok(Clip { path: p.into(), from, to }),
                _ => Err(format!("riga rotta / bad line: {l}")),
            },
            _ => Err(format!("riga rotta / bad line: {l}")),
        };
        Ok(Project { clips: s.lines().filter(|l| !l.is_empty()).map(clip).collect::<Result<_, _>>()? })
    }
}

fn index(s: &State, a: &Value) -> Result<usize, String> {
    let i = int(a, "index").ok_or("manca 'index' / missing 'index'")?;
    (0..s.project.clips.len() as i64).contains(&i).then_some(i as usize).ok_or_else(|| format!("clip {i} assente / no clip {i}"))
}

fn add(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "")?;
    let len = (s.load)(path).and_then(|b| nagare::probe::probe(&b)).map(|i| i.ms as u32);
    let from = int(a, "from").unwrap_or(0).max(0) as u32;
    let to = int(a, "to").map(|t| t.clamp(0, u32::MAX as i64) as u32).or(len).ok_or("manca 'to' e il file non dà la durata / missing 'to'")?;
    if to <= from {
        return Err("intervallo vuoto / empty range".into());
    }
    s.project.clips.push(Clip { path: path.into(), from, to });
    Ok(format!("clip {}: {path} {from}–{to} ms", s.project.clips.len() - 1))
}

fn trim(s: &mut State, a: &Value) -> Result<String, String> {
    let i = index(s, a)?;
    let c = &mut s.project.clips[i];
    let ms = |k: &str, d: u32| int(a, k).map_or(d, |v| v.clamp(0, u32::MAX as i64) as u32);
    let (from, to) = (ms("from", c.from), ms("to", c.to));
    if to <= from {
        return Err("intervallo vuoto / empty range".into());
    }
    (c.from, c.to) = (from, to);
    Ok(format!("clip {i}: {from}–{to} ms"))
}

fn moveto(s: &mut State, a: &Value) -> Result<String, String> {
    let i = index(s, a)?;
    let to = (int(a, "to").ok_or("manca 'to' / missing 'to'")?.max(0) as usize).min(s.project.clips.len() - 1);
    let c = s.project.clips.remove(i);
    s.project.clips.insert(to, c);
    Ok(format!("clip {i} → {to}"))
}

fn remove(s: &mut State, a: &Value) -> Result<String, String> {
    let i = index(s, a)?;
    Ok(format!("tolta / removed {}", s.project.clips.remove(i).path))
}

fn show(s: &mut State, _: &Value) -> Result<String, String> {
    let mut o = format!("{} clip, {} ms\n", s.project.clips.len(), s.project.ms());
    for (i, c) in s.project.clips.iter().enumerate() {
        o += &format!("{i}\t{}\t{}–{} ms\n", c.path, c.from, c.to);
    }
    Ok(o)
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "utsushi_add", desc: "Aggiunge una clip in fondo (from/to in ms; senza 'to' usa la durata del file) / Append a clip", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"from":{"type":"integer"},"to":{"type":"integer"}},"required":["path"]}"#, run: add },
        Tool { name: "utsushi_trim", desc: "Cambia inizio e fine di una clip / Trim a clip", schema: r#"{"type":"object","properties":{"index":{"type":"integer"},"from":{"type":"integer"},"to":{"type":"integer"}},"required":["index"]}"#, run: trim },
        Tool { name: "utsushi_move", desc: "Sposta una clip in un'altra posizione / Reorder a clip", schema: r#"{"type":"object","properties":{"index":{"type":"integer"},"to":{"type":"integer"}},"required":["index","to"]}"#, run: moveto },
        Tool { name: "utsushi_remove", desc: "Toglie una clip / Remove a clip", schema: r#"{"type":"object","properties":{"index":{"type":"integer"}},"required":["index"]}"#, run: remove },
        Tool { name: "utsushi_show", desc: "Mostra la sequenza / Show the timeline", schema: r#"{"type":"object","properties":{}}"#, run: show },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn timeline() {
        let mut s = State::default();
        assert!(add(&mut s, &parse(r#"{"path":"a.mp4"}"#).unwrap()).is_err());
        add(&mut s, &parse(r#"{"path":"a.mp4","to":3000}"#).unwrap()).unwrap();
        add(&mut s, &parse(r#"{"path":"b.mp4","from":500,"to":1500}"#).unwrap()).unwrap();
        moveto(&mut s, &parse(r#"{"index":1,"to":0}"#).unwrap()).unwrap();
        trim(&mut s, &parse(r#"{"index":1,"from":1000}"#).unwrap()).unwrap();
        assert_eq!(s.project.clips[0].path, "b.mp4");
        assert_eq!(s.project.ms(), 1000 + 2000);
        assert_eq!(Project::from_text(&s.project.to_text()).unwrap(), s.project);
        assert!(trim(&mut s, &parse(r#"{"index":5}"#).unwrap()).is_err());
    }
}
