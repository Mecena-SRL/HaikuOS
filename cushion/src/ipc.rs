//! Memoria e semafori di System V (`shmget`, `semget`), la via di prima di `mmap`: Audacity, KDE, il vecchio X11. Restano dentro
//! l'app come tutto il resto.

use crate::sys::*;
use crate::*;

#[derive(Default)]
pub(crate) struct Ipc {
    next: i32,
    /// Chiave, misura, pagine, se è già stata buttata (sparisce quando la lascia l'ultimo).
    mem: BTreeMap<i32, (i32, u64, Rc<mem::Zone>, bool)>,
    /// Chiave, e di ogni semaforo il valore e chi l'ha toccato per ultimo.
    sem: BTreeMap<i32, (i32, Vec<(u16, i32)>)>,
}

/// `struct ipc_perm`, uguale per tutti e due.
fn perm(key: i32) -> Vec<u8> {
    pack(&[(key as u32 as u64, 4), (1000, 4), (1000, 4), (1000, 4), (1000, 4), (0o600, 4), (0, 24)])
}

impl Ipc {
    /// Il numero di `key` se c'è già, o niente se va fatto.
    fn find(there: Option<i32>, flags: u64) -> Result<Option<i32>, i64> {
        match there {
            Some(_) if flags & 0o3000 == 0o3000 => Err(EEXIST),
            None if flags & 0o1000 == 0 => Err(ENOENT),
            r => Ok(r),
        }
    }

    fn id(&mut self) -> i32 {
        self.next += 1;
        self.next
    }
}

impl Session {
    pub(crate) fn sysv(&mut self, w: &World, t: usize, nr: u64, a: [u64; 6]) -> Out {
        let (id, pid, key) = (a[0] as i32, self.tasks[t].pid, a[0] as i32);
        // Quella che nessuno tiene più, se era da buttare, sparisce.
        self.ipc.mem.retain(|_, m| !m.3 || Rc::strong_count(&m.2) > 1);
        match nr {
            29 => {
                let there = self.ipc.mem.iter().find(|m| key != 0 && m.1.0 == key && !m.1.3).map(|m| (*m.0, m.1.1));
                if let Some(i) = Ipc::find(there.map(|x| x.0), if key == 0 { 0o1000 } else { a[2] })? {
                    return if there.is_some_and(|x| a[1] > x.1) { Err(Halt::E(EINVAL)) } else { Ok(i as u64) };
                }
                if a[1] == 0 || a[1] > 1 << 40 {
                    return Err(Halt::E(EINVAL));
                }
                let i = self.ipc.id();
                self.ipc.mem.insert(i, (key, a[1], Rc::default(), false));
                Ok(i as u64)
            }
            30 => {
                let (_, len, zone, _) = self.ipc.mem.get(&id).ok_or(EINVAL)?;
                let (len, zone) = (len.div_ceil(PAGE) * PAGE, zone.clone());
                let m = self.m(t)?;
                let at = match a[1] {
                    0 => m.free(len, m.top)?,
                    x => if a[2] & 0o20000 != 0 { x & !(PAGE - 1) } else { x },
                };
                // Senza `SHM_REMAP` non si mette sopra ad altro.
                if at % PAGE != 0 || a[2] & 0o40000 == 0 && !m.is_free(at, len) {
                    return Err(Halt::E(EINVAL));
                }
                m.map(at, len, if a[2] & 0o10000 != 0 { R } else { R | W })?;
                m.share(at, zone, 0);
                Ok(at)
            }
            67 => {
                let z = self.m(t)?.zone(a[0]).filter(|z| z.1 == 0).map(|z| z.0.clone()).ok_or(EINVAL)?;
                let len = self.ipc.mem.values().find(|m| Rc::ptr_eq(&m.2, &z)).ok_or(EINVAL)?.1;
                Ok(self.m(t)?.unmap(a[0], len.div_ceil(PAGE) * PAGE).map(|_| 0)?)
            }
            31 => {
                let m = self.ipc.mem.get_mut(&id).ok_or(EINVAL)?;
                match a[1] & 0xFF {
                    0 => m.3 = true,
                    1 => {}
                    2 => {
                        let b = [perm(m.0), pack(&[(m.1, 8), (0, 24), (pid as u64, 4), (pid as u64, 4), (Rc::strong_count(&m.2) as u64 - 1, 8), (0, 16)])].concat();
                        self.m(t)?.write(a[2], &b)?;
                    }
                    _ => return Err(Halt::E(EINVAL)),
                }
                Ok(0)
            }
            64 => {
                let there = self.ipc.sem.iter().find(|s| key != 0 && s.1.0 == key).map(|s| *s.0);
                if let Some(i) = Ipc::find(there, if key == 0 { 0o1000 } else { a[2] })? {
                    return if a[1] as usize > self.ipc.sem[&i].1.len() { Err(Halt::E(EINVAL)) } else { Ok(i as u64) };
                }
                if a[1] == 0 || a[1] > 32000 {
                    return Err(Halt::E(EINVAL));
                }
                let i = self.ipc.id();
                self.ipc.sem.insert(i, (key, vec![(0, 0); a[1] as usize]));
                Ok(i as u64)
            }
            65 | 220 => {
                if a[2] == 0 || a[2] > 500 {
                    return Err(Halt::E(EINVAL));
                }
                let b = self.m(t)?.get(a[1], a[2] * 6)?;
                // Chi aspettava e intanto l'insieme è sparito lo viene a sapere.
                let gone = if self.tasks[t].until.is_some() { EIDRM } else { EINVAL };
                let v = &mut self.ipc.sem.get_mut(&id).ok_or(gone)?.1;
                let mut new = v.clone();
                // O tutte insieme, o nessuna.
                for op in b.chunks(6) {
                    let (n, k) = (le(op, 0, 2) as usize, le(op, 2, 2) as i16);
                    let s = new.get_mut(n).ok_or(EFBIG)?;
                    let sum = s.0 as i32 + k as i32;
                    if sum < 0 || k == 0 && s.0 != 0 {
                        if le(op, 4, 2) & 0o4000 != 0 {
                            return Err(Halt::E(EAGAIN));
                        }
                        let end = if nr == 220 { time(self.m(t)?, a[3], 1)? } else { None };
                        return self.nap(w, t, Some(end.unwrap_or(u64::MAX))).map_or_else(Err, |_| Err(Halt::E(EAGAIN)));
                    }
                    *s = (u16::try_from(sum).ok().filter(|s| *s < 32768).ok_or(ERANGE)?, pid);
                }
                *v = new;
                Ok(0)
            }
            _ => {
                let (key, v) = self.ipc.sem.get_mut(&id).ok_or(EINVAL)?;
                let (n, cmd, len) = (a[1] as usize, a[2] & 0xFF, v.len() as u64);
                match cmd {
                    0 => _ = self.ipc.sem.remove(&id),
                    1 => {}
                    2 => {
                        let b = [perm(*key), pack(&[(0, 32), (len, 8), (0, 16)])].concat();
                        self.m(t)?.write(a[3], &b)?;
                    }
                    11 | 12 | 16 => {
                        let s = v.get_mut(n).ok_or(EINVAL)?;
                        match cmd {
                            11 => return Ok(s.1 as u64),
                            12 => return Ok(s.0 as u64),
                            _ => *s = (u16::try_from(a[3] as i32).ok().filter(|s| *s < 32768).ok_or(ERANGE)?, pid),
                        }
                    }
                    13 => {
                        let b: Vec<u8> = v.iter().flat_map(|s| s.0.to_le_bytes()).collect();
                        self.m(t)?.write(a[3], &b)?;
                    }
                    17 => {
                        let b = self.m(t)?.get(a[3], len * 2)?;
                        if let Some((_, v)) = self.ipc.sem.get_mut(&id) {
                            v.iter_mut().zip(b.chunks(2)).for_each(|(s, b)| *s = (le(b, 0, 2) as u16, pid));
                        }
                    }
                    // Quanti aspettano: nessuno lo usa per davvero.
                    14 | 15 => {}
                    _ => return Err(Halt::E(EINVAL)),
                }
                Ok(0)
            }
        }
    }
}
