//! Griglia: foglio nativo, con celle e formule limitate da haiku-office.
use crate::app::{App, AppKind, Ctx, Menu, MenuItem};
use crate::fs::{Fs, Id, Kind};
use crate::geom::Rect;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use alloc::{format, string::String, vec, vec::Vec};
use haiku_office::sheet::{Sheet, CELL_MAX};
use haiku_office::text::Error;

const ROWS: usize = 64;
const COLS: usize = 26;
const XML_CAP: usize = 512 * 1024;
const XLSX: u16 = 1;
const CSV: u16 = 2;
const ROW_H: i32 = 25;
const COL_W: i32 = 86;
const ROW_NO: i32 = 34;
type Grid = Sheet<ROWS, COLS>;

pub struct Griglia {
    pub file: Option<Id>,
    sheet: Grid,
    row: usize,
    col: usize,
    top: usize,
    left: usize,
    visible: (usize, usize),
    cells: Rect,
    formula: Rect,
    xlsx_btn: Rect,
    csv_btn: Rect,
    edit: Option<String>,
    pub dirty: bool,
    import_failed: bool,
    note: String,
}

fn read(sheet: &mut Grid, name: &str, data: &[u8]) -> Result<(), Error> {
    if name.to_ascii_lowercase().ends_with(".xlsx") {
        let mut xml = vec![0; XML_CAP];
        let mut shared = vec![0; XML_CAP];
        sheet.read_xlsx(data, &mut xml, &mut shared)?;
        for r in 0..ROWS {
            for c in 0..COLS {
                core::str::from_utf8(sheet.get(r, c)).map_err(|_| Error::Corrupt)?;
            }
        }
        Ok(())
    } else if name.to_ascii_lowercase().ends_with(".csv") {
        let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
        core::str::from_utf8(data).map_err(|_| Error::Corrupt)?;
        sheet.load_csv(data)
    } else {
        Err(Error::Corrupt)
    }
}

fn write(sheet: &Grid, xlsx: bool) -> Result<Vec<u8>, Error> {
    let mut out = vec![0; if xlsx { XML_CAP + 16 * 1024 } else { ROWS * COLS * (2 * CELL_MAX + 3) }];
    let n = if xlsx {
        sheet.write_xlsx(&mut vec![0; XML_CAP], &mut out)?
    } else {
        sheet.write_csv(&mut out)?
    };
    out.truncate(n);
    Ok(out)
}

fn col_name(c: usize) -> char {
    (b'A' + c as u8) as char
}

fn blank_rect() -> Rect {
    Rect::new(0, 0, 0, 0)
}

impl Griglia {
    pub fn new(fs: &Fs, file: Option<Id>) -> Self {
        let mut sheet = Sheet::new();
        let err = file.and_then(|id| {
            let Some(n) = fs.get(id) else { return Some(Error::Corrupt); };
            match &n.kind {
                Kind::Office(b) => read(&mut sheet, &n.name, b).err(),
                Kind::Text(s) | Kind::Code(s) => read(&mut sheet, &n.name, s.as_bytes()).err(),
                _ => Some(Error::Corrupt),
            }
        });
        Self {
            file,
            sheet: if err.is_some() { Sheet::new() } else { sheet },
            row: 0,
            col: 0,
            top: 0,
            left: 0,
            visible: (1, 1),
            cells: blank_rect(),
            formula: blank_rect(),
            xlsx_btn: blank_rect(),
            csv_btn: blank_rect(),
            edit: None,
            dirty: false,
            import_failed: err.is_some(),
            note: err.map_or_else(String::new, |e| format!("Apertura non riuscita: {e:?}. L’originale non è stato modificato.")),
        }
    }

    fn selected(&mut self, r: usize, c: usize) {
        self.row = r.min(ROWS - 1);
        self.col = c.min(COLS - 1);
        self.follow();
    }

    fn follow(&mut self) {
        self.top = self.top.min(self.row).max((self.row + 1).saturating_sub(self.visible.0));
        self.left = self.left.min(self.col).max((self.col + 1).saturating_sub(self.visible.1));
    }

    fn begin(&mut self, replace: bool) {
        if self.import_failed || self.edit.is_some() { return; }
        self.note.clear();
        self.edit = Some(if replace { String::new() } else {
            String::from_utf8_lossy(self.sheet.get(self.row, self.col)).into_owned()
        });
    }

    fn input(&mut self, ch: char) {
        self.begin(true);
        if let Some(s) = &mut self.edit {
            if s.len() + ch.len_utf8() <= CELL_MAX {
                s.push(ch);
                self.note.clear();
            } else {
                self.note = format!("Massimo {CELL_MAX} byte per cella.");
            }
        }
    }

    fn commit(&mut self) {
        if let Some(text) = self.edit.take() {
            if text.as_bytes() != self.sheet.get(self.row, self.col) {
                match self.sheet.set(self.row, self.col, text.as_bytes()) {
                    Ok(()) => { self.dirty = true; self.note.clear(); }
                    Err(e) => { self.note = format!("Cella non aggiornata: {e:?}"); self.edit = Some(text); }
                }
            }
        }
    }

    fn save(&mut self, cx: &mut Ctx, xlsx: bool) {
        if self.import_failed { return; }
        self.commit();
        if self.edit.is_some() { return; }
        let ext = if xlsx { "xlsx" } else { "csv" };
        match write(&self.sheet, xlsx) {
            Ok(data) => {
                if let Some(id) = crate::apps::office_files::save_copy(cx, AppKind::Griglia, self.file, data, ext) {
                    self.dirty = false;
                    let name = cx.fs.get(id).map_or("Copia", |n| n.name.as_str());
                    self.note = if cx.office_store.is_some() {
                        format!("Salvata copia: {name}")
                    } else { format!("Creata copia nella sessione: {name}") };
                } else { self.note = String::from("Copia non salvata. Le modifiche restano aperte."); }
            }
            Err(e) => self.note = format!("Esportazione non riuscita: {e:?}"),
        }
    }

    fn cell_at(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        if !self.cells.contains(x, y) { return None; }
        let r = self.top + ((y - self.cells.y) / ROW_H) as usize;
        let c = self.left + ((x - self.cells.x) / COL_W) as usize;
        (r < ROWS && c < COLS).then_some((r, c))
    }
}

impl App for Griglia {
    fn kind(&self) -> AppKind { AppKind::Griglia }

    fn title(&self, fs: &Fs) -> String {
        let name = self.file.and_then(|id| fs.get(id)).map_or("Senza titolo", |n| n.name.as_str());
        format!("Griglia · {name}{}", if self.dirty { " •" } else { "" })
    }

    fn size(&self) -> (i32, i32) { (710, 455) }
    fn min_size(&self) -> (i32, i32) { (345, 245) }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        p.fill(r, th.window);
        let xlsx = Rect::new(r.x + 8, r.y + 7, 100, 25);
        let csv = Rect::new(xlsx.r() + 6, xlsx.y, 94, 25);
        self.xlsx_btn = xlsx;
        self.csv_btn = csv;
        for (rect, label) in [(xlsx, "Salva XLSX"), (csv, "Salva CSV")] {
            p.rrect(rect, 5, th.control);
            p.text_center(rect, th.fs_small, label, if self.import_failed { th.text3 } else { th.text }, Weight::Medium);
        }
        if r.w >= 440 {
            p.text_fit(csv.r() + 9, csv.y + 4, th.fs_small, "F2 modifica · Invio conferma · Tab sposta", th.text2, (r.r() - csv.r() - 13).max(0), Weight::Regular);
        }
        let fx = Rect::new(r.x + 8, r.y + 41, r.w - 16, 25);
        self.formula = fx;
        p.rrect(fx, 5, if self.edit.is_some() { th.sel_soft } else { th.field });
        let mut bar = [0; 192];
        let displayed = if let Some(edit) = &self.edit {
            format!("{}{}  {}", col_name(self.col), self.row + 1, edit)
        } else {
            self.sheet.bar(self.row, self.col, &mut bar).ok().map_or_else(String::new, |n| String::from_utf8_lossy(&bar[..n]).into_owned())
        };
        p.text_fit(fx.x + 6, fx.y + 4, th.fs, &displayed, th.text, fx.w - 12, Weight::Regular);

        let area = Rect::new(r.x + 8, r.y + 75, r.w - 16, (r.h - 102).max(0));
        let key_h = ROW_H;
        self.cells = Rect::new(area.x + ROW_NO, area.y + key_h, (area.w - ROW_NO).max(0), (area.h - key_h).max(0));
        let vis = ((self.cells.h / ROW_H).max(1) as usize, (self.cells.w / COL_W).max(1) as usize);
        if vis != self.visible { self.visible = vis; self.follow(); }
        p.fill(area, th.field);
        let prev_clip = p.clip_to(area);
        for ri in 0..=self.visible.0 {
            let row = self.top + ri;
            if row >= ROWS { break; }
            let y = self.cells.y + ri as i32 * ROW_H;
            let number = Rect::new(area.x, y, ROW_NO, ROW_H);
            p.fill(number, th.toolbar);
            p.text_center(number, th.fs_small, &format!("{}", row + 1), th.text2, Weight::Regular);
            for ci in 0..=self.visible.1 {
                let col = self.left + ci;
                if col >= COLS { break; }
                let cell = Rect::new(self.cells.x + ci as i32 * COL_W, y, COL_W, ROW_H);
                let current = (row, col) == (self.row, self.col);
                if current { p.fill(cell, th.sel_soft); }
                p.fill(Rect::new(cell.x, cell.b() - 1, cell.w, 1), th.sep);
                p.fill(Rect::new(cell.r() - 1, cell.y, 1, cell.h), th.sep);
                let raw = self.sheet.get(row, col);
                let (shown, ink) = if raw.first() == Some(&b'=') {
                    if let Some(e) = self.sheet.short(row, col) { (String::from(e), th.red) }
                    else { (self.sheet.value(row, col).map_or_else(String::new, |v| format!("{v}")), th.text) }
                } else { (String::from_utf8_lossy(raw).replace('\n', " "), th.text) };
                p.text_fit(cell.x + 5, cell.y + 4, th.fs_small, &shown, ink, cell.w - 10, Weight::Regular);
                if current { p.stroke(cell, 0, 1, th.accent); }
            }
        }
        p.fill(Rect::new(area.x, area.y, area.w, key_h), th.toolbar);
        for i in 0..=self.visible.1 {
            let c = self.left + i;
            if c >= COLS { break; }
            let col = Rect::new(self.cells.x + i as i32 * COL_W, area.y, COL_W, key_h);
            p.text_center(col, th.fs_small, &format!("{}", col_name(c)), th.text2, Weight::Medium);
        }
        p.restore(prev_clip);
        let fallback = if self.dirty { "Modificato · l’originale non verrà sovrascritto" } else { "64 righe · colonne A–Z · 24 byte per cella" };
        let status = if self.note.is_empty() { fallback } else { &self.note };
        p.text_fit(area.x, area.b() + 3, th.fs_small, status, if self.import_failed { th.red } else { th.text2 }, area.w, Weight::Regular);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        if self.xlsx_btn.contains(x, y) { self.save(cx, true); }
        else if self.csv_btn.contains(x, y) { self.save(cx, false); }
        else if self.formula.contains(x, y) { self.begin(false); }
        else if let Some((r, c)) = self.cell_at(x, y) {
            if (r, c) != (self.row, self.col) { self.commit(); self.selected(r, c); }
            if clicks >= 2 { self.begin(false); }
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.commit();
        self.selected(self.row.saturating_add_signed(-(d.signum() as isize) * 3), self.col);
    }

    fn key(&mut self, cx: &mut Ctx, key: Key, mods: Mods) -> bool {
        if mods.cmd() {
            match key {
                Key::Char('s' | 'S') => { self.save(cx, !mods.shift); return true; }
                _ => return false,
            }
        }
        match key {
            Key::Esc if self.edit.take().is_some() => { self.note.clear(); }
            Key::F(2) => self.begin(false),
            Key::Backspace if self.edit.is_some() => { if let Some(s) = &mut self.edit { s.pop(); } }
            Key::Delete | Key::Backspace if !self.import_failed && self.edit.is_none() => {
                if !self.sheet.get(self.row, self.col).is_empty() && self.sheet.set(self.row, self.col, b"").is_ok() { self.dirty = true; }
            }
            Key::Char(c) if !c.is_control() => self.input(c),
            Key::Enter | Key::Tab | Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End | Key::PgUp | Key::PgDn => {
                self.commit();
                let (r, c) = (self.row, self.col);
                let (nr, nc) = match key {
                    Key::Up => (r.saturating_sub(1), c),
                    Key::Enter if mods.shift => (r.saturating_sub(1), c),
                    Key::Enter | Key::Down => (r + 1, c),
                    Key::Left => (r, c.saturating_sub(1)),
                    Key::Tab if mods.shift && c == 0 => (r.saturating_sub(1), COLS - 1),
                    Key::Tab if mods.shift => (r, c.saturating_sub(1)),
                    Key::Tab if c + 1 == COLS => (r + 1, 0),
                    Key::Tab | Key::Right => (r, c + 1),
                    Key::Home => (r, 0),
                    Key::End => (r, COLS - 1),
                    Key::PgUp => (r.saturating_sub(self.visible.0), c),
                    Key::PgDn => (r + self.visible.0, c),
                    _ => (r, c),
                };
                self.selected(nr, nc);
            }
            _ => return false,
        }
        true
    }

    fn typing(&self) -> bool { !self.import_failed }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("File", vec![
            MenuItem::new("Salva copia XLSX", "Ctrl S", XLSX).enabled(!self.import_failed),
            MenuItem::new("Salva copia CSV", "Ctrl Maiusc S", CSV).enabled(!self.import_failed),
        ])]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if matches!(id, XLSX | CSV) { self.save(cx, id == XLSX); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_round_trips_csv_and_xlsx() {
        let mut grid = Grid::new();
        grid.set(0, 0, b"12").unwrap();
        grid.set(0, 1, b"=A1/3").unwrap();
        grid.set(1, 0, "Caffè, \"caldo\"".as_bytes()).unwrap();
        grid.set(ROWS - 1, COLS - 1, b"fine").unwrap();
        for (xlsx, name) in [(false, "foglio.CSV"), (true, "foglio.XLSX")] {
            let bytes = write(&grid, xlsx).unwrap();
            if xlsx {
                let mut xml = vec![0; XML_CAP];
                let n = haiku_office::zip::extract(&bytes, b"xl/worksheets/sheet1.xml", &mut xml).unwrap();
                let xml = core::str::from_utf8(&xml[..n]).unwrap();
                assert!(xml.contains("<c r=\"A1\"><v>12</v></c>"));
                assert!(xml.contains("<c r=\"B1\"><f>A1/3</f></c>"));
            }
            let mut reread = Grid::new();
            read(&mut reread, name, &bytes).unwrap();
            assert_eq!(reread.value(0, 1), Some(4.0));
            assert_eq!(reread.get(0, 1), b"=A1/3");
            assert_eq!(reread.get(1, 0), "Caffè, \"caldo\"".as_bytes());
            assert_eq!(reread.get(ROWS - 1, COLS - 1), b"fine");
        }
    }

    #[test]
    fn invalid_import_does_not_overwrite_existing_cells() {
        let mut grid = Grid::new();
        grid.set(0, 0, b"originale").unwrap();
        assert!(read(&mut grid, "foglio.xlsx", b"non uno zip").is_err());
        assert_eq!(grid.get(0, 0), b"originale");
        assert!(read(&mut grid, "foglio.csv", b"\"senza chiusura").is_err());
        assert_eq!(grid.get(0, 0), b"originale");
    }
}
