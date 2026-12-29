import pathlib
import random

import pytest
import tick_tape as tt

VEC = pathlib.Path(__file__).resolve().parents[2] / "tests" / "vectors" / "clock-ref.txt"


def test_pacer_matches_reference_frames():
    n = 0
    for line in VEC.read_text().splitlines():
        if not line.startswith("frame "):
            continue
        head, frames, ticks, alpha = line.split("|")
        _, name, rate, den = head.split()
        p = tt.Pacer(1_000_000, int(rate), 1)
        for f, t, a in zip(*(map(int, x.split()) for x in (frames, ticks, alpha))):
            assert p.advance(f) == t
            assert p.alpha() == (a, int(den))
        n += 1
    assert n == 4


class Walker:
    def __init__(self):
        self.pos = 0
        self.dest = 0

    def step(self, tick, inputs):
        for i in inputs:
            self.dest = i
        if self.pos < self.dest:
            self.pos += 1425  # milli-yards per second at quick time

    def encode(self):
        return self.pos.to_bytes(8, "little") + self.dest.to_bytes(8, "little")

    def snapshot(self):
        return (self.pos, self.dest)

    def restore(self, s):
        self.pos, self.dest = s


def run(frames, rate=60, until=900):
    tape = tt.Tape(Walker(), every=60)
    tape.schedule(5, 1_000_000)
    p, i = tt.Pacer(1_000_000, rate, 1), 0
    while tape.tick < until:
        tape.run(p.advance(frames[i % len(frames)]))
        i += 1
    return tape


def test_any_schedule_same_run_and_rewind():
    base = run(tt.cap_schedule(60))
    rng = random.Random(1)
    for _ in range(10):
        frames = [rng.randint(1, 2_000_000) for _ in range(rng.randint(1, 20))]
        assert tt.compare(base.checkpoints(), run(frames, rng.randint(1, 200)).checkpoints())["identical"]
    t = run(tt.cap_schedule(30))
    end, straight = t.tick, t.checkpoints()
    t.rewind(333)
    t.run_to(end)
    assert tt.compare(straight, t.checkpoints())["identical"]
    assert t.log_head(b"tt") == base.log_head(b"tt") or t.tick != base.tick


def test_errors_surface():
    class Bad(Walker):
        def step(self, tick, inputs):
            raise RuntimeError("boom")

    tape = tt.Tape(Bad())
    with pytest.raises(RuntimeError):
        tape.run(1)
    with pytest.raises(ValueError):
        tt.Tape(Walker(), every=0)
    good = tt.Tape(Walker())
    good.run(3)
    with pytest.raises(ValueError):
        good.schedule(1, 5)


def test_readme_example():
    text = (pathlib.Path(__file__).resolve().parents[1] / "README.md").read_text()
    exec(compile(text.split("```python")[1].split("```")[0], "README.md", "exec"), {})
