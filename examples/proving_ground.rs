//! Prints every number in the README, from the crate's public API.
//!
//!     cargo run --release --example proving_ground          # tables
//!     cargo run --release --example proving_ground -- json  # data for docs/figures
//!
//! The world is the Gettysburg reference world the tests use
//! (tests/common/world.rs, a port of gettys5/world.py): bodies marching on
//! routes, positions in milli-yards computed from ticks elapsed.
#[path = "../tests/common/world.rs"]
mod world;

use honest_core::Verifier;
use std::collections::BTreeMap;
use tick_tape::{cap_schedule, compare, Pacer, Tape};
use world::{FloatWorld, Input, RefWorld};

/// The script of tests/determinism.rs: two units enter, march, one halts
/// and turns back, one order is written to a map.
fn script(turn_back_to: i64) -> Vec<(u64, Input)> {
    let u = |s: &str| s.to_string();
    vec![
        (
            0,
            Input::Enter {
                seq: 0,
                unit: u("a"),
                at_mm: 0,
            },
        ),
        (
            0,
            Input::Enter {
                seq: 1,
                unit: u("b"),
                at_mm: 500_000,
            },
        ),
        (
            5,
            Input::Move {
                seq: 2,
                unit: u("a"),
                to_mm: 1_000_000,
                double: false,
            },
        ),
        (
            7,
            Input::Move {
                seq: 3,
                unit: u("b"),
                to_mm: 3_000_000,
                double: true,
            },
        ),
        (
            300,
            Input::Say {
                seq: 4,
                seat: u("lee_map"),
                item: u("I.1:2"),
            },
        ),
        (
            400,
            Input::Halt {
                seq: 5,
                unit: u("a"),
            },
        ),
        (
            401,
            Input::Move {
                seq: 6,
                unit: u("a"),
                to_mm: turn_back_to,
                double: false,
            },
        ),
    ]
}

/// Run the script to `until` ticks, driven by `frames` (cycled) at `rate`x,
/// with 1 s ticks and a checkpoint every `every` ticks. Returns the tape and
/// the number of frames drawn.
fn run(frames: &[u64], rate: u64, until: u64, every: u64, turn: i64) -> (Tape<RefWorld>, u64) {
    let mut tape = Tape::new(RefWorld::default(), every).unwrap();
    for (t, i) in script(turn) {
        tape.schedule(t, i).unwrap();
    }
    let mut p = Pacer::new(1_000_000, rate, 1).unwrap();
    let mut i = 0;
    while tape.tick() < until {
        tape.run(p.advance(frames[i % frames.len()])).unwrap();
        i += 1;
    }
    (tape, i as u64)
}

fn hex8(d: &[u8; 32]) -> String {
    d[..6].iter().map(|b| format!("{b:02x}")).collect()
}

/// SplitMix64, as in tests/common/mod.rs.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

struct Trace {
    name: &'static str,
    rate: u64,
    tick_us: u64,
    rows: Vec<(u64, u128, u64, u128, u128, u128)>, // frame_us, wall, owed, total, acc, unit
}

fn trace(name: &'static str, frames: &[u64], rate: u64, tick_us: u64) -> Trace {
    let mut p = Pacer::new(tick_us, rate, 1).unwrap();
    let rows = frames
        .iter()
        .map(|&f| {
            let owed = p.advance(f);
            let (acc, unit) = p.alpha();
            // the accumulator invariant: owed·unit + acc = wall · rate_num
            assert_eq!(p.owed() * unit + acc, p.wall_us() * rate as u128);
            (f, p.wall_us(), owed, p.owed(), acc, unit)
        })
        .collect();
    Trace {
        name,
        rate,
        tick_us,
        rows,
    }
}

fn main() {
    let json = std::env::args().any(|a| a == "json");

    // ------------------------------------------------------- the accumulator
    let hitch = trace(
        "a 1.6 s hitch at 1x",
        &[16_667, 500_000, 7_000, 1_600_000, 16_666],
        1,
        1_000_000,
    );
    let c144 = trace("144 fps at 60x", &cap_schedule(144)[..12], 60, 1_000_000);

    // invariant over random schedules, tick lengths and playback ratios
    let mut r = Rng(0x7ACE);
    let (mut cases, mut frames_checked, mut bad) = (0u64, 0u64, 0u64);
    for _ in 0..2000 {
        let tick_us = 1 + r.below(2_000_000);
        let (num, den) = (1 + r.below(240), 1 + r.below(16));
        let mut p = Pacer::new(tick_us, num, den).unwrap();
        for _ in 0..1 + r.below(200) {
            p.advance(r.below(3_000_000));
            frames_checked += 1;
        }
        let unit = tick_us as u128 * den as u128;
        let total = p.wall_us() * num as u128;
        if p.owed() != total / unit || p.alpha() != (total % unit, unit) {
            bad += 1;
        }
        cases += 1;
    }

    // ------------------------------------------- the same run, any frames
    let runs: Vec<(&str, Vec<u64>, u64)> = vec![
        ("30 fps, 60x", cap_schedule(30), 60),
        ("144 fps, 60x", cap_schedule(144), 60),
        (
            "hitches of 0.5 s and 1.6 s, 60x",
            vec![16_667, 500_000, 7_000, 1_600_000, 16_666],
            60,
        ),
        ("60 fps, 120x", cap_schedule(60), 120),
        ("one frame of 30 s, 60x", vec![30_000_000], 60),
    ];
    let (base, _) = run(&runs[0].1, runs[0].2, 1800, 60, 0);

    // the negative control: position integrated with float frame time
    let drive = |fps: u64| {
        let mut w = FloatWorld::default();
        let frames = cap_schedule(fps);
        for i in 0..fps * 600 {
            w.frame(frames[(i % fps) as usize]);
        }
        w.pos
    };
    let (f30, f144) = (drive(30), drive(144));
    let mut tick_world = Tape::new(RefWorld::default(), 60).unwrap();
    tick_world
        .schedule(
            0,
            Input::Enter {
                seq: 0,
                unit: "u".into(),
                at_mm: 0,
            },
        )
        .unwrap();
    tick_world
        .schedule(
            1,
            Input::Move {
                seq: 1,
                unit: "u".into(),
                to_mm: 1_000_000_000,
                double: false,
            },
        )
        .unwrap();
    tick_world.run_to(36_001); // 36,000 one-second ticks of marching

    // ------------------------------------------------------------- rewind
    let rewinds = [1799u64, 1000, 959, 400, 61, 0];

    // ------------------------------------------- localising a difference
    let (changed, _) = run(&cap_schedule(30), 60, 1800, 60, 250_000);
    let cmp = compare(base.checkpoints(), changed.checkpoints());
    let (fine_a, _) = run(&cap_schedule(30), 60, 1800, 1, 0);
    let (fine_b, _) = run(&cap_schedule(30), 60, 1800, 1, 250_000);
    let cmp1 = compare(fine_a.checkpoints(), fine_b.checkpoints());
    let short = run(&cap_schedule(30), 60, 600, 60, 0).0;
    let cmp_short = compare(base.checkpoints(), short.checkpoints());

    // ----------------------------------------- the chain and its verifier
    let dom: &[u8] = b"tick-tape/demo";
    let anchor = base.log_chain(dom).anchor();
    let rows: Vec<[u8; 40]> = base
        .checkpoints()
        .iter()
        .map(|(t, h)| {
            let mut row = [0u8; 40];
            row[..8].copy_from_slice(&t.to_le_bytes());
            row[8..].copy_from_slice(h);
            row
        })
        .collect();
    let mut tampered = rows.clone();
    let flip_at = rows
        .iter()
        .position(|r| r[..8] == 600u64.to_le_bytes())
        .unwrap();
    tampered[flip_at][8] ^= 1;
    // the replay: the same tape re-run under other frames (144 fps)
    let replayed = run(&cap_schedule(144), 60, 1800, 60, 0).0;
    let verify = |log: &[[u8; 40]], replay: bool| {
        let mut v = Verifier::new(dom, b"", Some(&anchor)).unwrap();
        for row in log {
            let ok = !replay || {
                let t = u64::from_le_bytes(row[..8].try_into().unwrap());
                replayed
                    .checkpoints()
                    .get(&t)
                    .map(|h| h[..] == row[8..])
                    .unwrap_or(false)
            };
            if let Err(f) = v.push(row, None, ok) {
                return format!("FAIL seq {} {:?}", f.seq, f.kind);
            }
        }
        match v.finish() {
            Ok(o) => format!("{o:?}"),
            Err(f) => format!("FAIL seq {} {:?}", f.seq, f.kind),
        }
    };
    let mut tmap: BTreeMap<u64, [u8; 32]> = BTreeMap::new();
    for row in &tampered {
        let mut h = [0u8; 32];
        h.copy_from_slice(&row[8..]);
        tmap.insert(u64::from_le_bytes(row[..8].try_into().unwrap()), h);
    }

    if json {
        let tr = |t: &Trace| {
            format!(
                "{{\"name\":\"{}\",\"rate\":{},\"tick_us\":{},\"rows\":[{}]}}",
                t.name,
                t.rate,
                t.tick_us,
                t.rows
                    .iter()
                    .map(|(f, w, o, tot, acc, unit)| format!("[{f},{w},{o},{tot},{acc},{unit}]"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        let mut rw = base
            .inputs()
            .keys()
            .map(|k| k.to_string())
            .collect::<Vec<_>>()
            .join(",");
        rw = format!("[{rw}]");
        let mut a = run(&cap_schedule(30), 60, 1800, 60, 0).0;
        let before = a.tick();
        a.rewind(1000).unwrap();
        // the snapshot the rewind restored: the last checkpoint it kept
        let snap = *a.checkpoints().keys().next_back().unwrap();
        a.run_to(before);
        let same = compare(base.checkpoints(), a.checkpoints()).identical;
        let cells = |x: &Tape<RefWorld>, y: &Tape<RefWorld>, lo: u64, hi: u64| {
            x.checkpoints()
                .range(lo..=hi)
                .map(|(t, h)| format!("[{t},{}]", (y.checkpoints()[t] == *h) as u8))
                .collect::<Vec<_>>()
                .join(",")
        };
        println!(
            "{{\"traces\":[{},{}],\"inputs\":{rw},\"rewind\":{{\"now\":{before},\"to\":1000,\"snap\":{snap},\"every\":60,\"identical\":{same}}},\"coarse\":[{}],\"fine\":[{}],\"first\":{},\"first_fine\":{}}}",
            tr(&hitch),
            tr(&c144),
            cells(&base, &changed, 0, 900),
            cells(&fine_a, &fine_b, 280, 420),
            cmp.first_mismatch.unwrap(),
            cmp1.first_mismatch.unwrap()
        );
        return;
    }

    println!("## The accumulator, frame by frame\n");
    for t in [&hitch, &c144] {
        println!("{} (tick = {} µs of simulated time):\n", t.name, t.tick_us);
        println!("| Frame | frame_us | wall_us | ticks owed | ticks so far | alpha |");
        println!("|---|---|---|---|---|---|");
        for (i, (f, w, o, tot, acc, unit)) in t.rows.iter().enumerate() {
            println!("| {} | {f} | {w} | {o} | {tot} | {acc}/{unit} |", i + 1);
        }
        println!();
    }
    println!("| Invariant: ticks so far = ⌊wall_us · rate_num / (tick_us · rate_den)⌋ and alpha = the remainder | Checked |");
    println!("|---|---|");
    println!("| random tick lengths, playback ratios and frame schedules | {cases} schedules, {frames_checked} frames, {bad} violations |");

    println!("\n## The same run under any frame schedule\n");
    println!("Reference world, 1 s ticks, checkpoint every 60 ticks, 1800 ticks; compared with the first row.\n");
    println!("| Frames | Frames drawn | Checkpoints | Identical to 30 fps | Log chain head |");
    println!("|---|---|---|---|---|");
    for (name, frames, rate) in &runs {
        let (t, n) = run(frames, *rate, 1800, 60, 0);
        let c = compare(base.checkpoints(), t.checkpoints());
        println!(
            "| {name} | {n} | {} | {} ({} common) | {}… |",
            t.checkpoints().len(),
            c.identical,
            c.common,
            hex8(&t.log_chain(b"tick-tape/demo").head())
        );
    }
    println!("\n| Negative control: 600 wall seconds at 60x, quick time (85.5 yd/min) | Position after 36,000 simulated seconds |");
    println!("|---|---|");
    println!(
        "| float position += speed · frame time, 30 fps | {f30:.12} yd (bits {:016x}) |",
        f30.to_bits()
    );
    println!(
        "| float position += speed · frame time, 144 fps | {f144:.12} yd (bits {:016x}) |",
        f144.to_bits()
    );
    println!(
        "| tick-tape reference world, position from ticks elapsed, any frames | {} milli-yards |",
        tick_world.world().units["u"].0
    );

    println!("\n## Rewind = nearest snapshot + replay of the input tape\n");
    println!("Straight run to tick 1800 at 30 fps, then rewind and run on to 1800 again.\n");
    println!("| Rewind to | Snapshot restored | Ticks replayed to land | Checkpoints after running on | Identical to straight run |");
    println!("|---|---|---|---|---|");
    for to in rewinds {
        let mut a = run(&cap_schedule(30), 60, 1800, 60, 0).0;
        a.rewind(to).unwrap();
        assert_eq!(a.tick(), to);
        // the snapshot the rewind restored: the last checkpoint it kept
        let snap = *a.checkpoints().keys().next_back().unwrap();
        let kept = a.checkpoints().len();
        a.run_to(1800);
        let c = compare(base.checkpoints(), a.checkpoints());
        println!(
            "| {to} | {snap} | {} | {} (kept {kept}) | {} |",
            to - snap,
            a.checkpoints().len(),
            c.identical
        );
    }

    println!("\n## Localising a difference\n");
    println!("The same script with one order changed: at tick 401 unit a turns back to 250 yd instead of 0.\n");
    println!("| Comparison | identical | common | first_mismatch | uncompared |");
    println!("|---|---|---|---|---|");
    for (name, c) in [
        ("checkpoint every 60 ticks", cmp),
        ("checkpoint every tick", cmp1),
        ("straight run vs the same run stopped at 600", cmp_short),
    ] {
        println!(
            "| {name} | {} | {} | {} | {} |",
            c.identical,
            c.common,
            c.first_mismatch.map_or("none".into(), |t| t.to_string()),
            c.uncompared
        );
    }

    println!("\n## The checkpoint log as a hash chain\n");
    println!(
        "{} checkpoints, anchored head {}…; one bit flipped in the hash at tick 600 (record {}).\n",
        rows.len(),
        hex8(&anchor.head),
        flip_at + 1
    );
    println!("| Verifier | Untouched log | Log with one flipped bit |");
    println!("|---|---|---|");
    println!(
        "| anchor only (recompute the chain) | {} | {} |",
        verify(&rows, false),
        verify(&tampered, false)
    );
    println!(
        "| anchor + replay (re-run the tape, accept a record only if its hash recurs) | {} | {} |",
        verify(&rows, true),
        verify(&tampered, true)
    );
    println!(
        "| compare with the replayed log | identical {} | first_mismatch {} |",
        compare(replayed.checkpoints(), base.checkpoints()).identical,
        compare(replayed.checkpoints(), &tmap)
            .first_mismatch
            .unwrap()
    );
}
