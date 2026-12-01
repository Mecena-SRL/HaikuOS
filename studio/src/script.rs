//! Macchina degli eventi: esegue liste di `Cmd` con una pila di chiamate (`play` annida le cutscene).
//! Corre finché un comando non blocca (dialogo, scelta, battaglia, attesa, dissolvenza, movimento,
//! negozio, fine partita); `Play::tick` e `Play::key` la riprendono quando il gioco torna libero.
//! Quando la pila si svuota, camera e vista tornano quelle della mappa.

use crate::model::*;
use crate::play::{add_item, count_item, take_item, Hero, Mode, Play, Shop};
use alloc::vec::Vec;

/// Profondità massima di `play` annidati.
pub const DEPTH: usize = 16;

/// Una lista di comandi in esecuzione.
#[derive(Clone, Debug)]
pub struct Frame {
    pub cmds: Vec<Cmd>,
    pub pc: usize,
    /// Oggetto (mappa, indice) che ha avviato l'evento: bersaglio di `hide`/`show` senza nome.
    pub who: Option<(usize, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct Vm {
    pub stack: Vec<Frame>,
    /// Ultima risposta di `ask` (indice da 0).
    pub choice: u8,
}

impl Vm {
    pub fn busy(&self) -> bool {
        !self.stack.is_empty()
    }
}

impl Play {
    /// Mette in cima alla pila una lista di comandi.
    pub fn call(&mut self, cmds: Vec<Cmd>, who: Option<(usize, usize)>) {
        if self.vm.stack.len() < DEPTH {
            self.vm.stack.push(Frame { cmds, pc: 0, who });
        }
    }

    /// Avvia l'evento `id`; `who` = indice dell'oggetto della mappa corrente che lo avvia.
    pub fn start_event(&mut self, id: &str, who: Option<usize>) {
        if let Some(s) = self.proj.event(id) {
            let cmds = s.cmds.clone();
            let who = who.map(|i| (self.map, i));
            self.call(cmds, who);
        }
    }

    /// Esegue comandi finché qualcosa non blocca.
    pub fn run(&mut self) {
        let mut guard = 0u32;
        while matches!(self.mode, Mode::Walk) && !self.moving() {
            let Some(f) = self.vm.stack.last_mut() else { return };
            if f.pc >= f.cmds.len() {
                self.vm.stack.pop();
                if self.vm.stack.is_empty() {
                    self.cam = None;
                    self.view_over = None;
                }
                continue;
            }
            let (c, who) = (f.cmds[f.pc].clone(), f.who);
            f.pc += 1;
            guard += 1;
            if guard > 100_000 {
                self.vm.stack.clear(); // salti all'indietro in un progetto malformato
                return;
            }
            self.exec(c, who);
        }
    }

    /// Vero se la condizione è soddisfatta.
    pub fn test(&self, c: &Cond) -> bool {
        match c {
            Cond::Sw(s) => self.switch(s),
            Cond::Var(v, op, n) => op.test(self.var(v), *n),
            Cond::Item(i, n) => count_item(&self.bag, i) >= *n,
            Cond::Choice(k) => self.vm.choice == *k,
            Cond::Gold(g) => self.gold >= *g,
            Cond::Party(a) => self.party.iter().any(|h| h.id == *a),
            Cond::Mon(_) | Cond::Caught(_) => crate::monster::test(self, c),
        }
    }

    /// Oggetto con nome `id`: prima la mappa corrente, poi le altre; vuoto = chi ha avviato l'evento.
    fn thing_ref(&self, id: &str, who: Option<(usize, usize)>) -> Option<(usize, usize)> {
        if id.is_empty() {
            return who;
        }
        let here = self.proj.maps[self.map].things.iter().position(|t| t.id == id).map(|i| (self.map, i));
        here.or_else(|| self.proj.maps.iter().enumerate().find_map(|(m, map)| map.things.iter().position(|t| t.id == id).map(|i| (m, i))))
    }

    fn exec(&mut self, c: Cmd, who: Option<(usize, usize)>) {
        match c {
            Cmd::Say { who, text } => self.mode = Mode::Message { who, text },
            Cmd::Ask { q, opts } => self.mode = Mode::Choice { q, opts, sel: 0 },
            Cmd::If { cond, not, jump } => {
                if self.test(&cond) == not {
                    self.jump(jump);
                }
            }
            Cmd::Else { jump } => self.jump(jump),
            Cmd::End => {}
            Cmd::Music(m) => self.music = m,
            Cmd::Sound(m) => self.beep(&m),
            Cmd::Sim(id) => self.start_sim(&id),
            Cmd::Set { sw, on } => self.set_switch(&sw, on),
            Cmd::Var { name, op, n } => {
                let v = self.var(&name);
                let v = match op {
                    VarOp::Set => n,
                    VarOp::Add => v.saturating_add(n),
                    VarOp::Sub => v.saturating_sub(n),
                };
                self.set_var(&name, v);
            }
            Cmd::Give { item, n } => add_item(&mut self.bag, &item, n),
            Cmd::Take { item, n } => {
                take_item(&mut self.bag, &item, n);
            }
            Cmd::Gold(g) => self.gold = (self.gold as i64 + g as i64).clamp(0, u32::MAX as i64) as u32,
            Cmd::Join(a) => {
                if self.party.len() < 4 && !self.party.iter().any(|h| h.id == a) {
                    if let Some(h) = Hero::new(&self.proj, &a) {
                        self.party.push(h);
                    }
                }
            }
            Cmd::Leave(a) => self.party.retain(|h| h.id != a),
            Cmd::Battle(t) => self.start_battle(&t),
            Cmd::Warp(l) => self.warp(&l),
            Cmd::Heal => {
                for h in &mut self.party {
                    h.hp = h.max_hp;
                    h.mp = h.max_mp;
                }
                crate::monster::heal_all(self);
            }
            Cmd::Trainer(t) => crate::monster::start_trainer(self, &t),
            Cmd::GiveMon(c, lv) => crate::monster::give(self, &c, lv),
            Cmd::Depot => crate::monster::open_depot(self),
            Cmd::Shop(items) => self.mode = Mode::Shop(Shop { items, ..Default::default() }),
            Cmd::Wait(n) => {
                if n > 0 {
                    self.mode = Mode::Wait(n)
                }
            }
            Cmd::Fade(fade_in) => {
                if self.fade != if fade_in { 0 } else { 255 } {
                    self.mode = Mode::Fade(fade_in)
                }
            }
            Cmd::Shake(n) => self.shake = n,
            Cmd::Cam { x, y } => self.cam = Some((x, y)),
            Cmd::View(v) => self.view_over = Some(v),
            Cmd::Move { who: w, dir, n } => {
                if w == "player" {
                    self.me.dir = dir;
                    self.me.left = n;
                } else if let Some((m, i)) = self.thing_ref(&w, None) {
                    let e = &mut self.ents[m][i];
                    e.dir = dir;
                    if m == self.map {
                        e.left = n;
                    } else {
                        // Su un'altra mappa: spostamento immediato.
                        let (dx, dy) = dir.delta();
                        let map = &self.proj.maps[m];
                        e.x = (e.x as i32 + dx * n as i32).clamp(0, map.w as i32 - 1) as u16;
                        e.y = (e.y as i32 + dy * n as i32).clamp(0, map.h as i32 - 1) as u16;
                    }
                }
            }
            Cmd::Hide(w) => {
                if let Some((m, i)) = self.thing_ref(&w, who) {
                    self.ents[m][i].vis = 1;
                }
            }
            Cmd::Show(w) => {
                if let Some((m, i)) = self.thing_ref(&w, who) {
                    self.ents[m][i].vis = 2;
                }
            }
            Cmd::Play(id) => {
                if let Some(s) = self.proj.cutscene(&id) {
                    let cmds = s.cmds.clone();
                    self.call(cmds, who);
                }
            }
            Cmd::Win => {
                self.vm.stack.clear();
                self.won = true;
                self.mode = Mode::Won;
                self.music = "vittoria".into();
            }
            Cmd::Race(id) => self.start_race(&id),
            Cmd::Lose => {
                self.vm.stack.clear();
                self.lost = true;
                self.mode = Mode::Lost;
                self.music.clear();
                self.beep("sconfitta");
            }
        }
    }

    fn jump(&mut self, to: usize) {
        if let Some(f) = self.vm.stack.last_mut() {
            f.pc = to;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::model::*;
    use crate::play::testkit::{go, project, settle, text};
    use crate::play::{Key, Mode, Play};
    use alloc::string::String;

    const EXTRA: &str = r#"
map sala "Sala"
  |......
  npc 5 0 event=conti id=oste
end
event conti
  var n = 5
  var n += 3
  var n -= 1
  if var n == 7
    if not gold 1000
      gold -500
      say "" "povero"
    end
  else
    say "" "no"
  end
  if party lia
    leave lia
    join bo
    join bo
  end
  if item pozione 2
    say "" "no"
  end
  hide capo
  show
  move player left 2
  play eco
  lose
end
cutscene eco
  play eco
end
"#;

    #[test]
    fn commands_and_conditions() {
        let proj = project(EXTRA);
        let mut p = Play::at(&proj, Loc { map: "sala".into(), x: 3, y: 0 });
        go(&mut p, Key::Right);
        go(&mut p, Key::Ok);
        assert_eq!(text(&p), "povero");
        assert_eq!((p.var("n"), p.gold), (7, 0));
        go(&mut p, Key::Ok);
        // `play` ricorsivo: la pila si ferma a DEPTH e poi si arriva a `lose`.
        settle(&mut p);
        assert!(p.lost && matches!(p.mode, Mode::Lost));
        assert_eq!(p.party.len(), 1);
        assert_eq!(p.party[0].id, "bo");
        assert!(!p.visible(1, 1), "hide per nome su un'altra mappa");
        assert_eq!(p.ents[2][0].vis, 2, "show senza nome = chi ha avviato l'evento");
        assert_eq!((p.me.x, p.me.dir), (2, Dir::Left), "move player: 2 passi, l'oste non blocca a sinistra");
    }

    #[test]
    fn move_stops_when_blocked() {
        let proj = project(EXTRA);
        let mut p = Play::at(&proj, Loc { map: "sala".into(), x: 0, y: 0 });
        p.call(alloc::vec![Cmd::Move { who: "oste".into(), dir: Dir::Left, n: 9 }, Cmd::Say { who: String::new(), text: "fatto".into() }], None);
        p.run();
        assert!(p.moving() && matches!(p.mode, Mode::Walk));
        settle(&mut p);
        assert_eq!(text(&p), "fatto");
        assert_eq!(p.ents[2][0].x, 1, "si ferma davanti al giocatore");
    }
}
