//! Il Program Manager, per quello che gli chiedono gli installatori: creare un gruppo e metterci le icone, via DDEML o
//! coi messaggi `WM_DDE_*`. Qui le richieste si leggono soltanto e restano in `Pc::shortcuts`.
use super::*;
use alloc::format;
use alloc::vec::Vec;

/// La finestra finta del Program Manager.
const PROGMAN: u16 = 0xfff0;
const INITIATE: u16 = 0x3e0;
const TERMINATE: u16 = 0x3e1;
const ACK: u16 = 0x3e4;
const EXECUTE: u16 = 0x3e8;

/// Un'icona chiesta al Program Manager.
#[derive(Default, Debug, PartialEq)]
pub struct Shortcut {
    pub group: String,
    pub name: String,
    pub program: String,
    pub args: String,
    pub dir: String,
    pub icon: String,
}

impl Pc {
    /// `[CreateGroup(G)][AddItem(riga,nome,icona,numero,x,y,cartella)]`
    fn progman(&mut self, text: &[u8]) {
        let text: String = text.iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
        let mut rest = text.as_str();
        while let Some((_, tail)) = rest.split_once('[') {
            let Some((verb, tail)) = tail.split_once('(') else { return };
            let (mut args, mut quoted, mut end) = (alloc::vec![String::new()], false, tail.len());
            for (i, c) in tail.char_indices() {
                match c {
                    '"' => quoted = !quoted,
                    ',' if !quoted => args.push(String::new()),
                    ')' if !quoted => { end = i; break; }
                    _ => if let Some(a) = args.last_mut() { a.push(c) },
                }
            }
            rest = &tail[end..];
            let mut arg = args.into_iter().map(|a| String::from(a.trim()));
            let mut next = || arg.next().unwrap_or_default();
            let verb = verb.trim();
            if verb.eq_ignore_ascii_case("CreateGroup") || verb.eq_ignore_ascii_case("ShowGroup") {
                self.win.group = next();
            } else if verb.eq_ignore_ascii_case("AddItem") && self.shortcuts.len() < 256 {
                let (line, name, icon, ..) = (next(), next(), next(), next(), next(), next());
                let dir = next();
                let (program, args) = line.split_once(' ').unwrap_or((&line, ""));
                let name = if name.is_empty() { program.rsplit(['\\', ':']).next().unwrap_or("").into() } else { name };
                self.shortcuts.push(Shortcut { group: self.win.group.clone(), name, program: program.into(), args: args.into(), dir, icon });
            }
        }
    }

    fn global_text(&mut self, sel: u16) -> Vec<u8> {
        let base = self.base_of(sel);
        (0..4096).map(|i| self.hw.read(base + i)).take_while(|&c| c != 0).collect()
    }

    /// DDEML: i numeri delle maniglie non contano, conta solo il testo di `XTYP_EXECUTE`.
    pub(super) fn ddeml(&mut self, n: u16, a: &Args) -> u32 {
        match n {
            // DdeInitialize: scrive il numero dell'istanza.
            2 => { let at = self.far(a.l(0)); self.poke(at, 4, 1); 0 }
            // DdeConnect e DdeCreateStringHandle.
            7 | 21 => 1,
            // DdeCreateDataHandle.
            14 => {
                let (at, len) = (self.far(a.l(1)), a.l(2).min(4096));
                let data = (0..len).map(|i| self.hw.read(at + i)).collect();
                self.win.dde_data.push(data);
                self.win.dde_data.len() as u32
            }
            // DdeClientTransaction.
            11 => {
                if a.w(5) == 0x4050 {
                    let text = if a.l(1) == u32::MAX {
                        self.win.dde_data.get((a.l(0) as usize).wrapping_sub(1)).cloned().unwrap_or_default()
                    } else { self.string(a.l(0)) };
                    self.progman(&text);
                }
                1
            }
            20 => 0,
            _ => 1,
        }
    }

    /// Atomi e messaggi DDE verso il Program Manager.
    pub(super) fn dde(&mut self, n: u16, a: &Args) -> Option<Out> {
        Some(match (n, a.w(0), a.w(1)) {
            // GlobalAddAtom, GlobalDeleteAtom, GlobalFindAtom, GlobalGetAtomName.
            (268 | 270, ..) => {
                let s: String = self.string(a.l(0)).iter().map(|&c| c as char).collect();
                let i = self.win.atoms.iter().position(|x| x.eq_ignore_ascii_case(&s));
                let i = i.or_else(|| (n == 268 && self.win.atoms.len() < 256).then(|| { self.win.atoms.push(s); self.win.atoms.len() - 1 }));
                Out::Ret(i.map_or(0, |i| 0xc000 + i as u32))
            }
            (269, ..) => Out::Ret(0),
            (271, atom, _) => {
                let s = self.win.atoms.get(atom.wrapping_sub(0xc000) as usize).map_or_else(|| format!("#{atom}"), String::clone);
                Out::Ret(self.put_string(a.l(1), s.as_bytes(), a.w(2) as usize))
            }
            // SendMessage a tutti: risponde solo il Program Manager.
            (111, 0xffff, INITIATE) => {
                let app = self.win.atoms.get((a.l(3) as u16).wrapping_sub(0xc000) as usize);
                if app.is_some_and(|s| !s.eq_ignore_ascii_case("PROGMAN")) { return Some(Out::Ret(0)); }
                Out::Do(alloc::vec![Step::Msg([a.w(2) as u32, ACK as u32, PROGMAN as u32, a.l(3)])], Some(0))
            }
            // PostMessage (e SendMessage) al Program Manager.
            (110 | 111, PROGMAN, m) => {
                let (client, l) = (a.w(2), a.l(3));
                if m == EXECUTE {
                    let text = self.global_text((l >> 16) as u16);
                    self.progman(&text);
                    self.win.queue.push_back([client as u32, ACK as u32, PROGMAN as u32, l & 0xffff_0000 | 0x8000]);
                } else if m == TERMINATE {
                    self.win.queue.push_back([client as u32, TERMINATE as u32, PROGMAN as u32, 0]);
                }
                Out::Ret(1)
            }
            (110, h, m) => { self.win.queue.push_back([h as u32, m as u32, a.w(2) as u32, a.l(3)]); Out::Ret(1) }
            _ => return None,
        })
    }
}
