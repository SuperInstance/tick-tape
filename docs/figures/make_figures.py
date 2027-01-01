"""Rebuild every README figure from the crate's own output.

    python3 docs/figures/make_figures.py

Runs `cargo run --release --example proving_ground -- json` and draws the SVGs
next to this file. Standard library only; svgkit.py is the drawing helper.
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from svgkit import (AXIS, CRITICAL, GRID, INK, INK2, PANEL, SERIES, Svg, nice_ticks)  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(HERE))
out = subprocess.run(
    ["cargo", "run", "--quiet", "--release", "--example", "proving_ground", "--", "json"],
    cwd=ROOT, check=True, capture_output=True, text=True).stdout
D = json.loads(out)


def save(svg, name):
    svg.save(os.path.join(HERE, name))
    print("wrote", name)


# ------------------------------------------------------------ 1. the pipeline
s = Svg(860, 300, "How tick-tape turns frames into a checkable run",
        "Wall-clock frame times go into Pacer::advance, which returns the whole ticks owed; "
        "Tape::run steps the world once per tick with that tick's scheduled inputs; every n ticks "
        "the state is hashed into a checkpoint. The renderer reads alpha and the world but never writes.")
s.text(24, 28, "Frames decide how many ticks run now, never what a tick does", size=14, weight=600)
s.box(24, 56, 170, 96, "Frames", ["wall time per frame", "frame_us (any: 30 fps,", "144 fps, a 1.6 s hitch)"],
      accent=INK2)
s.box(222, 56, 190, 96, "Pacer::advance", ["acc += frame_us · rate_num", "owed = floor(acc / unit)", "acc −= owed · unit"],
      accent=SERIES[0], mono_lines=True)
s.box(440, 56, 190, 96, "Tape::run(owed)", ["for each owed tick t:", "world.step(t, inputs[t])", "tick += 1"],
      accent=SERIES[1], mono_lines=True)
s.box(658, 56, 178, 96, "Checkpoint", ["every n ticks:", "SHA-256(encode)", "+ snapshot"], accent=SERIES[2])
s.arrow(196, 104, 220, 104)
s.arrow(414, 104, 438, 104)
s.arrow(632, 104, 656, 104)
s.box(222, 190, 190, 80, "Renderer", ["alpha = acc / unit", "reads, never writes"], accent=INK2, mono_lines=False)
s.arrow(317, 154, 317, 188)
s.box(440, 190, 190, 80, "Input tape", ["schedule(t, input)", "orders, sensor readings"], accent=SERIES[1],
      mono_lines=False)
s.arrow(535, 188, 535, 154)
s.box(658, 190, 178, 80, "Check", ["compare(a, b)", "log_chain → anchor"], accent=SERIES[2], mono_lines=True)
s.arrow(747, 154, 747, 188)
save(s, "pipeline.svg")

# ------------------------------------------------------- 2. the accumulator
s = Svg(900, 400, "The accumulator: whole ticks run, the fraction goes to the renderer",
        "Two real frame schedules. x is wall time, y is simulated time in ticks. The dashed line is "
        "exact simulated time; the blue staircase is ticks run; each orange dot is ticks run plus alpha "
        "at the end of a frame, and lies exactly on the dashed line.")
s.text(24, 28, "Ticks run (staircase) plus alpha (dots) is exactly simulated time (dashed)", size=14, weight=600)
s.text(24, 48, "ticks so far · unit + acc = wall_us · rate_num, checked after every frame", size=12, fill=INK2, mono=True)
for k, tr in enumerate(D["traces"]):
    ox = 70 + k * 430
    x0, x1, y0, y1 = ox, ox + 360, 80, 320
    rows = tr["rows"]
    wall_end = rows[-1][1]
    ideal_end = wall_end * tr["rate"] / tr["tick_us"]
    ymax = max(1, int(ideal_end) + 1)
    xmax_ms = wall_end / 1000
    xt = nice_ticks(0, xmax_ms, 4)
    m = s.frame(x0, y0, x1, y1, (0, xt[-1] if xt[-1] >= xmax_ms else xmax_ms), (0, ymax), xt, list(range(ymax + 1)),
                xlabel="wall time (ms)", ylabel="ticks" if k == 0 else "", xfmt=lambda v: f"{v:g}",
                yfmt=lambda v: f"{v:g}")
    xr = xt[-1] if xt[-1] >= xmax_ms else xmax_ms
    # ideal line
    s.line(*m(0, 0), *m(xr, xr * 1000 * tr["rate"] / tr["tick_us"]), stroke=INK2, dash="4 4")
    # staircase of ticks run
    pts = [m(0, 0)]
    prev = 0
    for f, w, owed, tot, acc, unit in rows:
        x = w / 1000
        pts.append(m(x, prev))
        pts.append(m(x, tot))
        prev = tot
    pts.append(m(xr, prev))
    s.poly(pts, stroke=SERIES[0], sw=2)
    for f, w, owed, tot, acc, unit in rows:
        x = w / 1000
        bx, by = m(x, tot)
        ax, ay = m(x, tot + acc / unit)
        s.line(bx, by, ax, ay, stroke=SERIES[1], sw=1.5)
        s.circle(ax, ay, r=4, fill=SERIES[1])
        s.line(bx, y1, bx, y1 + 6, stroke=INK, sw=1)
    s.text(x0, 70, f"{tr['name']}  (tick = {tr['tick_us'] // 1000} ms simulated)", size=13, weight=600)
    # annotate the hitch frame
    if k == 0:
        f, w, owed, tot, acc, unit = rows[3]
        px, py = m(w / 1000, tot)
        s.text(px - 8, py - 40, f"1.6 s frame: {owed} ticks owed, both run", size=11, fill=INK, anchor="end")
        s.text(px - 8, py - 25, f"alpha = {acc}/{unit}", size=11, fill=INK2, anchor="end", mono=True)
    else:
        s.text(x1, y1 - 8, f"{len(rows)} frames, {rows[-1][3]} ticks", size=11, fill=INK2, anchor="end")
s.rect(70, 366, 22, 3, fill=SERIES[0], rx=1)
s.text(98, 372, "ticks run", size=11, fill=INK)
s.circle(178, 368, r=4, fill=SERIES[1])
s.text(188, 372, "ticks run + alpha at each frame end", size=11, fill=INK)
s.line(410, 368, 434, 368, stroke=INK2, dash="4 4")
s.text(440, 372, "exact simulated time = wall · rate / tick", size=11, fill=INK)
s.text(690, 372, "| frame ends", size=11, fill=INK2)
save(s, "accumulator.svg")

# --------------------------------------------------- 3. rewind by replay
R = D["rewind"]
inputs = D["inputs"]
now, to, snap, every = R["now"], R["to"], R["snap"], R["every"]
s = Svg(860, 300, "Rewind is the nearest snapshot plus a replay of the input tape",
        f"Timeline of a run to tick {now} with checkpoints every {every} ticks. Rewinding to tick {to} "
        f"restores the snapshot at tick {snap}, drops later checkpoints, and replays {to - snap} ticks "
        "with the recorded inputs; running on lands on the same checkpoints.")
s.text(24, 28, f"rewind({to}): restore the snapshot at {snap}, replay {to - snap} ticks, land on identical state",
       size=14, weight=600)
X0, X1, Y = 40, 820, 150


def tx(t):
    return X0 + t / now * (X1 - X0)


s.line(X0, Y, X1, Y, stroke=AXIS, sw=2)
for t in range(0, now + 1, every):
    big = t % 300 == 0
    s.line(tx(t), Y - (9 if big else 5), tx(t), Y + (9 if big else 5), stroke=SERIES[2] if t <= snap else GRID, sw=1.5)
    if big:
        s.text(tx(t), Y + 26, str(t), size=11, fill=INK2, anchor="middle")
for t in inputs:
    x = tx(t)
    s.add(f'<path d="M{x:.1f},{Y - 30} l5,6 l-5,6 l-5,-6 z" fill="{SERIES[1]}" stroke="#ffffff" stroke-width="1"/>')
s.add(f'<path d="M{X0 + 4:.1f},{Y + 46} l5,6 l-5,6 l-5,-6 z" fill="{SERIES[1]}"/>')
s.text(X0 + 16, Y + 56, "inputs on the tape, ticks " + ", ".join(map(str, inputs)) + " (kept by the rewind)", size=11,
       fill=INK)
s.text(X0, Y - 56, f"checkpoint every {every} ticks: hash + snapshot (green: kept after the rewind)", size=11, fill=INK2)
# now marker and the rewind arc (above the line, right half)
s.circle(tx(now), Y, r=6, fill=INK)
s.text(X1, Y + 44, f"now = {now}", size=11, fill=INK, anchor="end")
s.arrow(tx(now) - 6, Y - 12, tx(snap) + 2, Y - 12, stroke=INK2, curve=46)
s.text((tx(now) + tx(snap)) / 2, Y - 66, f"1. restore snapshot at {snap}; drop checkpoints after it", size=12,
       fill=INK, anchor="middle")
s.rect(tx(snap), Y - 4, tx(to) - tx(snap), 8, fill=SERIES[0], rx=3)
s.circle(tx(snap), Y, r=5, fill=SERIES[2])
s.circle(tx(to), Y, r=6, fill=SERIES[0])
s.line(tx(to), Y + 8, tx(to), Y + 48, stroke=SERIES[0])
s.text(tx(to) + 8, Y + 64, f"2. replay ticks {snap}..{to} with the recorded inputs", size=12, fill=INK)
s.text(X0, 284, f"3. run on to {now}: every checkpoint equals the straight run's "
       f"(identical = {str(R['identical']).lower()}). Rewinding to any tick behaves the same (table below).",
       size=12, fill=INK2)
save(s, "rewind.svg")

# ----------------------------------------------- 4. localising a difference
C, F = D["coarse"], D["fine"]
s = Svg(860, 280, "Comparing checkpoint logs localises a difference to one checkpoint interval",
        "Two runs that differ in one order at tick 401. With a checkpoint every 60 ticks the first "
        "differing checkpoint is 420; with a checkpoint every tick it is 402, the state just after "
        "the changed tick.")
s.text(24, 28, "One order changed at tick 401: where does compare first see it?", size=14, weight=600)


def strip(cells, y, x0, x1, title, first, lo, hi):
    w = (x1 - x0) / len(cells)
    s.text(x0, y - 10, title, size=12, fill=INK)
    for i, (t, same) in enumerate(cells):
        s.rect(x0 + i * w + 0.5, y, max(w - 1, 0.8), 26, fill="#dfe3e8" if same else CRITICAL, rx=2 if w > 6 else 0)
    for t in (lo, hi):
        i = [c[0] for c in cells].index(t) if t in [c[0] for c in cells] else None
        if i is not None:
            s.text(x0 + i * w + w / 2, y + 42, str(t), size=11, fill=INK2, anchor="middle")
    i = [c[0] for c in cells].index(first)
    s.line(x0 + i * w + w / 2, y + 30, x0 + i * w + w / 2, y + 48, stroke=INK)
    s.text(x0 + i * w + w / 2, y + 62, f"first_mismatch = {first}", size=12, weight=600, anchor="middle")


strip(C, 76, 40, 820, "checkpoint every 60 ticks (ticks 0 to 900): grey = same hash, red = different", D["first"], 0, 900)
strip(F, 176, 40, 820, "checkpoint every tick (ticks 280 to 420)", D["first_fine"], 280, 420)
s.text(40, 268, "The difference lies in the interval ending at the first mismatching checkpoint; a finer log, "
       "or a replay with n = 1, names the tick.", size=11, fill=INK2)
save(s, "localise.svg")
