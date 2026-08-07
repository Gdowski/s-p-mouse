//! Replays the committed capture end to end.
//!
//! The unit tests cover what a recording cannot contain: saturation, a zero
//! calibration, the shape of the curve at its edges. These cover the opposite, which
//! is whether the pipeline does the right thing to three minutes of a real head, and
//! are the regression guard on the two claims block D rests on. A change that makes
//! the pointer wander while the wearer holds still, or that quietly wires the channels
//! together, fails here rather than on somebody's head.

use shared::capture::{corrected, default_path, Capture};
use shared::{HeadFrame, Pointer, Settings};

/// Emitted movement over one phase, and the travel it produced.
struct Replay {
    travel: [f32; 2],
    seconds: f32,
}

fn replay(capture: &Capture, settings: Settings, phase: &str) -> Replay {
    let frame = HeadFrame::stored();
    let bias = capture.bias();
    let mut pointer = Pointer::new(settings);

    // Fed the whole capture, not just the phase of interest, because the filter and
    // the remainder carry state and starting them mid-session would be a different
    // test from the one the device experiences.
    let settled_from = capture.settled().first().map_or(u32::MAX, |s| s.index);
    let mut out = Replay {
        travel: [0.0, 0.0],
        seconds: 0.0,
    };

    for sample in &capture.samples {
        let (yaw, pitch) = frame.project(corrected(sample, bias));
        let moved = pointer.update(yaw, pitch, sample.dt);

        let counts = sample.phase == phase && (phase != "still" || sample.index >= settled_from);
        if !counts {
            continue;
        }

        out.seconds += sample.dt;
        if let Some(m) = moved {
            out.travel[0] += m.dx.abs() as f32;
            out.travel[1] += m.dy.abs() as f32;
        }
    }

    out
}

fn load() -> Capture {
    Capture::load(&default_path()).expect("the committed capture should load")
}

#[test]
fn the_capture_is_intact_and_its_clock_is_believable() {
    let capture = load();

    assert!(
        capture.samples.len() > 2000,
        "capture is too short to mean much"
    );
    assert_eq!(capture.lost, 0, "the device dropped samples");
    assert_eq!(capture.long_gaps, 0);
    assert!(
        (0.008..0.015).contains(&capture.period_s),
        "measured period {} s is not a plausible loop time",
        capture.period_s
    );

    for name in ["still", "yaw", "pitch", "diagonal"] {
        assert!(!capture.phase(name).is_empty(), "no {name} phase");
    }
}

#[test]
fn a_head_holding_still_barely_moves_the_pointer() {
    let still = replay(&load(), Settings::default(), "still");
    let per_second = (still.travel[0] + still.travel[1]) / still.seconds;

    assert!(still.seconds > 5.0, "not enough settled stillness to judge");

    // Not zero. An earlier version of this test asserted exactly zero and passed, on a
    // capture whose settled stillness was 1.5 seconds long; with fifteen seconds of it
    // the pointer does creep by about one unit. Half a unit per second is the budget
    // because that is still a pixel every two seconds, which nobody sees, while leaving
    // room for a wearer less steady than this one.
    assert!(
        per_second < 0.5,
        "the pointer wandered {per_second:.2} units per second while the wearer held still"
    );
}

#[test]
fn the_dead_zone_is_what_stops_the_wandering() {
    // Guards the reason, not just the behaviour. On the first head mount the curve alone
    // was enough and the dead zone earned nothing; on a proper mount, with ten times as
    // much stillness recorded, removing it makes the pointer creep an order of magnitude
    // more. If that ever stops being true the dead zone can go, and ADR 11 should say so.
    let capture = load();
    let settings = Settings::default();

    let with = replay(&capture, settings, "still");
    let without = replay(
        &capture,
        Settings {
            dead_zone_mdps: 0.0,
            ..settings
        },
        "still",
    );

    let total = |r: &Replay| r.travel[0] + r.travel[1];
    assert!(
        total(&without) > 4.0 * total(&with).max(1.0),
        "without {:?}, with {:?}",
        without.travel,
        with.travel
    );
}

#[test]
fn each_phase_drives_its_own_channel() {
    let capture = load();
    let settings = Settings::default();

    let yaw = replay(&capture, settings, "yaw");
    let pitch = replay(&capture, settings, "pitch");

    assert!(
        yaw.travel[0] > 5.0 * yaw.travel[1],
        "turning left and right leaked into up and down: {:?}",
        yaw.travel
    );
    assert!(
        pitch.travel[1] > 5.0 * pitch.travel[0],
        "nodding leaked into left and right: {:?}",
        pitch.travel
    );
}

#[test]
fn deliberate_movement_arrives_in_full() {
    // The block C regression, on real data rather than a synthetic rate: the pointer
    // should cover a distance in the same ballpark as the curve asked for, which is
    // only true because the sub-unit remainder is carried between ticks.
    let capture = load();
    let settings = Settings::default();
    let frame = HeadFrame::stored();
    let bias = capture.bias();

    let mut pointer = Pointer::new(settings);
    let (mut emitted, mut wanted) = (0.0f32, 0.0f32);

    for sample in &capture.samples {
        let (yaw, pitch) = frame.project(corrected(sample, bias));
        let moved = pointer.update(yaw, pitch, sample.dt);
        let (filtered, _) = pointer.filtered();

        if sample.phase != "yaw" {
            continue;
        }
        wanted += settings.speed_units_per_s(filtered) * sample.dt;
        if let Some(m) = moved {
            emitted += m.dx.abs() as f32;
        }
    }

    assert!(
        wanted > 1000.0,
        "the yaw phase should ask for real distance"
    );
    assert!(
        emitted > 0.98 * wanted,
        "emitted {emitted} against {wanted} asked for"
    );
}

#[test]
fn a_careful_placement_sits_well_above_involuntary_movement() {
    // The measured headroom, which is the number ADR 11 is about.
    let capture = load();
    let frame = HeadFrame::stored();
    let bias = capture.bias();
    let settings = Settings::default();

    let mut pointer = Pointer::new(settings);
    let (mut square, mut count) = (0.0f32, 0.0f32);
    let settled_from = capture.settled().first().map_or(u32::MAX, |s| s.index);

    for sample in &capture.samples {
        let (yaw, pitch) = frame.project(corrected(sample, bias));
        pointer.update(yaw, pitch, sample.dt);
        let (_, filtered_pitch) = pointer.filtered();

        if sample.phase == "still" && sample.index >= settled_from {
            square += filtered_pitch * filtered_pitch;
            count += 1.0;
        }
    }

    let resting = (square / count).sqrt();
    let fine = settings
        .rate_for_speed(20.0)
        .expect("20 units/s is in range");

    assert!(
        fine > 8.0 * resting,
        "careful placement at {fine} mdps is too close to resting movement at {resting} mdps"
    );
}
