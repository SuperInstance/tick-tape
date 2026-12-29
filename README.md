# tick-tape

A fixed-step simulation clock kept apart from rendering, and a tape that
proves two runs identical.

- **`Pacer`**: wall time in, whole ticks out, through an integer accumulator
  (microseconds times an integer playback ratio). Every owed tick runs; none
  is dropped or merged, however long the frame. A slow machine runs the
  same simulation behind wall time, never a different one. `alpha()` gives
  the renderer the fraction of the next tick elapsed, as an exact ratio; it
  never enters state. No allocation.
- **`Tape`**: a `World`, the inputs scheduled against the ticks they take
  effect on, and hashed checkpoints with snapshots every `n` ticks.
  `rewind(t)` restores the nearest snapshot at or before `t` and replays the
  recorded inputs, so a rewind lands on identical state.
- **`compare`**: two checkpoint logs in, the first tick where they differ
  out. `log_chain` turns a log into one `honest-core` chain, so a whole run
  is vouched for by one anchor.

The same tape serves live sensors: schedule each reading on the tick it
arrived at, and the recorded session replays bit for bit. (A rerun of the
live session would not, because arrival order is an input; record it.)

`no_std` + `alloc`, MSRV 1.70, depends only on `honest-core`.

## Example

```rust
use honest_core::Sink;
use tick_tape::{cap_schedule, compare, Pacer, Tape, World};

/// A room thermometer the simulation feeds now and a sensor feeds later.
#[derive(Clone, Default)]
struct Room { milli_c: i64 }

impl World for Room {
    type Input = i64; // a reading, in milli-degrees
    type Snapshot = i64;
    fn step(&mut self, _tick: u64, readings: &[i64]) {
        if let Some(r) = readings.last() { self.milli_c = *r; }
    }
    fn encode<S: Sink>(&self, out: &mut S) { out.put(&self.milli_c.to_le_bytes()); }
    fn snapshot(&self) -> i64 { self.milli_c }
    fn restore(&mut self, s: &i64) { self.milli_c = *s; }
}

let run = |frames: &[u64]| {
    let mut tape = Tape::new(Room::default(), 10).unwrap();
    for (tick, reading) in [(3, 21_500), (40, 22_100), (77, 21_900)] {
        tape.schedule(tick, reading).unwrap();
    }
    let mut pacer = Pacer::new(100_000, 1, 1).unwrap(); // 100 ms ticks, real time
    let mut i = 0;
    while tape.tick() < 100 {
        tape.run(pacer.advance(frames[i % frames.len()])).unwrap();
        i += 1;
    }
    tape
};

let smooth = run(&cap_schedule(144));
let hitchy = run(&[16_667, 900_000, 3_000]);
assert!(compare(smooth.checkpoints(), hitchy.checkpoints()).identical);

let mut rewound = run(&cap_schedule(30));
rewound.rewind(35).unwrap();
rewound.run_to(100);
assert_eq!(rewound.state_hash(), smooth.state_hash());
```

## Proven against

- Gettysburg Stage 5 item 14 (`gettys5/clock.py`): ticks owed and alpha for
  every frame of the four reference schedules (30 and 144 fps at 60x, a
  hitch at 1x, 120x), and the reference world's march positions and events
  (1,000 yd at quick time arrives at tick 703), ported in the tests.
- 30 fps, 144 fps, a 500 ms and a 1.6 s hitch, and 120x playback give
  identical checkpoints; random frame schedules and rates (60 cases) give
  identical checkpoints; rewinding to any tick and running on lands on the
  straight run's checkpoints (40 cases).
- The negative control bites: a position integrated with float frame time
  ends on different bits at 30 and 144 fps.

## How it meshes

State hashes and the log chain are `honest-core` SHA-256 and `Chain`. A
`strip-check` run is two tapes compared. A world's inputs can be
`honest-silence` frames stamped on arrival ticks, and an `actor-clocks`
sample can place each actor's events on the tape's ticks.

## Licence

MIT.
