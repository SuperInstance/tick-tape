//! # tick-tape
//!
//! A fixed-step clock kept apart from rendering, with a tape that makes
//! every run checkable.
//!
//! - **[`Pacer`]** turns wall time into ticks with an integer accumulator
//!   (microseconds times an integer playback ratio). Every whole tick owed is
//!   run; none is dropped or merged, however long the frame, so a slow
//!   machine runs the same simulation behind wall time, never a different
//!   one. The renderer gets [`Pacer::alpha`], the fraction of the next tick
//!   elapsed, for drawing between states; it never enters state.
//!   No allocation.
//! - **[`Tape`]** owns a [`World`], the inputs scheduled against the ticks
//!   they take effect on, and hashed checkpoints every `n` ticks with
//!   snapshots. [`Tape::rewind`] restores the nearest snapshot at or before a
//!   tick and replays the recorded inputs forward, so a rewind lands on
//!   identical state.
//! - **[`compare`]** compares two checkpoint logs and names the first tick
//!   where they differ. Two frame caps, a rewind, a cast swap, or a script
//!   with its expected outcomes stripped must all give identical logs.
//!
//! Live sensors fit the same shape: a reading is an input scheduled on the
//! tick it arrived at (the arrival order is part of the input), so a
//! recorded session replays bit for bit even though a rerun of the live
//! session would not.
//!
//! The clock is Gettysburg Stage 5 item 14; the tests reproduce its
//! reference vectors (ticks per frame and alpha under four frame schedules,
//! and the reference world's march positions).
//!
//! ```
//! use honest_core::Sink;
//! use tick_tape::{compare, cap_schedule, Pacer, Tape, World};
//!
//! #[derive(Clone, Default)]
//! struct Counter(u64);
//! impl World for Counter {
//!     type Input = u64;
//!     type Snapshot = u64;
//!     fn step(&mut self, _tick: u64, inputs: &[u64]) {
//!         self.0 += 1 + inputs.iter().sum::<u64>();
//!     }
//!     fn encode<S: Sink>(&self, out: &mut S) {
//!         out.put(&self.0.to_le_bytes());
//!     }
//!     fn snapshot(&self) -> u64 { self.0 }
//!     fn restore(&mut self, s: &u64) { self.0 = *s; }
//! }
//!
//! let run = |fps: u64| {
//!     let mut tape = Tape::new(Counter::default(), 10).unwrap();
//!     tape.schedule(25, 100).unwrap();
//!     let mut pacer = Pacer::new(1_000_000, 60, 1).unwrap(); // 1 s ticks at 60x
//!     for f in cap_schedule(fps).iter().cycle() {
//!         if tape.tick() >= 120 { break; }
//!         tape.run(pacer.advance(*f)).unwrap();
//!     }
//!     tape
//! };
//! let (a, b) = (run(30), run(144));
//! assert!(compare(a.checkpoints(), b.checkpoints()).identical);
//! ```
#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use honest_core::{Chain, Digest, Sha256, Sink};

/// Microseconds per second.
pub const US_PER_S: u64 = 1_000_000;

/// A configuration or call that cannot be honoured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TapeError {
    /// Tick length, checkpoint interval and playback ratio must be positive.
    Zero,
    /// An input for a tick that has already run.
    Past {
        /// The input's tick.
        tick: u64,
        /// The current tick.
        now: u64,
    },
    /// Rewind goes back only.
    Forward,
    /// A count that would overflow.
    Overflow,
}

impl core::fmt::Display for TapeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zero => f.write_str("tick, checkpoint interval and rate must be positive"),
            Self::Past { tick, now } => {
                write!(f, "input for tick {tick} is in the past (now {now})")
            }
            Self::Forward => f.write_str("rewind goes back only"),
            Self::Overflow => f.write_str("a count would overflow"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TapeError {}

/// Wall time to ticks, with an integer accumulator. No allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pacer {
    tick_us: u64,
    rate_num: u64,
    rate_den: u64,
    acc: u128,
    wall_us: u128,
    owed_total: u128,
}

impl Pacer {
    /// One tick is `tick_us` microseconds of simulated time; playback runs at
    /// `rate_num / rate_den` simulated seconds per wall second.
    pub const fn new(tick_us: u64, rate_num: u64, rate_den: u64) -> Result<Self, TapeError> {
        if tick_us == 0 || rate_num == 0 || rate_den == 0 {
            return Err(TapeError::Zero);
        }
        Ok(Self {
            tick_us,
            rate_num,
            rate_den,
            acc: 0,
            wall_us: 0,
            owed_total: 0,
        })
    }

    fn unit(&self) -> u128 {
        self.tick_us as u128 * self.rate_den as u128
    }

    /// Account for `frame_us` of wall time; returns the whole ticks now owed.
    pub fn advance(&mut self, frame_us: u64) -> u64 {
        self.wall_us += frame_us as u128;
        self.acc += frame_us as u128 * self.rate_num as u128;
        let owed = self.acc / self.unit();
        self.acc -= owed * self.unit();
        self.owed_total += owed;
        owed as u64
    }

    /// `(numerator, denominator)` of the next tick already elapsed: for
    /// drawing between states only.
    pub fn alpha(&self) -> (u128, u128) {
        (self.acc, self.unit())
    }

    /// Wall time accounted so far, microseconds.
    pub fn wall_us(&self) -> u128 {
        self.wall_us
    }

    /// Ticks owed so far.
    pub fn owed(&self) -> u128 {
        self.owed_total
    }

    /// How many ticks a world that has run `ran` ticks is behind wall time.
    pub fn behind(&self, ran: u64) -> i128 {
        self.owed_total as i128 - ran as i128
    }

    /// Forget the partial tick (after a rewind).
    pub fn reset_fraction(&mut self) {
        self.acc = 0;
    }
}

/// Frame times for a frame cap, in whole microseconds, carrying the
/// remainder so the average is exact: `max(n, fps)` frames.
pub fn cap_schedule(fps: u64) -> Vec<u64> {
    cap_schedule_n(fps, fps)
}

/// Like [`cap_schedule`] with at least `n` frames.
pub fn cap_schedule_n(fps: u64, n: u64) -> Vec<u64> {
    let fps = fps.max(1);
    let count = n.max(fps);
    let mut out = Vec::with_capacity(count as usize);
    let mut acc = 0u64;
    for _ in 0..count {
        acc += US_PER_S;
        let f = acc / fps;
        acc -= f * fps;
        out.push(f);
    }
    out
}

/// A world stepped only by the tape.
pub trait World {
    /// An input (an order, a sensor reading) scheduled against a tick.
    type Input;
    /// What a checkpoint keeps to rewind to.
    type Snapshot;
    /// Advance one tick with that tick's inputs, in scheduled order.
    fn step(&mut self, tick: u64, inputs: &[Self::Input]);
    /// The canonical bytes of the state that is hashed (integers
    /// little-endian; nothing that depends on frame time).
    fn encode<S: Sink>(&self, out: &mut S);
    /// A snapshot to rewind to.
    fn snapshot(&self) -> Self::Snapshot;
    /// Restore a snapshot.
    fn restore(&mut self, s: &Self::Snapshot);
}

/// The SHA-256 of a world's canonical state.
pub fn state_hash<W: World>(w: &W) -> Digest {
    let mut h = Sha256::new();
    w.encode(&mut h);
    h.finalize()
}

/// A world, its input tape, and hashed checkpoints.
pub struct Tape<W: World> {
    world: W,
    tick: u64,
    every: u64,
    inputs: BTreeMap<u64, Vec<W::Input>>,
    checkpoints: BTreeMap<u64, Digest>,
    snaps: BTreeMap<u64, W::Snapshot>,
}

impl<W: World> Tape<W> {
    /// Start at tick 0, checkpointing every `every` ticks (and at tick 0).
    pub fn new(world: W, every: u64) -> Result<Self, TapeError> {
        if every == 0 {
            return Err(TapeError::Zero);
        }
        let mut t = Self {
            world,
            tick: 0,
            every,
            inputs: BTreeMap::new(),
            checkpoints: BTreeMap::new(),
            snaps: BTreeMap::new(),
        };
        t.checkpoint();
        Ok(t)
    }

    /// Schedule an input to take effect on `tick` (not in the past).
    pub fn schedule(&mut self, tick: u64, input: W::Input) -> Result<(), TapeError> {
        if tick < self.tick {
            return Err(TapeError::Past {
                tick,
                now: self.tick,
            });
        }
        self.inputs.entry(tick).or_default().push(input);
        Ok(())
    }

    /// Run `n` ticks (as owed by a [`Pacer`]).
    pub fn run(&mut self, n: u64) -> Result<(), TapeError> {
        let end = self.tick.checked_add(n).ok_or(TapeError::Overflow)?;
        self.run_to(end);
        Ok(())
    }

    /// Run until the tick count reaches `tick`.
    pub fn run_to(&mut self, tick: u64) {
        while self.tick < tick {
            self.step();
        }
    }

    fn step(&mut self) {
        let t = self.tick;
        match self.inputs.get(&t) {
            Some(v) => self.world.step(t, v),
            None => self.world.step(t, &[]),
        }
        self.tick += 1;
        if self.tick % self.every == 0 {
            self.checkpoint();
        }
    }

    fn checkpoint(&mut self) {
        self.checkpoints.insert(self.tick, state_hash(&self.world));
        self.snaps.insert(self.tick, self.world.snapshot());
    }

    /// Restore the nearest snapshot at or before `tick` and replay forward.
    pub fn rewind(&mut self, tick: u64) -> Result<(), TapeError> {
        if tick > self.tick {
            return Err(TapeError::Forward);
        }
        let (&base, snap) = self
            .snaps
            .range(..=tick)
            .next_back()
            .ok_or(TapeError::Forward)?;
        self.world.restore(snap);
        self.tick = base;
        let later: Vec<u64> = self
            .checkpoints
            .range(base + 1..)
            .map(|(t, _)| *t)
            .collect();
        for t in later {
            self.checkpoints.remove(&t);
            self.snaps.remove(&t);
        }
        self.run_to(tick);
        Ok(())
    }

    /// The current tick (ticks run so far).
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The world, read-only: the renderer reads, never drives.
    pub fn world(&self) -> &W {
        &self.world
    }

    /// Checkpoint hashes by tick.
    pub fn checkpoints(&self) -> &BTreeMap<u64, Digest> {
        &self.checkpoints
    }

    /// The hash of the current state.
    pub fn state_hash(&self) -> Digest {
        state_hash(&self.world)
    }

    /// The recorded inputs by tick.
    pub fn inputs(&self) -> &BTreeMap<u64, Vec<W::Input>> {
        &self.inputs
    }

    /// The checkpoint log as one `honest-core` chain (rows: tick u64 LE ‖
    /// hash), so a whole run is vouched for by one anchor.
    pub fn log_chain<'d>(&self, domain: &'d [u8]) -> Chain<'d> {
        log_chain(domain, &self.checkpoints)
    }
}

/// A checkpoint log as a `honest-core` chain; the genesis is the empty string.
pub fn log_chain<'d>(domain: &'d [u8], log: &BTreeMap<u64, Digest>) -> Chain<'d> {
    let mut c = Chain::new(domain, b"");
    for (t, h) in log {
        let mut row = [0u8; 40];
        row[..8].copy_from_slice(&t.to_le_bytes());
        row[8..].copy_from_slice(h);
        c.append(&row);
    }
    c
}

/// The result of comparing two checkpoint logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Comparison {
    /// Every common checkpoint has the same hash, and there is at least one.
    pub identical: bool,
    /// Checkpoints present in both logs.
    pub common: u64,
    /// The first common tick whose hashes differ.
    pub first_mismatch: Option<u64>,
    /// Checkpoints present in only one log (not compared).
    pub uncompared: u64,
}

/// Compare two checkpoint logs.
pub fn compare(a: &BTreeMap<u64, Digest>, b: &BTreeMap<u64, Digest>) -> Comparison {
    let mut common = 0;
    let mut first = None;
    for (t, ha) in a {
        if let Some(hb) = b.get(t) {
            common += 1;
            if ha != hb && first.is_none() {
                first = Some(*t);
            }
        }
    }
    let uncompared = (a.len() as u64 + b.len() as u64) - 2 * common;
    Comparison {
        identical: common > 0 && first.is_none(),
        common,
        first_mismatch: first,
        uncompared,
    }
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
