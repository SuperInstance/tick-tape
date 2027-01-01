# tick-tape

A fixed-step simulation clock kept apart from rendering, and a tape that
proves two runs identical.

![Frames go into Pacer::advance, which returns whole ticks owed; Tape::run steps the world with each tick's inputs and hashes a checkpoint every n ticks](docs/figures/pipeline.svg)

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
- **`compare`**: two checkpoint logs in, the first checkpoint tick where
  they differ out, with how many checkpoints only one log has. `log_chain` turns a log into one `honest-core` chain, so a whole run
  is vouched for by one anchor.

The same tape serves live sensors: schedule each reading on the tick it
arrived at, and the recorded session replays bit for bit. (A rerun of the
live session would not, because arrival order is an input; record it.)

`no_std` + `alloc`, MSRV 1.70, depends only on `honest-core`.

**What it is for.** You run a simulation (a game, a battle model, a control
loop fed by sensors) and draw it on screens whose frame rate you do not
control. You want the simulation to be *the same run* at 30 fps, at 144 fps,
through a 1.6-second hitch and at 120x playback; you want to rewind to any
tick and land on exactly the state you had; and you want to prove two runs
identical, or name where they part, by comparing short hashes.

**What it is not.** It does not make your world deterministic: it guarantees
that frames never change *which* ticks run with *which* inputs, and it
hashes what your `World::encode` writes. A step that reads frame time, a
clock, a random source or unordered iteration breaks the guarantee, and the
crate cannot see it. It is not a networking rollback library and it does not
cap catch-up work. See [What this version does and does not do](#what-this-version-does-and-does-not-do).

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

This block runs as a doctest. The numbers below come from
`cargo run --release --example proving_ground`, which drives the Gettysburg
reference world the tests use (bodies marching on routes, positions in
milli-yards).

## The idea, from intuition to equations

### The intuition

A film projector and the camera that shot the film need not agree on speed:
the story is in the frames of film, not in how fast they are shown. Here the
"film" is the sequence of simulation ticks, each a fixed slice of simulated
time (one second, say). The screen's frames are only a way of *looking*: each
frame asks "how much wall time has passed?", and the clock answers "then
these whole ticks are now due". A long frame does not make a tick longer; it
makes more ticks due. What is left over, less than one tick, is not lost: it
waits in the accumulator, and the renderer may use it to draw between two
states (that fraction is `alpha`). Because the simulation only ever advances
by whole ticks with the inputs written against those ticks, every screen
sees the same film. Glenn Fiedler's "Fix your timestep!" (2004) made this
pattern standard in games, with a floating-point accumulator; this crate does
it in integers, so it never drifts.

### Definitions

- **Tick length** `tick_us` (simulated microseconds per tick) and **playback
  ratio** `rate_num / rate_den` (simulated seconds per wall second). The
  **unit** is `U = tick_us · rate_den`.
- **Frame** `f_i`: wall microseconds since the previous frame. **Wall time**
  `W = f_1 + … + f_m`.
- **Accumulator** `acc` (`u128`): `advance(f)` does `acc += f · rate_num`;
  `owed = ⌊acc / U⌋`; `acc −= owed · U`; returns `owed`. **Alpha** is
  `acc / U`, as the exact pair `(acc, U)`.
- **World**: a state machine. `step(tick, inputs)` maps a state to the next
  state; `encode` writes the state's canonical bytes. With the inputs as a
  function `I(t)` of the tick, the world is a **Mealy machine** whose input
  alphabet is `(t, I(t))` and whose output at a checkpoint is the hash.
- **Tape**: the world, the input schedule `I`, the tick counter, and every
  `n` ticks a **checkpoint** `h_t = SHA-256(encode(s_t))` with a snapshot.
- **Checkpoint log**: the map `t ↦ h_t`. **`log_chain`** hashes it into one
  `honest-core` chain: head_0 from the domain and an empty genesis, then
  head_k = SHA-256(domain ‖ "/record" ‖ head_(k−1) ‖ t_k ‖ h_(t_k)).

### The precise statements

**Proposition 1 (the accumulator invariant).** After any frames
`f_1, …, f_m`,

```text
ticks_so_far · U + acc = W · rate_num,      0 ≤ acc < U
```

so `ticks_so_far = ⌊W · rate_num / U⌋` and alpha = `(W · rate_num mod U) / U`.
*Status: proven* (induction on frames: `advance` adds `f · rate_num` to both
sides, then moves whole units from `acc` to the count; integers, no rounding).
*Tested:* the four Gettysburg reference schedules frame by frame
(`tests/reference.rs`), every frame of the worked example below, and random
tick lengths, playback ratios and frame schedules in the proving ground:

| Invariant: ticks so far = ⌊wall_us · rate_num / (tick_us · rate_den)⌋ and alpha = the remainder | Checked |
|---|---|
| random tick lengths, playback ratios and frame schedules | 2000 schedules, 205625 frames, 0 violations |

The consequence that matters: **the number of ticks owed depends only on the
total wall time, never on how it was split into frames.** No tick is dropped
or merged by a long frame, and no rounding error accumulates, which a
floating-point accumulator cannot promise.

![The accumulator under two real frame schedules](docs/figures/accumulator.svg)

**Proposition 2 (frames never change the run).** Let the state after `T` ticks
be `s_T = step(… step(s_0, 0, I(0)) …, T − 1, I(T − 1))`. If `step` and
`encode` depend only on the state, the tick and that tick's inputs, then every
frame schedule, playback ratio, and split of the work into `run` calls that
reaches tick `T` produces the same `s_T` and the same checkpoint log up to `T`.
*Status: proven* given the hypothesis (read from the code: `Tape::run(n)`
steps `n` times in tick order with `inputs[tick]`, and the pacer only chooses
`n`; Proposition 1 makes the total the same). The hypothesis is about your
world and is *tested*, not proven: the five schedules below, 60 random
schedules and rates in `tests/determinism.rs`, and a negative control that
shows what breaks when it fails.

In the language of the fleet's math doc, this is **non-interference** from the
frame schedule to the world state, checked as a two-run hyperproperty: run
twice with different frames, compare.

**Proposition 3 (rewind lands exactly).** `rewind(t)` restores the snapshot at
`b`, the latest checkpoint at or before `t`, sets the tick to `b`, drops later
checkpoints, and runs `t − b` ticks. If `restore(snapshot(s))` reproduces `s`
and the inputs at ticks `≥ b` are unchanged, the state at `t` and every later
checkpoint equal the straight run's. *Status: proven* (Proposition 2 applied
from `b`). *Tested:* 40 random rewinds in the tests and the table below.

![Rewind as snapshot plus replay](docs/figures/rewind.svg)

**Proposition 4 (where two runs part).** Suppose two runs first differ in
state after step `t*`, so their states differ at tick `t* + 1`. Then
`compare` reports as `first_mismatch` the first checkpoint tick `≥ t* + 1` at
which the hashes differ; if the difference lasts until the next checkpoint
that is `⌈(t* + 1)/n⌉ · n`. With `n = 1` it is `t* + 1` itself. Two equal
hashes mean equal encodings unless SHA-256 has a collision. *Status: proven*
(read from the code: `compare` walks common ticks in order); a difference
that appears and disappears between checkpoints is invisible by construction.

![Where compare first sees a changed order](docs/figures/localise.svg)

**Proposition 5 (one anchor vouches for the run; a replay names the record).**
The log chain is linked time-stamping (Haber and Stornetta 1991): the head
commits to every checkpoint in order. Changing any checkpoint changes the
head, so an anchored verifier fails at the end of the log (`FinalHead`). That
detects, but does not localise. Re-running the tape and accepting a record
only if its hash recurs fails at the exact record that holds the change.
*Status: proven* for detection, up to SHA-256 collisions; *tested* below with
one flipped bit. This is row 10 of "The mathematics under the fleet" (chain
binds order, replay re-derives each record, an unanchored chain is reported as
unanchored, never as passed), and the run shows both halves of it.

### A worked example

The hitch schedule at 1x playback, 1 s ticks (`U = 1 000 000`):

| Frame | frame_us | wall_us | ticks owed | ticks so far | alpha |
|---|---|---|---|---|---|
| 1 | 16667 | 16667 | 0 | 0 | 16667/1000000 |
| 2 | 500000 | 516667 | 0 | 0 | 516667/1000000 |
| 3 | 7000 | 523667 | 0 | 0 | 523667/1000000 |
| 4 | 1600000 | 2123667 | 2 | 2 | 123667/1000000 |
| 5 | 16666 | 2140333 | 0 | 2 | 140333/1000000 |

The first three frames add up to 523 667 µs: no whole tick yet, and alpha
grows to 523667/1000000. The fourth frame is 1.6 s long. The accumulator holds
523 667 + 1 600 000 = 2 123 667, which is 2 whole ticks and 123 667 left over:
`advance` returns 2, both ticks run in this frame, and alpha drops to
123667/1000000. Check Proposition 1 on the last row: 2 · 1 000 000 + 140 333 =
2 140 333 = wall_us · 1.

At 144 fps and 60x playback each frame is about 0.42 of a tick, so most frames
run no tick and every second or third frame runs one; alpha is what lets the
renderer move smoothly in between:

| Frame | frame_us | wall_us | ticks owed | ticks so far | alpha |
|---|---|---|---|---|---|
| 1 | 6944 | 6944 | 0 | 0 | 416640/1000000 |
| 2 | 6944 | 13888 | 0 | 0 | 833280/1000000 |
| 3 | 6945 | 20833 | 1 | 1 | 249980/1000000 |
| 4 | 6944 | 27777 | 0 | 1 | 666620/1000000 |
| 5 | 6945 | 34722 | 1 | 2 | 83320/1000000 |
| 6 | 6944 | 41666 | 0 | 2 | 499960/1000000 |
| 7 | 6945 | 48611 | 0 | 2 | 916660/1000000 |
| 8 | 6944 | 55555 | 1 | 3 | 333300/1000000 |
| 9 | 6945 | 62500 | 0 | 3 | 750000/1000000 |
| 10 | 6944 | 69444 | 1 | 4 | 166640/1000000 |
| 11 | 6944 | 76388 | 0 | 4 | 583280/1000000 |
| 12 | 6945 | 83333 | 0 | 4 | 999980/1000000 |

## Measured, not claimed

**The same run under any frame schedule.** The reference world, 1 s ticks,
checkpoint every 60 ticks, 1800 ticks (30 minutes simulated), each run
compared with the first row. The log-chain head uses the domain
`tick-tape/demo`:

| Frames | Frames drawn | Checkpoints | Identical to 30 fps | Log chain head |
|---|---|---|---|---|
| 30 fps, 60x | 900 | 31 | true (31 common) | c43f8e9b61cc… |
| 144 fps, 60x | 4320 | 31 | true (31 common) | c43f8e9b61cc… |
| hitches of 0.5 s and 1.6 s, 60x | 72 | 31 | true (31 common) | c43f8e9b61cc… |
| 60 fps, 120x | 900 | 31 | true (31 common) | c43f8e9b61cc… |
| one frame of 30 s, 60x | 1 | 31 | true (31 common) | c43f8e9b61cc… |

Even a single 30-second frame, which runs all 1800 ticks at once, gives the
same 31 checkpoints and the same head.

**The negative control.** Integrating position by frame time, as a naive loop
does, ends on different bits at 30 and 144 fps. The reference world computes
position from ticks elapsed and lands on the exact integer:

| Negative control: 600 wall seconds at 60x, quick time (85.5 yd/min) | Position after 36,000 simulated seconds |
|---|---|
| float position += speed · frame time, 30 fps | 51300.000000003834 yd (bits 40e90c800000020f) |
| float position += speed · frame time, 144 fps | 51300.000000040483 yd (bits 40e90c80000015bc) |
| tick-tape reference world, position from ticks elapsed, any frames | 51300000 milli-yards |

**Rewind.** A straight run to tick 1800 at 30 fps, rewound to each tick below,
then run on to 1800:

| Rewind to | Snapshot restored | Ticks replayed to land | Checkpoints after running on | Identical to straight run |
|---|---|---|---|---|
| 1799 | 1740 | 59 | 31 (kept 30) | true |
| 1000 | 960 | 40 | 31 (kept 17) | true |
| 959 | 900 | 59 | 31 (kept 16) | true |
| 400 | 360 | 40 | 31 (kept 7) | true |
| 61 | 60 | 1 | 31 (kept 2) | true |
| 0 | 0 | 0 | 31 (kept 1) | true |

**Localising a difference.** The same script, with one order changed (at
tick 401 unit a turns back to 250 yd instead of 0):

| Comparison | identical | common | first_mismatch | uncompared |
|---|---|---|---|---|
| checkpoint every 60 ticks | false | 31 | 420 | 0 |
| checkpoint every tick | false | 1801 | 402 | 0 |
| straight run vs the same run stopped at 600 | true | 11 | none | 20 |

The last row is a caveat, not a success: `identical` covers only the ticks
both logs have (see item 1 below).

**The hash chain.** The 31 checkpoints of the straight run form a chain with
anchored head c43f8e9b61cc…. One bit is flipped in the hash at tick 600
(record 11).
"Replay" here is the same tape re-run at 144 fps.

| Verifier | Untouched log | Log with one flipped bit |
|---|---|---|
| anchor only (recompute the chain) | Anchored { records: 31 } | FAIL seq 32 FinalHead |
| anchor + replay (re-run the tape, accept a record only if its hash recurs) | Anchored { records: 31 } | FAIL seq 11 RecordRejected |
| compare with the replayed log | identical true | first_mismatch 600 |

From the old README, still true and checked by the tests: Gettysburg Stage 5
item 14 (`gettys5/clock.py`), ticks owed and alpha for every frame of the
four reference schedules (30 and 144 fps at 60x, a hitch at 1x, 120x), and the
reference world's march positions and events (1,000 yd at quick time arrives
at tick 703).

## When to reach for it

- **Simulations drawn on screens**: games, battle or traffic models, anything
  where frame rate varies and the outcome must not.
- **Replays and rewinds**: record inputs against ticks, rewind to any tick,
  branch, compare.
- **Recorded sensor sessions**: schedule each reading on its arrival tick; the
  recording replays bit for bit, and a second implementation can be checked
  against it checkpoint by checkpoint.
- **Proving two builds or two machines agree**: exchange checkpoint logs, or
  just one anchored chain head.

**Look elsewhere** for rollback netcode with prediction and input delay (GGPO
style libraries), for variable-timestep physics, or if your world cannot be
made deterministic (floating point across platforms, unordered maps): then
record state, not inputs. The crates.io accumulators `renew-frame`,
`corvid_time` and `fixedstep` do the clock part without checkpoint hashing
or rewind-by-replay.

**Cost.** `Pacer::advance` is a few `u128` operations, no allocation. A tick
is one `BTreeMap` lookup plus your `step`. A checkpoint is one `encode`, one
SHA-256 and one snapshot, kept in a `BTreeMap`: memory grows by one snapshot
every `n` ticks for the length of the run. `rewind(t)` replays at most `n − 1`
ticks. `compare` is `O(k log k)` in the number of checkpoints. (Read from the
code.)

## How it fits the fleet

Row 10 of the fleet's recurring structures: hash-chained tapes, anchored
heads, replay that localises the first wrong record. Proposition 2 is the
influence order's non-interference law for one particular input, the frame
schedule: wall time may decide *when* the world steps, never *what* it does.
The same two-run comparison is what `strip-check` uses with outcome lines
stripped instead of frames changed. The never-rule "nothing inside the runtime
samples" is respected by construction: anything random enters as an input on
the tape, so it replays.

State hashes and the log chain are `honest-core` SHA-256 and `Chain`. A
`strip-check` run is two tapes compared. A world's inputs can be
`honest-silence` frames stamped on arrival ticks, and an `actor-clocks`
sample can place each actor's events on the tape's ticks.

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

## What this version does and does not do

Checked against 0.1.3 (the `main` branch on 2027-01-01) by the proving ground
and the test suite. Items 1, 2, 4, 5 and 7 are what SPEC §1, §3 and §4 specify,
and item 6 follows from the pacer and the tape being separate objects; none is
a departure from the SPEC, and all are listed because a caller should know them.

1. **`identical` covers only the ticks both logs have** (SPEC §4:
   `identical = common > 0 ∧ first_mismatch = None`). A run stopped at tick
   600 compares as identical to the full run to 1800 (11 common, 20
   uncompared). Check `identical && uncompared == 0`, or the anchors' record
   counts, when you mean "the same whole run".
2. **A difference is localised to a checkpoint interval, not a tick**, and a
   difference that heals before the next checkpoint is not seen. Use a smaller
   `n`, or replay the interval with `n = 1`, to name the tick (402 against 420
   above).
3. **Determinism is the world's job.** The crate guarantees which ticks run
   with which inputs (Propositions 1 and 2); it hashes only what `encode`
   writes and cannot detect a `step` that reads frame time, a clock, a random
   source or unordered iteration.
4. **No cap on catch-up.** A 30-second frame at 60x owes 1800 ticks and all of
   them run before the next frame. Fiedler's loop clamps the frame time to avoid
   a "spiral of death" when steps are slower than real time; here `behind()`
   reports the lag and the caller decides.
5. **A rewind keeps the recorded inputs, and there is no call to remove one.**
   Inputs scheduled after a rewind are appended to the ticks' lists, so a
   branch adds to the old future rather than replacing it.
6. **The pacer is not rewound with the tape.** After a rewind, `owed()` and
   `behind()` still count from the pacer's wall time, and alpha keeps its
   fraction until `reset_fraction()` is called.
7. **Snapshots are never pruned** except by a rewind, so memory grows with the
   length of the run.

## Reproduce the numbers and figures

```text
cargo test                                        # reference, determinism and README doctests
cargo run --release --example proving_ground      # every table in this README
python3 docs/figures/make_figures.py              # redraw every figure from the same run
```

The figure script needs only the Python standard library; `docs/figures/svgkit.py`
draws the SVGs.

## References

Cited from memory, not re-checked against the sources.

- G. Fiedler. Fix your timestep! *Gaffer on Games*, 2004.
- G. H. Mealy. A method for synthesizing sequential circuits. *Bell System Technical Journal* 34(5), 1045–1079, 1955.
- S. Haber, W. S. Stornetta. How to time-stamp a digital document. *Journal of Cryptology* 3(2), 99–111, 1991.
- S. A. Crosby, D. S. Wallach. Efficient data structures for tamper-evident logging. *USENIX Security*, 2009.
- J. A. Goguen, J. Meseguer. Security policies and security models. *IEEE Symposium on Security and Privacy*, 1982 (non-interference).
- M. R. Clarkson, F. B. Schneider. Hyperproperties. *Journal of Computer Security* 18(6), 1157–1210, 2010.
- NIST FIPS 180-4, Secure Hash Standard (SHA-256).
- "The mathematics under the fleet" (2026-12-29), structure row 10.

## Licence

MIT OR Apache-2.0, at your option (`LICENSE-MIT`, `LICENSE-APACHE`).
