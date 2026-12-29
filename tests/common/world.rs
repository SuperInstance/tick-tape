//! A Rust port of the Gettysburg reference world (gettys5/world.py): bodies
//! on routes, positions in milli-yards, distance from ticks elapsed (never
//! summed per tick), double-quick for at most 15 minutes then quick time.
#![allow(dead_code)]
use honest_core::Sink;
use std::collections::BTreeMap;
use tick_tape::World;

pub const QUICK: i64 = 85_500;
pub const DOUBLE: i64 = 151_000;
pub const DOUBLE_MAX: u64 = 15 * 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Enter {
        seq: u64,
        unit: String,
        at_mm: i64,
    },
    Move {
        seq: u64,
        unit: String,
        to_mm: i64,
        double: bool,
    },
    Halt {
        seq: u64,
        unit: String,
    },
    Say {
        seq: u64,
        seat: String,
        item: String,
    },
}

impl Input {
    fn key(&self) -> (u64, &str, u8) {
        match self {
            Input::Enter { seq, unit, .. } => (*seq, unit, 0),
            Input::Move { seq, unit, .. } => (*seq, unit, 1),
            Input::Halt { seq, unit } => (*seq, unit, 2),
            Input::Say { seq, .. } => (*seq, "", 3),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moving {
    pub from: i64,
    pub to: i64,
    pub double: bool,
    pub since: u64,
    pub dir: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefWorld {
    pub units: BTreeMap<String, (i64, Option<Moving>)>,
    pub maps: BTreeMap<String, Vec<(u64, String)>>,
    pub events: Vec<(u64, String, &'static str, i64)>,
}

impl RefWorld {
    fn mv(&mut self, tick: u64, uid: &str) {
        let (pos, m) = self.units.get_mut(uid).unwrap();
        let Some(mm) = m.as_mut() else { return };
        let mut elapsed = tick - mm.since + 1;
        if mm.double && elapsed > DOUBLE_MAX {
            let done = DOUBLE_MAX as i64 * DOUBLE / 60;
            mm.from += mm.dir * done;
            mm.double = false;
            mm.since += DOUBLE_MAX;
            elapsed = tick - mm.since + 1;
        }
        let covered = elapsed as i64 * if mm.double { DOUBLE } else { QUICK } / 60;
        let span = (mm.to - mm.from).abs();
        if covered >= span {
            *pos = mm.to;
            *m = None;
            let p = *pos;
            self.events.push((tick + 1, uid.to_string(), "arrived", p));
        } else {
            *pos = mm.from + mm.dir * covered;
        }
    }
}

impl World for RefWorld {
    type Input = Input;
    type Snapshot = RefWorld;

    fn step(&mut self, tick: u64, inputs: &[Input]) {
        let mut ins: Vec<&Input> = inputs.iter().collect();
        ins.sort_by(|a, b| a.key().cmp(&b.key()));
        for i in ins {
            match i {
                Input::Enter { unit, at_mm, .. } => {
                    self.units.insert(unit.clone(), (*at_mm, None));
                }
                Input::Move {
                    unit,
                    to_mm,
                    double,
                    ..
                } => {
                    let u = self.units.get_mut(unit).unwrap();
                    let dir = if *to_mm >= u.0 { 1 } else { -1 };
                    u.1 = Some(Moving {
                        from: u.0,
                        to: *to_mm,
                        double: *double,
                        since: tick,
                        dir,
                    });
                }
                Input::Halt { unit, .. } => {
                    let u = self.units.get_mut(unit).unwrap();
                    if u.1.take().is_some() {
                        let p = u.0;
                        self.events.push((tick, unit.clone(), "halted", p));
                    }
                }
                Input::Say { seat, item, .. } => {
                    self.maps
                        .entry(seat.clone())
                        .or_default()
                        .push((tick, item.clone()));
                }
            }
        }
        let ids: Vec<String> = self.units.keys().cloned().collect();
        for uid in ids {
            self.mv(tick, &uid);
        }
    }

    fn encode<S: Sink>(&self, out: &mut S) {
        let s = |out: &mut S, x: &str| {
            out.put(&(x.len() as u64).to_le_bytes());
            out.put(x.as_bytes());
        };
        out.put(&(self.units.len() as u64).to_le_bytes());
        for (id, (pos, m)) in &self.units {
            s(out, id);
            out.put(&pos.to_le_bytes());
            match m {
                None => out.put(&[0]),
                Some(m) => {
                    out.put(&[1, m.double as u8]);
                    for v in [m.from, m.to, m.since as i64, m.dir] {
                        out.put(&v.to_le_bytes());
                    }
                }
            }
        }
        out.put(&(self.maps.len() as u64).to_le_bytes());
        for (seat, items) in &self.maps {
            s(out, seat);
            out.put(&(items.len() as u64).to_le_bytes());
            for (t, it) in items {
                out.put(&t.to_le_bytes());
                s(out, it);
            }
        }
        out.put(&(self.events.len() as u64).to_le_bytes());
        for (t, u, k, p) in &self.events {
            out.put(&t.to_le_bytes());
            s(out, u);
            s(out, k);
            out.put(&p.to_le_bytes());
        }
    }

    fn snapshot(&self) -> RefWorld {
        self.clone()
    }

    fn restore(&mut self, s: &RefWorld) {
        *self = s.clone();
    }
}

/// The negative control: position integrated with frame time in floats.
#[derive(Clone, Debug, Default)]
pub struct FloatWorld {
    pub pos: f64,
}

impl FloatWorld {
    pub fn frame(&mut self, frame_us: u64) {
        self.pos += 85.5 / 60.0 * (frame_us as f64 / 1e6) * 60.0;
    }
}
