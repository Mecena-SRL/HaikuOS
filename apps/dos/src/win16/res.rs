//! Le risorse di un NE: menu, dialoghi, immagini e icone.
use super::*;

pub(crate) struct Res { module: u16, kind: u16, id: u16, name: Vec<u8>, data: Vec<u8> }

pub(crate) const BITMAP: u16 = 2;
pub(crate) const ICON: u16 = 3;
pub(crate) const MENU: u16 = 4;
pub(crate) const DIALOG: u16 = 5;
pub(crate) const GROUP_ICON: u16 = 14;

impl Pc {
    pub(crate) fn load_resources(&mut self, image: &[u8], ne: usize, module: u16) {
        let word = |i: usize| image.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]])) as usize;
        let (table, names) = (ne + word(ne + 0x24), ne + word(ne + 0x26));
        if table == names { return; }
        let shift = word(table).min(15);
        let mut at = table + 2;
        while word(at) != 0 {
            let (kind, count) = (word(at), word(at + 2));
            at += 8;
            for _ in 0..count {
                let (start, len, id) = (word(at) << shift, word(at + 2) << shift, word(at + 6));
                at += 12;
                let name = if id & 0x8000 != 0 { Vec::new() } else {
                    let p = table + id;
                    let n = image.get(p).copied().unwrap_or(0) as usize;
                    image.get(p + 1..p + 1 + n).unwrap_or_default().to_vec()
                };
                let data = image.get(start..(start + len).min(image.len())).unwrap_or_default().to_vec();
                self.win.res.push(Res { module, kind: kind as u16 & 0x7fff, id: if id & 0x8000 != 0 { id as u16 & 0x7fff } else { 0 }, name, data });
            }
        }
    }
    /// La risorsa chiamata per nome, `"#numero"` o `MAKEINTRESOURCE`.
    pub(crate) fn resource(&mut self, kind: u16, name: u32) -> Option<Vec<u8>> {
        let (mut id, mut text) = (0, Vec::new());
        if name >> 16 == 0 { id = name as u16; } else {
            text = self.string(name);
            if let Some(n) = text.strip_prefix(b"#") { id = n.iter().fold(0, |v, &c| v * 10 + c.wrapping_sub(b'0') as u16); }
        }
        self.res_find(|r| r.kind == kind && (id != 0 && r.id == id || !text.is_empty() && r.name.eq_ignore_ascii_case(&text)))
    }
    /// Prima nel modulo chiesto, poi in tutti.
    fn res_find(&self, wanted: impl Fn(&Res) -> bool) -> Option<Vec<u8>> {
        let all = || self.win.res.iter().filter(|r| wanted(r));
        all().find(|r| r.module == self.win.inst).or_else(|| all().next()).map(|r| r.data.clone())
    }
    pub(crate) fn resource_id(&self, kind: u16, id: u16) -> Option<Vec<u8>> {
        self.res_find(|r| r.kind == kind && r.id == id)
    }
}
