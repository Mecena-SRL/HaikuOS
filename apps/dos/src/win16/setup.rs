//! Le funzioni che usano gli installatori (e non solo): geometria delle finestre, mucchio locale, `Catch`/`Throw`,
//! caratteri, e i moduli che qui non hanno niente da dire (VER, TOOLHELP).
use crate::RATE;
use super::*;
use alloc::vec::Vec;

impl Pc {
    fn local_size(&self, seg: u16, h: u16) -> u16 { self.win.locals.iter().find(|l| (l.0, l.1) == (seg, h)).map_or(0, |l| l.2) }

    pub(super) fn extra(&mut self, module: u8, n: u16, a: &Args, stub: u16) -> Option<Out> {
        let h = a.w(0);
        let ds = self.cpu.seg[DS].sel | 1;
        // MMSYSTEM.sndPlaySound.
        if (module, n) == (8, 2) { return Some(self.play_sound(a.l(0), a.w(1))); }
        Some(Out::Ret(match (module, n) {
            // waveOutGetNumDevs; waveOutOpen risponde «occupato», così chi lo usa va avanti muto.
            (8, 401) => 1,
            (8, 404) => 4,
            // MessageBeep: un bip breve.
            (USER, 104) => {
                self.hw.sound.stop();
                self.hw.sound.wave.extend((0..RATE / 8).map(|i| if i % 28 < 14 { 6000 } else { -6000 }));
                1
            }
            // FatalExit, FatalAppExit, ExitWindows.
            (KERNEL, 1 | 137) | (USER, 7) => { self.quit(0); 0 }
            // LocalReAlloc, LocalLock, LocalUnlock, LocalSize: i blocchi non si spostano mai da soli.
            (KERNEL, 6) => {
                let (old, size) = (self.local_size(ds, h), (a.w(1).max(1) as u32 + 3) & !3);
                let base = self.base_of(ds);
                let end = self.win.modules.iter().find(|m| m.heap.0 == ds).map_or(0, |m| m.heap.2 as u32);
                let next = self.win.locals.iter().filter(|l| l.0 == ds && l.1 > h).map(|l| l.1 as u32).min().unwrap_or(end);
                if old == 0 { return Some(Out::Ret(0)); }
                if h as u32 + size <= next {
                    if let Some(l) = self.win.locals.iter_mut().find(|l| (l.0, l.1) == (ds, h)) { l.2 = size as u16; }
                    h as u32
                } else {
                    let new = self.local_alloc(ds, size as u16, true);
                    if new != 0 {
                        let from = (base + h as u32) as usize;
                        self.hw.ram.copy_within(from..from + old as usize, (base + new as u32) as usize);
                        self.local_free(ds, h);
                    }
                    new as u32
                }
            }
            (KERNEL, 8) => h as u32,
            (KERNEL, 9) => 0,
            (KERNEL, 10) => self.local_size(ds, h) as u32,
            (KERNEL, 36) => self.win.psp as u32,
            // Catch: segna dove si è; Throw ci torna, con il valore dato.
            (KERNEL, 55) => {
                let sp = self.cpu.seg[SS].base + (self.cpu.r[SP] & 0xffff);
                let (ip, cs) = (self.peek(sp, 2), self.peek(sp + 2, 2));
                let at = self.far(a.l(0));
                let depth = self.win.cont.len() as u32;
                let regs = [ip, cs, self.cpu.r[SP] + 8, self.cpu.r[BP], self.cpu.r[SI], self.cpu.r[DI], ds as u32, depth, self.cpu.seg[SS].sel as u32];
                for (k, v) in regs.into_iter().enumerate() { self.poke(at + 2 * k as u32, 2, v); }
                0
            }
            (KERNEL, 56) => {
                let at = self.far(a.l(0));
                let regs: [u32; 9] = core::array::from_fn(|k| self.peek(at + 2 * k as u32, 2));
                self.win.cont.truncate(regs[7] as usize);
                for (s, v) in [(SS, regs[8]), (DS, regs[6]), (CS, regs[1])] { let _ = self.cpu.load(&mut self.hw, s, v as u16); }
                (self.cpu.ip, self.cpu.r[SP], self.cpu.r[BP], self.cpu.r[SI], self.cpu.r[DI]) = (regs[0], regs[2], regs[3], regs[4], regs[5]);
                self.set(AX, a.w(1));
                return Some(Out::Done);
            }
            (KERNEL, 63) => 0,
            (KERNEL, 353) => { let s = self.string(a.l(1)); self.put_string(a.l(0), &s, a.w(2) as usize); a.l(0) }
            // ClientToScreen e ScreenToClient.
            (USER, 28 | 29) => {
                let (x, y) = self.origin(h);
                let at = self.far(a.l(1));
                let way = if n == 28 { 1 } else { -1 };
                for (k, d) in [(0, x), (2, y)] { let v = self.peek(at + k, 2) as i16 as i32 + way * d; self.poke(at + k, 2, v as u32); }
                0
            }
            (USER, 32) => {
                let Some((w, parent)) = self.win_ref(h).map(|w| (w.at, w.parent)) else { return Some(Out::Ret(0)) };
                let (x, y) = self.origin(parent);
                self.put_words(a.l(1), &[x + w[0], y + w[1], x + w[0] + w[2], y + w[1] + w[3]]);
                1
            }
            (USER, 46) => self.win_ref(h).map_or(0, |w| if w.parent != 0 { w.parent as u32 } else { w.owner as u32 }),
            (USER, 67) => self.new_dc(h, 0) as u32,
            (USER, 72) => { let r = [a.s(1), a.s(2), a.s(3), a.s(4)]; self.put_words(a.l(0), &r); 1 }
            (USER, 93) => {
                let c = self.item(h, a.w(1));
                let text = self.win_ref(c).map(|w| w.title.clone()).unwrap_or_default();
                self.put_string(a.l(2), &text, a.w(3) as usize)
            }
            (USER, 101) => { let c = self.item(h, a.w(1)); return Some(Out::Do(alloc::vec![Step::Msg([c as u32, a.w(2) as u32, a.w(3) as u32, a.l(4)])], None)) }
            (USER, 119) => self.win.at.0 as u16 as u32 | (self.win.at.1 as u32) << 16,
            (USER, 120) => (self.hw.time / 1000) as u32,
            // Agganci: nessuno.
            (USER, 235 | 293) => 0,
            // Agganci: solo `WH_CALLWNDPROC` (4), gli altri si accettano e basta.
            (USER, 121 | 291) => {
                if a.s(0) != 4 { return Some(Out::Ret((n == 291) as u32)); }
                let p = a.l(1);
                let old = self.win.hook.replace(((p >> 16) as u16, p as u16));
                if n == 291 { 4 } else { old.map_or(0, |o| (o.0 as u32) << 16 | o.1 as u32) }
            }
            (USER, 234) => { if a.s(0) == 4 { self.win.hook = None; } 1 }
            (USER, 292) => { if a.l(0) == 4 { self.win.hook = None; } 1 }
            (USER, 152 | 177) => 1,
            (USER, 178 | 404) => 0,
            // CallWindowProc.
            (USER, 122) => return Some(self.call_window_proc(a.l(0), [a.w(1) as u32, a.w(2) as u32, a.w(3) as u32, a.l(4)])),
            (USER, 150) => { self.win.inst = h; self.load_menu(a.l(1)) as u32 }
            (USER, 159 | 250 | 263 | 264) => self.menu_info(n, h, a.w(1), a.w(2)),
            (USER, 180) => match a.w(0) { 1 | 5 => 0x00ff_ffff, 2 | 13 => 0x0080_0000, 4 | 15 => 0x00c0_c0c0, 16 => 0x0080_8080, 14 => 0x00ff_ffff, _ => 0 },
            // DialogBoxIndirect (modello in un blocco globale) e CreateDialogIndirect (puntatore).
            (USER, 218 | 219) => {
                if n == 218 { if let Some(i) = self.modal_entry(stub) { return Some(self.modal(i)); } }
                let at = if n == 218 { self.base_of(a.w(1)) } else { self.far(a.l(1)) };
                let data: Vec<u8> = (0..4096).map(|i| self.hw.read(at + i)).collect();
                self.win.inst = h;
                let (d, steps) = self.dialog_from(&data, a.w(2), a.l(3), 0);
                if n == 219 { return Some(Out::Do(steps, Some(d as u32))); }
                if d == 0 { return Some(Out::Ret(0xffff)); }
                self.open_modal(d, a.w(2), stub);
                return Some(Out::Again(steps));
            }
            // SetWindowPos: SWP_NOSIZE 1, NOMOVE 2, SHOWWINDOW 40h, HIDEWINDOW 80h.
            (USER, 232) => {
                let flags = a.w(6);
                let Some(w) = self.window(h) else { return Some(Out::Ret(0)) };
                let old = w.at;
                if flags & 2 == 0 { (w.at[0], w.at[1]) = (a.s(2), a.s(3)); }
                if flags & 1 == 0 { (w.at[2], w.at[3]) = (a.s(4).clamp(0, 640), a.s(5).clamp(0, 480)); }
                let sized = (old[2], old[3]) != (w.at[2], w.at[3]);
                if flags & 0x80 != 0 { w.shown = false; }
                let show = flags & 0x40 != 0 && !core::mem::replace(&mut w.shown, true);
                if sized { self.resize(h); } else if show { self.invalidate(h, None, true); }
                self.win.dirty = true;
                1
            }
            (USER, 243) => 16 << 16 | 8,
            (USER, 433 | 434) => { let c = a.w(0) as u8; (c.is_ascii_alphabetic() || n == 434 && c.is_ascii_digit()) as u32 }
            // CreateWindowEx: lo stile in più si ignora.
            (USER, 452) => return Some(self.create_window(&Args(a.0[1..].to_vec()))),
            (USER, 471) => {
                let (x, y) = (self.string(a.l(0)).to_ascii_lowercase(), self.string(a.l(1)).to_ascii_lowercase());
                x.cmp(&y) as i32 as u32
            }
            // CreateFont, pennelli a righe o a disegno (pieni), allineamento del testo.
            (GDI, 56) => self.new_font(a.s(0), a.s(1), a.s(4), a.w(5) != 0, a.w(6) != 0, a.w(12) as u8) as u32,
            (GDI, 58) => return Some(self.gdi(66, &Args(alloc::vec![a.l(1)]))),
            (GDI, 60) => self.new_obj(Obj::Brush(Some(0x49))) as u32,
            (GDI, 346) => 0,
            // ExtTextOut: il rettangolo e le spaziature si ignorano.
            (GDI, 351) => {
                let at = self.far(a.l(5));
                let text: Vec<u8> = (0..a.w(6).min(512) as u32).map(|i| self.hw.read(at + i)).collect();
                return Some(self.gdi(33, &Args(alloc::vec![a.0[0], a.0[1], a.0[2], a.l(5), text.len() as u32])));
            }
            // SetDIBits: l'immagine intera (dall'inizio) nella bitmap data.
            (GDI, 440) => {
                let (info, bits) = (self.far(a.l(5)), self.far(a.l(4)));
                let header: Vec<u8> = (0..40 + 1024).map(|i| self.hw.read(info + i)).collect();
                let Some(head) = Pc::dib(&header, Some(&[0; 4]), Some(1)) else { return Some(Out::Ret(0)) };
                let tall = u32::from_le_bytes([header[8], header[9], header[10], header[11]]).min(2048);
                let data: Vec<u8> = (0..(head.0.w as u32 * 3 + 3) / 4 * 4 * tall).map(|i| self.hw.read(bits + i)).collect();
                let Some((s, mono)) = Pc::dib(&header, Some(&data), None) else { return Some(Out::Ret(0)) };
                if self.obj(a.w(1)).is_none() { return Some(Out::Ret(0)); }
                self.set_bitmap(a.w(1), s, mono);
                tall
            }
            // AnsiToOem e OemToAnsi.
            (3, 5 | 6) => { let s = self.string(a.l(0)); self.put_string(a.l(1), &s, usize::MAX); 0xffff }
            // VER: nessun file ha un numero di versione. TOOLHELP: la richiesta è accolta e basta.
            (9, _) => 0,
            (11, 73 | 74) => 1,
            (11, _) => 0,
            _ => return None,
        }))
    }
}
