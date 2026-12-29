# tick-tape 0.1 specification

Source: Gettysburg Stage 5 item 14 ("a fixed-step simulation clock,
separate from rendering"), generalised from a battle to any world.

## 1. Pacer

State: `tick_us > 0`, `rate_num > 0`, `rate_den > 0`, accumulator `acc`
(u128). Let `unit = tick_us · rate_den`.

- `advance(frame_us)`: `acc += frame_us · rate_num`; `owed = ⌊acc / unit⌋`;
  `acc −= owed · unit`; returns `owed`. Every owed tick must be run.
- `alpha() = (acc, unit)`: presentation only.
- `behind(ran) = Σ owed − ran`.
- `cap_schedule_n(fps, n)`: `max(n, fps)` frames, frame `i` =
  `⌊(acc + 10^6) / fps⌋` carrying the remainder, so the mean is exact.

## 2. World

`step(tick, inputs)` (inputs in scheduled order), `encode(sink)` (canonical
state bytes; nothing that depends on frame time), `snapshot`, `restore`.

## 3. Tape

- Starts at tick 0 with a checkpoint at tick 0.
- `schedule(t, input)`: refused if `t < tick`; appended to tick `t`'s list.
- A step runs `world.step(tick, inputs[tick])`, then `tick += 1`; if
  `tick % every == 0`, records `SHA256(encode)` and a snapshot at `tick`.
- `rewind(t)`: refused if `t > tick`; restores the latest snapshot at
  `b ≤ t`, sets `tick = b`, drops checkpoints and snapshots after `b`, then
  runs to `t`. Inputs are kept.
- `log_chain(domain)`: an `honest-core` chain with empty genesis and one
  40-byte row per checkpoint in tick order: tick u64 LE ‖ hash.

## 4. Compare

Over ticks present in both logs: `common` = their count, `first_mismatch` =
the least such tick whose hashes differ, `uncompared` = ticks in only one
log. `identical = common > 0 ∧ first_mismatch = None`.
