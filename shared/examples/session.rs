//! Reports what a recorded session *contains*, rather than what the pipeline does to it.
//!
//!     cargo run --example session -- ../firmware/captures/mount-b.csv
//!
//! `replay` answers "how does the pointer behave"; this answers "what did the head and
//! the sensor actually do", which is the question the next three decisions in block D
//! turn on. Written before the recording exists, deliberately: a protocol whose output
//! nobody has worked out how to read is a protocol that gets run twice.
//!
//! Three sections, one per open question.
//!
//! **Drift.** What the gyro bias did over the session, next to the die temperature. A
//! startup calibration takes one snapshot of a quantity that moves, and nothing so far
//! says how fast it moves or whether temperature predicts it.
//!
//! **Creep.** How slowly, and for how long, a person can keep a rotation going. This is
//! the whole difficulty of tracking bias continuously: to a gyroscope, a slow sustained
//! turn and a drifting bias are the same signal, and for yaw the accelerometer cannot
//! break the tie, because turning your head is rotation about gravity and leaves the
//! gravity vector where it was. What does break the tie is that a neck runs out of
//! travel and a bias does not, so the longest creep in this section is the time constant
//! any bias tracker has to stay slower than.
//!
//! **Holds.** What happens after a movement stops. Settling is what a wearer feels as
//! steadiness, and the sinusoid phases never stop moving, so nothing measured so far
//! contains a single settle.

use std::path::PathBuf;

use shared::capture::{corrected, default_path, Capture, Sample};
use shared::{HeadFrame, Pointer, Settings};

/// Rate below which a channel counts as not moving, for the settle and creep measures.
/// The dead zone, which is the device's own answer to the same question.
fn quiet_mdps() -> f32 {
    Settings::default().dead_zone_mdps
}

/// Window length for slicing a long stillness into bias-against-temperature points.
const THERMAL_WINDOW_S: f32 = 30.0;

/// Skipped at the start of a bench run, to leave out the turn-on transient.
const WARMUP_SKIP_S: f32 = 5.0;

/// A run of consecutive samples whose projected rate stayed above the dead zone,
/// without changing sign.
struct Run {
    seconds: f32,
    mean_mdps: f32,
    degrees: f32,
}

/// Movement about a phase's own mean, on the worst of the three sensor axes.
///
/// About the mean rather than about zero, because the mean *is* the bias, and what this
/// is asking is how much the reading moves rather than where it sits.
fn rms_about(samples: &[&Sample], mean: [f32; 3]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let n = samples.len() as f32;
    let mut square = [0.0f32; 3];
    for sample in samples {
        for axis in 0..3 {
            let deviation = sample.gyro_mdps[axis] - mean[axis];
            square[axis] += deviation * deviation;
        }
    }
    square
        .iter()
        .fold(0.0f32, |worst, s| worst.max((s / n).sqrt()))
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(default_path);

    let capture = match Capture::load(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("could not read the capture: {e}");
            std::process::exit(1);
        }
    };

    println!(
        "{}: {} samples, {:.1} s of device time at {:.2} ms per sample",
        path.display(),
        capture.samples.len(),
        capture.span_seconds(),
        capture.period_s * 1000.0
    );
    if capture.lost > 0 {
        println!(
            "  {} sample(s) lost, {} long gap(s)",
            capture.lost, capture.long_gaps
        );
    }

    let mut phases: Vec<(&str, usize)> = Vec::new();
    for sample in &capture.samples {
        match phases.last_mut() {
            Some((name, count)) if *name == sample.phase => *count += 1,
            _ => phases.push((&sample.phase, 1)),
        }
    }
    println!("  phases:");
    for (name, count) in &phases {
        println!("    {name:<12} {:5.1} s", *count as f32 * capture.period_s);
    }

    let frame = HeadFrame::stored();
    drift(&capture);
    creep(&capture, &frame);
    holds(&capture, &frame);
}

/// What the bias did over the session, and whether temperature came with it.
fn drift(capture: &Capture) {
    let stillness = capture.stillness_phases();

    println!("\ndrift: gyro bias per stillness phase, mdps");
    println!(
        "  {:<12} {:>9} {:>9} {:>9} {:>8} {:>9}",
        "phase", "x", "y", "z", "temp C", "rest rms"
    );

    for name in &stillness {
        let bias = capture.bias_in(name);
        let settled = capture.settled_in(name);
        let rms = rms_about(&settled, bias);
        let temp = capture
            .temperature_in(name)
            .map_or("  n/a".to_string(), |t| format!("{t:5.1}"));

        println!(
            "  {name:<12} {:>9.0} {:>9.0} {:>9.0} {temp:>8} {:>9.0}",
            bias[0], bias[1], bias[2], rms
        );
    }

    if stillness.len() < 2 {
        if let Some(name) = stillness.first() {
            thermal(capture, name);
        }
        return;
    }

    let (first, last) = (&stillness[0], &stillness[stillness.len() - 1]);
    let (a, b) = (capture.bias_in(first), capture.bias_in(last));
    let moved = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let elapsed = capture.span_seconds().max(1.0);

    println!(
        "\n  bias moved {:+.0} {:+.0} {:+.0} mdps over {:.0} s, so {:.0} mdps per minute\n  \
         on the worst axis",
        moved[0],
        moved[1],
        moved[2],
        elapsed,
        moved.iter().fold(0.0f32, |m, v| m.max(v.abs())) * 60.0 / elapsed
    );

    match (capture.temperature_in(first), capture.temperature_in(last)) {
        (Some(t0), Some(t1)) if (t1 - t0).abs() > 0.2 => {
            let per_degree = moved.map(|m| m / (t1 - t0));
            println!(
                "  temperature moved {:+.1} C, so {:+.0} {:+.0} {:+.0} mdps per degree",
                t1 - t0,
                per_degree[0],
                per_degree[1],
                per_degree[2]
            );
            println!("  two points is a slope and not a fit, but it says whether to bother");
            println!("\n  careful: with a wearer in the loop this is not the sensor's bias alone.");
            println!("  A person sitting still drifts their posture, and a slow postural drift");
            println!("  has a non-zero mean, which lands in the same number. The bench protocol");
            println!("  removes the wearer and is the only clean measure of the part itself.");
        }
        (Some(t0), Some(t1)) => {
            println!(
                "  temperature barely moved ({t0:.1} to {t1:.1} C), so any drift here is \
                 not thermal"
            );
        }
        _ => println!("  no temperature in this capture, so the cause is not separable"),
    }
}

/// Bias against temperature, from a single long stillness.
///
/// The `bench` protocol exists for this: no wearer, no prompts, a board that starts cold
/// and warms itself up. Slicing one long stillness into windows turns a single reading
/// into a scatter of bias against temperature, and a slope through that scatter is what
/// says whether a startup calibration can be corrected forward rather than repeated.
fn thermal(capture: &Capture, name: &str) {
    let samples = capture.phase(name);
    let span = samples.len() as f32 * capture.period_s;

    if span < 4.0 * THERMAL_WINDOW_S {
        println!("  one stillness phase and too short to slice, so this says nothing about");
        println!("  drift. The steady protocol sits still at both ends, and bench runs long.");
        return;
    }

    // The first seconds are the part warming up fastest and are worth keeping, but not
    // the turn-on transient itself.
    let skip = (WARMUP_SKIP_S / capture.period_s) as usize;
    let per_window = (THERMAL_WINDOW_S / capture.period_s) as usize;

    let mut points: Vec<(f32, [f32; 3])> = Vec::new();
    for window in samples[skip.min(samples.len())..].chunks(per_window) {
        if window.len() < per_window / 2 {
            continue;
        }
        let n = window.len() as f32;
        let mut sum = [0.0f32; 3];
        let mut temp = 0.0f32;
        let mut temps = 0.0f32;
        for sample in window {
            for (axis, total) in sum.iter_mut().enumerate() {
                *total += sample.gyro_mdps[axis];
            }
            if let Some(t) = sample.temp_c {
                temp += t;
                temps += 1.0;
            }
        }
        if temps == 0.0 {
            println!("  no temperature in this capture, so the cause is not separable");
            return;
        }
        points.push((temp / temps, [sum[0] / n, sum[1] / n, sum[2] / n]));
    }

    if points.len() < 4 {
        println!("  too few windows to fit anything");
        return;
    }

    let first = points.first().expect("checked non-empty");
    let last = points.last().expect("checked non-empty");

    println!(
        "\n  sliced into {} windows of {:.0} s over {:.0} s",
        points.len(),
        THERMAL_WINDOW_S,
        span
    );
    println!(
        "  temperature {:.1} to {:.1} C, bias {:+.0} {:+.0} {:+.0} to {:+.0} {:+.0} {:+.0} mdps",
        first.0, last.0, first.1[0], first.1[1], first.1[2], last.1[0], last.1[1], last.1[2]
    );

    // Least squares of bias against temperature, per axis. The residual is the part a
    // temperature model would not remove, and it is the number that decides whether such
    // a model is worth having at all.
    let n = points.len() as f32;
    let mean_t = points.iter().map(|p| p.0).sum::<f32>() / n;
    let var_t = points.iter().map(|p| (p.0 - mean_t).powi(2)).sum::<f32>();

    if var_t < 1e-6 {
        println!("  temperature never moved, so nothing can be attributed to it");
        return;
    }

    println!(
        "\n  {:<10} {:>12} {:>12} {:>12}",
        "", "slope", "spread", "left over"
    );
    for axis in 0..3 {
        let mean_b = points.iter().map(|p| p.1[axis]).sum::<f32>() / n;
        let cov: f32 = points
            .iter()
            .map(|p| (p.0 - mean_t) * (p.1[axis] - mean_b))
            .sum();
        let slope = cov / var_t;

        let total: f32 = points.iter().map(|p| (p.1[axis] - mean_b).powi(2)).sum();
        let residual: f32 = points
            .iter()
            .map(|p| (p.1[axis] - mean_b - slope * (p.0 - mean_t)).powi(2))
            .sum();

        println!(
            "  {:<10} {slope:>8.0} mdps/C {:>9.0} mdps {:>9.0} mdps",
            ["x", "y", "z"][axis],
            (total / n).sqrt(),
            (residual / n).sqrt()
        );
    }

    println!(
        "  spread is how far the bias moved over the run; left over is what survives\n           after temperature is subtracted. A small residual means the drift is thermal\n           and predictable, and that a startup reading can be carried forward."
    );

    // Raw slopes per sensor axis are not the decision. What matters is how much of the
    // drift lands on the two channels the wearer actually steers with, and how far the
    // temperature has to move before that reaches the dead zone. A large coefficient on
    // an axis the head frame barely uses costs nothing.
    let mut slope = [0.0f32; 3];
    for (axis, s) in slope.iter_mut().enumerate() {
        let mean_b = points.iter().map(|p| p.1[axis]).sum::<f32>() / n;
        *s = points
            .iter()
            .map(|p| (p.0 - mean_t) * (p.1[axis] - mean_b))
            .sum::<f32>()
            / var_t;
    }

    let (yaw, pitch) = HeadFrame::stored().project(slope);
    let dead = quiet_mdps();

    println!(
        "\n  through the head frame that is {:.0} mdps per degree on yaw and {:.0} on\n  \
         pitch, so the temperature has to move {:.0} C and {:.0} C respectively before\n  \
         the drift reaches the {dead:.0} mdps dead zone",
        yaw.abs(),
        pitch.abs(),
        dead / yaw.abs().max(1e-3),
        dead / pitch.abs().max(1e-3)
    );
}

/// The slowest sustained rotation the wearer could produce, and how long it lasted.
fn creep(capture: &Capture, frame: &HeadFrame) {
    if capture.phase("creep-yaw").is_empty() && capture.phase("creep-pitch").is_empty() {
        println!("\ncreep: no creep phases in this capture, so the bias tracker has nothing");
        println!("  to be tested against. Record with --protocol steady.");
        return;
    }

    println!("\ncreep: movement slow enough to be mistaken for a bias");
    println!(
        "  {:<12} {:>7} {:>8} {:>9} {:>9} {:>8}",
        "phase", "runs", "longest", "its rate", "its sweep", "slowest"
    );

    for name in ["creep-yaw", "creep-pitch"] {
        let samples = capture.phase(name);
        if samples.is_empty() {
            continue;
        }

        let axis = usize::from(name == "creep-pitch");
        let runs = sustained_runs(capture, frame, &samples, axis);
        if runs.is_empty() {
            println!("  {name:<12} nothing above the dead zone at all");
            continue;
        }

        let longest = runs
            .iter()
            .max_by(|a, b| a.seconds.total_cmp(&b.seconds))
            .expect("non-empty");
        let slowest = runs
            .iter()
            .filter(|r| r.seconds > 1.0)
            .min_by(|a, b| a.mean_mdps.abs().total_cmp(&b.mean_mdps.abs()))
            .map_or(f32::NAN, |r| r.mean_mdps.abs());

        println!(
            "  {name:<12} {:>7} {:>7.1}s {:>8.0} {:>8.0}° {:>7.0}",
            runs.len(),
            longest.seconds,
            longest.mean_mdps.abs(),
            longest.degrees.abs(),
            slowest
        );
    }

    println!(
        "\n  a bias tracker must be slower than the longest run above, or it will absorb\n  \
         a real movement. Rates are mdps, sweeps are degrees of neck actually used."
    );
}

/// Runs of consecutive, same-sign movement above the dead zone.
fn sustained_runs(
    capture: &Capture,
    frame: &HeadFrame,
    samples: &[&Sample],
    axis: usize,
) -> Vec<Run> {
    let bias = capture.bias();
    let quiet = quiet_mdps();

    let mut runs: Vec<Run> = Vec::new();
    let mut current: Option<(f32, f32, f32)> = None; // seconds, sum of rate, samples

    for sample in samples {
        let (yaw, pitch) = frame.project(corrected(sample, bias));
        let rate = if axis == 0 { yaw } else { pitch };

        let same_sign = current.is_some_and(|(_, sum, _)| sum * rate >= 0.0);

        if rate.abs() > quiet && (current.is_none() || same_sign) {
            let (seconds, sum, n) = current.unwrap_or((0.0, 0.0, 0.0));
            current = Some((seconds + sample.dt, sum + rate, n + 1.0));
            continue;
        }

        if let Some((seconds, sum, n)) = current.take() {
            let mean = sum / n.max(1.0);
            runs.push(Run {
                seconds,
                mean_mdps: mean,
                // Integrating the rate here is legitimate where it is not in the
                // firmware: this is one bounded run, offline, with the bias measured
                // from the same file.
                degrees: mean * seconds / 1000.0,
            });
        }

        if rate.abs() > quiet {
            current = Some((sample.dt, rate, 1.0));
        }
    }

    if let Some((seconds, sum, n)) = current {
        let mean = sum / n.max(1.0);
        runs.push(Run {
            seconds,
            mean_mdps: mean,
            degrees: mean * seconds / 1000.0,
        });
    }

    runs.retain(|r| r.seconds >= 0.2);
    runs
}

/// What happens after each movement stops.
///
/// Answered with the pipeline rather than with a threshold of my own. "Did the pointer
/// stay put" has no meaning apart from the code that decides what the pointer does, and
/// two earlier versions of this function got it wrong in the same way: they compared a
/// rate against the dead zone, once unfiltered and once as a magnitude across both
/// channels, where the device filters first and thresholds each channel on its own.
/// Driving `Pointer` removes the opportunity to be wrong a third time.
fn holds(capture: &Capture, frame: &HeadFrame) {
    let samples = capture.phase("hold");
    if samples.is_empty() {
        println!("\nholds: no hold phase in this capture, so nothing here contains a settle.");
        println!("  Record with --protocol steady.");
        return;
    }

    let bias = capture.bias();
    let settings = Settings::default();

    // Each jump of the mark starts a new attempt. The mark is what the capture script
    // drew, so the timing of every jump is known exactly rather than inferred from the
    // movement it provoked.
    let mut attempts: Vec<Vec<&Sample>> = Vec::new();
    let mut mark = [f32::NAN, f32::NAN];
    for sample in samples {
        if sample.target != mark {
            mark = sample.target;
            attempts.push(Vec::new());
        }
        attempts
            .last_mut()
            .expect("a mark was seen before any sample")
            .push(sample);
    }

    // One pointer across the whole phase, because the filter and the remainder carry
    // state between attempts exactly as they do on the device.
    let mut pointer = Pointer::new(settings);
    let mut reaching: Vec<f32> = Vec::new();
    let mut holding: Vec<f32> = Vec::new();

    for attempt in &attempts {
        let total: f32 = attempt.iter().map(|s| s.dt).sum();
        let mut elapsed = 0.0f32;
        let (mut first, mut second) = (0.0f32, 0.0f32);

        for sample in attempt {
            let (yaw, pitch) = frame.project(corrected(sample, bias));
            let moved = pointer.update(yaw, pitch, sample.dt);
            let units = moved.map_or(0.0, |m| m.dx.abs() as f32 + m.dy.abs() as f32);

            // Split at the midpoint of the window the mark was stationary for. No
            // threshold of mine decides when the wearer arrived: the first half is
            // reaching and the second half is holding, by construction. An earlier
            // version tried to detect arrival and reported nonsense, because the pointer
            // is already stopped at the instant the mark jumps.
            if elapsed < total / 2.0 {
                first += units;
            } else {
                second += units;
            }
            elapsed += sample.dt;
        }

        reaching.push(first);
        holding.push(second);
    }

    println!(
        "\nholds: {} attempts at pointing at a mark and holding it",
        attempts.len()
    );

    reaching.sort_by(f32::total_cmp);
    holding.sort_by(f32::total_cmp);

    let median = |v: &Vec<f32>| v[v.len() / 2];
    println!(
        "  pointer travel, units: {:.0} median reaching the mark, {:.0} median still\n           moving in the second half of the hold, {:.0} in the worst",
        median(&reaching),
        median(&holding),
        holding[holding.len() - 1]
    );
    println!(
        "  so holding costs {:.0}% of the movement that got there",
        100.0 * median(&holding) / median(&reaching).max(1.0)
    );
    println!("  that is a head trying to hold a target, which is the case that matters,");
    println!("  rather than one that was told to sit still and had nothing else to do");
}
