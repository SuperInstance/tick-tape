//! Frame caps, hitches, playback rates and rewinds never change state; a
//! frame-time integrator (the negative control) does; scheduling refuses
//! the past; compare and the log chain agree.
mod common;
#[path = "common/world.rs"]
mod world;
use tick_tape::{cap_schedule, compare, Pacer, Tape, TapeError};
use world::{FloatWorld, Input, RefWorld};

fn script() -> Vec<(u64, Input)> {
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
                to_mm: 0,
                double: false,
            },
        ),
    ]
}

fn run(frames: &[u64], rate: u64, until: u64) -> Tape<RefWorld> {
    let mut tape = Tape::new(RefWorld::default(), 60).unwrap();
    for (t, i) in script() {
        tape.schedule(t, i).unwrap();
    }
    let mut p = Pacer::new(1_000_000, rate, 1).unwrap();
    let mut i = 0;
    while tape.tick() < until {
        tape.run(p.advance(frames[i % frames.len()])).unwrap();
        i += 1;
    }
    tape
}

#[test]
fn caps_hitches_and_rates_give_identical_checkpoints() {
    let a = run(&cap_schedule(30), 60, 1800);
    let b = run(&cap_schedule(144), 60, 1800);
    let c = run(&[16_667, 500_000, 7_000, 1_600_000, 16_666], 60, 1800);
    let d = run(&cap_schedule(60), 120, 1800);
    for other in [&b, &c, &d] {
        let cmp = compare(a.checkpoints(), other.checkpoints());
        assert!(cmp.identical && cmp.common >= 30, "{cmp:?}");
    }
    assert_eq!(a.log_chain(b"tt").head(), {
        let mut b2 = run(&cap_schedule(144), 60, 1800);
        b2.rewind(1800).unwrap();
        b2.log_chain(b"tt").head()
    });
}

#[test]
fn a_long_frame_drops_no_tick() {
    let mut p = Pacer::new(1_000_000, 1, 1).unwrap();
    assert_eq!(p.advance(10_500_000), 10);
    assert_eq!(p.alpha(), (500_000, 1_000_000));
    assert_eq!(p.behind(7), 3);
}

#[test]
fn rewind_lands_on_identical_state() {
    common::check(61, 40, |r| {
        let mut a = run(&cap_schedule(1 + r.below(200)), 60, 1500);
        let straight = a.checkpoints().clone();
        let end = a.tick();
        let to = r.below(end + 1);
        a.rewind(to).unwrap();
        assert_eq!(a.tick(), to);
        a.run_to(end);
        assert!(compare(&straight, a.checkpoints()).identical);
    });
    let mut a = run(&cap_schedule(30), 60, 100);
    assert_eq!(a.rewind(a.tick() + 1), Err(TapeError::Forward));
}

#[test]
fn prop_any_frame_schedule_gives_the_same_run() {
    let base = run(&cap_schedule(60), 60, 1200);
    common::check(62, 60, |r| {
        let frames: Vec<u64> = (0..1 + r.below(30))
            .map(|_| 1 + r.below(2_000_000))
            .collect();
        let t = run(&frames, 1 + r.below(240), 1200);
        let cmp = compare(base.checkpoints(), t.checkpoints());
        assert!(cmp.identical, "{cmp:?}");
    });
}

#[test]
fn negative_control_float_integration_drifts() {
    let drive = |fps: u64| {
        let mut w = FloatWorld::default();
        let frames = cap_schedule(fps);
        for i in 0..fps * 600 {
            w.frame(frames[(i % fps) as usize]);
        }
        w.pos
    };
    assert_ne!(
        drive(30).to_bits(),
        drive(144).to_bits(),
        "the test would not bite"
    );
}

#[test]
fn schedule_refuses_the_past_and_compare_reports() {
    let mut a = run(&cap_schedule(30), 60, 100);
    let now = a.tick();
    assert_eq!(
        a.schedule(
            now - 1,
            Input::Halt {
                seq: 9,
                unit: "a".into()
            }
        ),
        Err(TapeError::Past { tick: now - 1, now })
    );
    let b = run(&cap_schedule(30), 60, 100);
    let mut changed = Tape::new(RefWorld::default(), 60).unwrap();
    for (t, i) in script().into_iter().take(3) {
        changed.schedule(t, i).unwrap();
    }
    changed.run_to(100);
    let cmp = compare(b.checkpoints(), changed.checkpoints());
    assert!(!cmp.identical);
    // tick 0 is checkpointed before any step; b moves from tick 7 in one run only
    assert_eq!(cmp.first_mismatch, Some(60));
    assert!(compare(&Default::default(), b.checkpoints()).common == 0);
    assert!(Pacer::new(0, 1, 1).is_err() && Tape::new(RefWorld::default(), 0).is_err());
}
