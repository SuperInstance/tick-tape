# tick-tape (Python)

Python wheel of the Rust crate [`tick-tape`](https://crates.io/crates/tick-tape):
a fixed-step clock kept apart from rendering. Every owed tick runs, however
long the frame; checkpoints are hashed; a rewind restores a snapshot and
replays the recorded inputs; `compare` proves two runs identical. The world
is any Python object with `step(tick, inputs)`, `encode() -> bytes`,
`snapshot()` and `restore(s)`.

```python
import tick_tape as tt

class Room:
    def __init__(self): self.milli_c = 0
    def step(self, tick, readings):
        if readings: self.milli_c = readings[-1]
    def encode(self): return self.milli_c.to_bytes(8, "little", signed=True)
    def snapshot(self): return self.milli_c
    def restore(self, s): self.milli_c = s

def run(frames):
    tape = tt.Tape(Room(), every=10)
    for tick, reading in [(3, 21_500), (40, 22_100), (77, 21_900)]:
        tape.schedule(tick, reading)          # sensor readings on their arrival ticks
    pacer, i = tt.Pacer(tick_us=100_000), 0
    while tape.tick < 100:
        tape.run(pacer.advance(frames[i % len(frames)]))
        i += 1
    return tape

a, b = run(tt.cap_schedule(144)), run([16_667, 900_000, 3_000])
assert tt.compare(a.checkpoints(), b.checkpoints())["identical"]
```

MIT licence.
