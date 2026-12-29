//! The Gettysburg reference vectors: ticks per frame and alpha under four
//! frame schedules, and the reference world's march positions and events.
mod common;
#[path = "common/world.rs"]
mod world;
use tick_tape::{Pacer, Tape};
use world::{Input, RefWorld};

fn nums(s: &str) -> Vec<u64> {
    s.split_whitespace().map(|x| x.parse().unwrap()).collect()
}

#[test]
fn pacer_matches_reference_frames() {
    let mut n = 0;
    for line in include_str!("vectors/clock-ref.txt")
        .lines()
        .filter(|l| l.starts_with("frame "))
    {
        let parts: Vec<&str> = line.split('|').collect();
        let head: Vec<&str> = parts[0].split_whitespace().collect();
        let (rate, den): (u64, u128) = (head[2].parse().unwrap(), head[3].parse().unwrap());
        let (frames, ticks, alpha) = (nums(parts[1]), nums(parts[2]), nums(parts[3]));
        let mut p = Pacer::new(1_000_000, rate, 1).unwrap();
        for i in 0..frames.len() {
            assert_eq!(p.advance(frames[i]), ticks[i], "{} frame {i}", head[1]);
            assert_eq!(p.alpha(), (alpha[i] as u128, den), "{} frame {i}", head[1]);
        }
        n += 1;
    }
    assert_eq!(n, 4);
}

#[test]
fn reference_world_matches_marches() {
    let mut n = 0;
    for line in include_str!("vectors/clock-ref.txt")
        .lines()
        .filter(|l| l.starts_with("march "))
    {
        let parts: Vec<&str> = line.split('|').collect();
        let head: Vec<&str> = parts[0].split_whitespace().collect();
        let double = head[1] == "double";
        let to_mm = head[2].parse::<i64>().unwrap() * 1000;
        let mut tape = Tape::new(RefWorld::default(), 60).unwrap();
        tape.schedule(
            0,
            Input::Enter {
                seq: 0,
                unit: "u".into(),
                at_mm: 0,
            },
        )
        .unwrap();
        tape.schedule(
            1,
            Input::Move {
                seq: 1,
                unit: "u".into(),
                to_mm,
                double,
            },
        )
        .unwrap();
        for kv in parts[1].split_whitespace() {
            let (t, pos) = kv.split_once('=').unwrap();
            let t: u64 = t.parse().unwrap();
            // the reference reads the position after stepping tick t
            tape.run_to(t + 1);
            assert_eq!(
                tape.world().units["u"].0,
                pos.parse::<i64>().unwrap(),
                "{line} at {t}"
            );
        }
        let ev: Vec<String> = tape
            .world()
            .events
            .iter()
            .map(|(t, u, k, p)| format!("{t} {u} {k} {p}"))
            .collect();
        let want: Vec<String> = parts[2].split(';').map(|s| s.trim().to_string()).collect();
        assert_eq!(ev, want, "{line}");
        n += 1;
    }
    assert_eq!(n, 3);
    // 1,000 yd at quick time takes 702 s (11.70 min), inside 11.7 min ± 5%
}
