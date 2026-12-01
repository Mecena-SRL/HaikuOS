//! iMovie (primo passo): timeline di clip con tagli, a dimensione fissa, senza heap.
//! Il tempo è in fotogrammi interi. Ogni clip referenzia una sorgente per indice.

pub const MAX_CLIPS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Clip {
    /// Indice della sorgente video (es. un file importato).
    pub src: u8,
    /// Inizio e fine nella sorgente, in fotogrammi (fine esclusa).
    pub in_f: u32,
    pub out_f: u32,
}

impl Clip {
    pub const fn len(&self) -> u32 {
        self.out_f - self.in_f
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeline {
    clips: [Option<Clip>; MAX_CLIPS],
    len: usize,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { clips: [None; MAX_CLIPS], len: 0 }
    }
}

impl Timeline {
    pub fn count(&self) -> usize {
        self.len
    }

    pub fn clip(&self, i: usize) -> Option<Clip> {
        if i < self.len { self.clips[i] } else { None }
    }

    /// Aggiunge una clip in coda. `false` se piena o se la clip è vuota.
    pub fn push(&mut self, c: Clip) -> bool {
        if self.len == MAX_CLIPS || c.out_f <= c.in_f {
            return false;
        }
        self.clips[self.len] = Some(c);
        self.len += 1;
        true
    }

    /// Durata totale in fotogrammi.
    pub fn duration(&self) -> u32 {
        self.clips[..self.len].iter().flatten().map(Clip::len).sum()
    }

    /// Taglia la clip `i` nel punto `at` (fotogramma relativo alla clip). `false` se fuori o se è pieno.
    pub fn split(&mut self, i: usize, at: u32) -> bool {
        let Some(c) = self.clip(i) else { return false };
        if at == 0 || at >= c.len() || self.len == MAX_CLIPS {
            return false;
        }
        let mid = c.in_f + at;
        // sposta le successive di una posizione per fare spazio
        self.clips.copy_within(i + 1..self.len, i + 2);
        self.clips[i] = Some(Clip { src: c.src, in_f: c.in_f, out_f: mid });
        self.clips[i + 1] = Some(Clip { src: c.src, in_f: mid, out_f: c.out_f });
        self.len += 1;
        true
    }

    /// Rimuove la clip `i`, spostando le successive.
    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.len {
            return false;
        }
        self.clips.copy_within(i + 1..self.len, i);
        self.len -= 1;
        self.clips[self.len] = None;
        true
    }

    /// Clip e posizione relativa alla clip per un istante della timeline.
    pub fn locate(&self, t: u32) -> Option<(usize, u32)> {
        let mut start = 0u32;
        for (i, c) in self.clips[..self.len].iter().flatten().enumerate() {
            if t < start + c.len() {
                return Some((i, t - start));
            }
            start += c.len();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(src: u8, n: u32) -> Clip {
        Clip { src, in_f: 0, out_f: n }
    }

    #[test]
    fn push_split_remove() {
        let mut t = Timeline::default();
        assert!(t.push(clip(0, 100)));
        assert!(t.push(clip(1, 50)));
        assert_eq!(t.duration(), 150);
        assert!(t.split(0, 40));
        assert_eq!(t.count(), 3);
        assert_eq!(t.clip(0).unwrap().out_f, 40);
        assert_eq!(t.clip(1).unwrap().in_f, 40);
        assert_eq!(t.clip(2).unwrap().src, 1); // la seconda clip è scalata in posizione 2
        assert_eq!(t.duration(), 150);
        assert!(t.remove(1));
        assert_eq!(t.duration(), 90); // tolta la metà da 60
        assert_eq!(t.count(), 2);
    }

    #[test]
    fn locate_and_limits() {
        let mut t = Timeline::default();
        t.push(clip(0, 10));
        t.push(clip(0, 10));
        assert_eq!(t.locate(0), Some((0, 0)));
        assert_eq!(t.locate(15), Some((1, 5)));
        assert_eq!(t.locate(20), None);
        assert!(!t.split(0, 0));
        assert!(!t.push(Clip { src: 0, in_f: 5, out_f: 5 }));
    }
}
