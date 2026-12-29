//! Il caricatore di programmi e librerie NE: segmenti, nomi esportati, correzioni, partenza.
use super::*;
use alloc::format;

const BAD: &str = "programma Windows rovinato";

/// Un programma o una libreria in memoria; la maniglia è il selettore dei suoi dati.
pub(crate) struct Module {
    pub name: Vec<u8>,
    pub path: String,
    pub handle: u16,
    /// Mucchio locale: segmento dei dati, inizio e fine.
    pub heap: (u16, u16, u16),
    /// Punti d'ingresso (numero, selettore, posizione) e nomi esportati (maiuscoli, numero).
    entries: Vec<(u16, u16, u16)>,
    names: Vec<(Vec<u8>, u16)>,
}

impl Module {
    pub fn export(&self, ordinal: u16) -> Option<(u16, u16)> { self.entries.iter().find(|e| e.0 == ordinal).map(|e| (e.1, e.2)) }
    pub fn by_name(&self, name: &[u8]) -> Option<(u16, u16)> {
        self.names.iter().find(|n| n.0.eq_ignore_ascii_case(name)).and_then(|n| self.export(n.1))
    }
}

/// Il nome di un modulo da un percorso o da un nome di file: senza cartella e senza estensione, maiuscolo.
pub(crate) fn stem(path: &[u8]) -> Vec<u8> {
    let file = path.rsplit(|&c| c == b'\\' || c == b':').next().unwrap_or_default();
    file.split(|&c| c == b'.').next().unwrap_or_default().to_ascii_uppercase()
}

/// Quello che un NE porta con sé per partire.
struct Loaded { index: usize, cs: u16, ip: u16, ss: u16, sp: u16, stack: u16, local: u16 }

impl Pc {
    /// Carica un programma NE (con le librerie che vuole) e lo prepara a partire.
    pub(crate) fn start_ne(&mut self, image: &[u8], name: &str) -> Result<(), &'static str> {
        if self.hw.ram.len() <= 0x12_0000 { self.extended(8 << 20); }
        self.cpu = Cpu::default();
        self.win = Win::default();
        self.open_ldt();
        // PSP, riga di comando vuota e, dopo, l'ambiente con il percorso del programma in fondo.
        let psp = self.dos_alloc(48).map_err(|_| "memoria insufficiente")?;
        let at = (psp as usize) << 4;
        self.hw.ram[at..at + 768].fill(0);
        self.hw.ram[at..at + 2].copy_from_slice(&[0xcd, 0x20]);
        self.win.psp = self.new_desc(at as u32, 0x2ff, 0xf2, false);
        let env = alloc::format!("PATH=C:\\WINDOWS\0TEMP=C:\\WINDOWS\\TEMP\0\0\x01\0C:\\{name}\0");
        let n = env.len().min(511);
        self.hw.ram[at + 0x100..at + 0x100 + n].copy_from_slice(&env.as_bytes()[..n]);
        self.win.env = self.new_desc(at as u32 + 0x100, 0x1ff, 0xf2, false);
        self.hw.ram[at + 0x2c..at + 0x2e].copy_from_slice(&self.win.env.to_le_bytes());
        self.win.stubs = self.new_desc(0xf0000, 0xffff, 0xfa, false);
        self.hw.ram[0xf0000 + API as usize..0xf0000 + NEXT as usize + 1].fill(0xf4);

        let main = self.load_ne(image, format!("C:\\{name}"), false)?;
        self.win.data = self.win.modules[main.index].handle;
        for (s, v) in [(CS, main.cs), (SS, main.ss), (DS, self.win.data), (ES, self.win.psp)] {
            self.cpu.load(&mut self.hw, s, v).map_err(|_| BAD)?;
        }
        self.cpu.ip = main.ip as u32;
        self.cpu.r[SP] = main.sp as u32;
        self.cpu.r[BX] = main.stack as u32;
        self.cpu.r[CX] = main.local as u32;
        self.cpu.r[DI] = self.win.data as u32;
        self.cpu.flags |= IF;
        self.screen();
        self.state = State::Running;
        // Prima del programma si avviano le librerie, poi si rimettono i registri di partenza.
        let inits = core::mem::take(&mut self.win.inits);
        if !inits.is_empty() {
            let mut todo: VecDeque<Step> = inits.into_iter().map(|i| Step::Init(i.0, i.1, i.2, i.3)).collect();
            todo.push_back(self.save_regs());
            self.win.cont.push(Cont { back: (main.cs, main.ip), ret: None, todo, last: 0 });
            self.advance();
        }
        Ok(())
    }

    /// La maniglia di una libreria: se non è già in memoria si cerca il file accanto al programma e in Windows.
    pub(crate) fn library(&mut self, name: &[u8]) -> Option<usize> {
        let short = stem(name);
        if let Some(i) = self.win.modules.iter().position(|m| m.name == short) { return Some(i); }
        let mut file: String = name.iter().map(|&c| c as char).collect();
        if !file.rsplit('\\').next()?.contains('.') { file.push_str(".DLL"); }
        let beside = self.win.modules.first().map(|m| m.path.rsplit_once('\\').map_or(String::new(), |p| String::from(p.0)));
        let tries = if file.contains(['\\', ':']) { alloc::vec![file] } else {
            alloc::vec![format!("{}\\{file}", beside.unwrap_or_default()), format!("C:\\WINDOWS\\{file}"), format!("C:\\WINDOWS\\SYSTEM\\{file}")]
        };
        for path in tries {
            let dos = self.path(&path);
            let Some(i) = self.find_file(&dos) else { continue };
            if self.size_of(i) > 4 << 20 || !self.bring(i) { return None; }
            let mut image = alloc::vec![0; self.size_of(i)];
            let n = self.read_file(i, 0, &mut image);
            let full = if dos.starts_with("D:") { dos } else { format!("C:\\{dos}") };
            return self.load_ne(&image[..n], full, true).ok().map(|l| l.index);
        }
        None
    }

    fn load_ne(&mut self, image: &[u8], path: String, library: bool) -> Result<Loaded, &'static str> {
        let byte = |i: usize| image.get(i).copied().ok_or(BAD);
        let word = |i: usize| Ok::<u16, &str>(u16::from_le_bytes([byte(i)?, byte(i + 1)?]));
        let ne = word(0x3c)? as usize | (word(0x3e)? as usize) << 16;
        if image.get(ne..ne.saturating_add(2)) != Some(b"NE") { return Err(BAD); }
        let count = word(ne + 0x1c)? as usize;
        let table = ne + word(ne + 0x22)? as usize;
        let shift = word(ne + 0x32)?.min(15);
        let auto = word(ne + 0x0e)? as usize;
        let (ss, mut sp) = (word(ne + 0x1a)? as usize, word(ne + 0x18)?);
        let (local, stack) = (word(ne + 0x10)?, word(ne + 0x12)? as usize);
        let mut heap_end = 0;

        // I segmenti, ognuno col suo selettore. Quello dei dati è intero: dopo la pila c'è il mucchio locale.
        let mut segs = Vec::new();
        for n in 0..count.min(250) {
            let e = table + n * 8;
            let (sector, len, flags, min) = (word(e)? as usize, word(e + 2)? as usize, word(e + 4)?, word(e + 6)? as usize);
            let len = if len == 0 && sector != 0 { 0x10000 } else { len };
            let fixed = len.max(if min == 0 { 0x10000 } else { min });
            let size = if n + 1 == auto { 0x10000 } else { fixed };
            if n + 1 == auto {
                if sp == 0 && ss == auto { sp = ((fixed + stack) & 0xfffe) as u16; }
                heap_end = (fixed + stack + 16).min(0xfff0) as u16 & !3;
            }
            let base = self.take_ext(size as u32).ok_or("memoria insufficiente")?;
            let from = sector << shift;
            if sector != 0 {
                let bytes = image.get(from..from + len).ok_or(BAD)?;
                self.hw.ram[base as usize..base as usize + len].copy_from_slice(bytes);
            }
            let access = if flags & 1 != 0 { 0xf2 } else { 0xfa };
            let sel = self.new_desc(base, size as u32 - 1, access, false);
            if sel == 0 { return Err("memoria insufficiente"); }
            segs.push((sel, base, size, from + len, flags));
        }
        let sel = |n: usize| segs.get(n.wrapping_sub(1)).map(|s| s.0).ok_or(BAD);
        let data = if auto != 0 { sel(auto)? } else { 0 };

        // La tabella dei punti d'ingresso: (numero, segmento, posizione, indicatori).
        let mut entries = Vec::new();
        let (mut at, mut ordinal) = (ne + word(ne + 4)? as usize, 1u16);
        let end = at + word(ne + 6)? as usize;
        while at + 1 < end && byte(at)? != 0 {
            let (k, seg) = (byte(at)?, byte(at + 1)?);
            at += 2;
            for _ in 0..k {
                if seg == 0xff {
                    entries.push((ordinal, byte(at + 3)? as usize, word(at + 4)?, byte(at)?));
                    at += 6;
                } else if seg != 0 {
                    entries.push((ordinal, seg as usize, word(at + 1)?, byte(at)?));
                    at += 3;
                }
                ordinal = ordinal.wrapping_add(1);
            }
        }
        // I nomi esportati: la tabella residente (il primo è il nome del modulo) e quella che sta nel file.
        let mut names = Vec::new();
        for mut at in [ne + word(ne + 0x26)? as usize, word(ne + 0x2c)? as usize | (word(ne + 0x2e)? as usize) << 16] {
            while let Some(&n) = image.get(at).filter(|&&n| n != 0 && at != 0) {
                let n = n as usize;
                names.push((image.get(at + 1..at + 1 + n).ok_or(BAD)?.to_ascii_uppercase(), word(at + 1 + n)?));
                at += n + 3;
            }
        }
        let name = names.first().map_or_else(|| stem(path.as_bytes()), |n| n.0.clone());
        let entries: Vec<(u16, u16, u16, u8)> = entries.into_iter().filter_map(|e| Some((e.0, sel(e.1).ok()?, e.2, e.3))).collect();
        let index = self.win.modules.len();
        if index >= 32 { return Err("troppe librerie"); }
        let handle = if data != 0 { data } else { sel(1)? };
        self.win.modules.push(Module {
            name, path, handle, heap: (data, heap_end, 0xfff0),
            entries: entries.iter().map(|e| (e.0, e.1, e.2)).collect(), names,
        });

        for &(_, base, size, mut at, flags) in &segs {
            if flags & 0x100 == 0 { continue; }
            let n = word(at)?;
            at += 2;
            for _ in 0..n {
                let (kind, how) = (byte(at)?, byte(at + 1)?);
                let mut off = word(at + 2)?;
                let (a, b) = (word(at + 4)?, word(at + 6)?);
                at += 8;
                let (seg, value) = match how & 3 {
                    0 if a & 0xff == 0xff => { let e = entries.iter().find(|e| e.0 == b).ok_or(BAD)?; (e.1, e.2) }
                    0 => (sel((a & 0xff) as usize)?, b),
                    kind @ (1 | 2) => {
                        let text = |at: usize| image.get(at + 1..at + 1 + byte(at)? as usize).ok_or(BAD);
                        let imported = ne + word(ne + 0x2a)? as usize;
                        let module = text(imported + word(ne + word(ne + 0x28)? as usize + (a as usize).wrapping_sub(1) * 2)? as usize)?;
                        let symbol = if kind == 2 { Some(text(imported + b as usize)?) } else { None };
                        self.import(module, b, symbol)?
                    }
                    // Correzioni per la virgola mobile: il coprocessore c'è già.
                    _ => continue,
                };
                // La posizione è la testa di una catena, salvo nelle correzioni che si sommano.
                for _ in 0..0x8000 {
                    if off as usize + 2 > size { return Err(BAD); }
                    let p = base + off as u32;
                    let next = self.peek(p, 2) as u16;
                    let add = if how & 4 != 0 { next } else { 0 };
                    match kind {
                        0 => self.poke(p, 1, value.wrapping_add(add) as u32),
                        2 => self.poke(p, 2, seg as u32),
                        3 => { self.poke(p, 2, value.wrapping_add(add) as u32); self.poke(p + 2, 2, seg as u32) }
                        5 => self.poke(p, 2, value.wrapping_add(add) as u32),
                        _ => return Err(BAD),
                    }
                    if how & 4 != 0 || next == 0xffff { break; }
                    off = next;
                }
            }
        }

        self.load_resources(image, ne, handle);
        let (code, ip) = (word(ne + 0x16)? as usize, word(ne + 0x14)?);
        if library {
            // Le funzioni esportate di una libreria caricano da sé i suoi dati: `mov ax,ds` diventa `mov ax,DGROUP`.
            for e in &entries {
                let p = self.base_of(e.1) + e.2 as u32;
                let head = [self.peek(p, 1), self.peek(p + 1, 1), self.peek(p + 2, 1)];
                if data != 0 && (head == [0x1e, 0x58, 0x90] || head == [0x8c, 0xd8, 0x90]) {
                    self.poke(p, 1, 0xb8);
                    self.poke(p + 1, 2, data as u32);
                }
            }
            if code != 0 { self.win.inits.push(((sel(code)?, ip), handle, data, local)); }
            return Ok(Loaded { index, cs: 0, ip, ss: 0, sp: 0, stack: 0, local });
        }
        if sp == 0 { sp = (segs.get(ss.wrapping_sub(1)).ok_or(BAD)?.2 - 2) as u16; }
        Ok(Loaded { index, cs: sel(code)?, ip, ss: sel(ss)?, sp, stack: stack as u16, local })
    }

    /// L'indirizzo di una funzione importata: di una libreria vera, o un tappo per quelle di Windows.
    fn import(&mut self, module: &[u8], ordinal: u16, symbol: Option<&[u8]>) -> Result<(u16, u16), &'static str> {
        let Some(m) = MODULES.iter().position(|m| m.as_bytes() == module).map(|m| m as u8) else {
            let i = self.library(module).ok_or("il programma vuole una DLL che non c'è")?;
            let l = &self.win.modules[i];
            return symbol.map_or_else(|| l.export(ordinal), |s| l.by_name(s)).ok_or("nella DLL manca una funzione");
        };
        if symbol.is_some() { return Err("importazione per nome da Windows: ancora non c'è"); }
        Ok(match (m, ordinal) {
            // Costanti travestite da funzioni: __AHSHIFT, __AHINCR, __WINFLAGS.
            (KERNEL, 113) => (0, 3),
            (KERNEL, 114) => (0, 8),
            (KERNEL, 178) => (0, 0x0425),
            _ => self.stub(m, ordinal),
        })
    }

    /// Il tappo di una funzione di Windows.
    pub(crate) fn stub(&mut self, module: u8, n: u16) -> (u16, u16) {
        let i = self.win.imports.iter().position(|&x| x == (module, n)).unwrap_or(self.win.imports.len());
        if i == self.win.imports.len() { self.win.imports.push((module, n)); }
        (self.win.stubs, API + i as u16)
    }
}
