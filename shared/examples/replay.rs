//! Replays a recorded session through the real pointer pipeline and scores it.
//!
//!     cargo run --example replay
//!     cargo run --example replay -- --sweep
//!     cargo run --example replay -- path/to/other-capture.csv
//!
//! This is where the constants in `Settings::default` come from. Nothing here
//! reimplements the device's arithmetic: it drives `shared::Pointer`, the same type
//! the firmware drives, which is the entire reason that type does not live in the
//! firmware crate.
//!
//! The questions it exists to answer, none of which a bench can:
//!
//! 1. How much does the pointer wander while the wearer is holding still?
//! 2. How much head movement does a slow, careful pointer movement cost, compared to
//!    the movement a still head makes anyway? That ratio is what precision means
//!    here, and raising it is the entire job of the curve.
//! 3. What does crossing a screen cost, so the precision is not bought by making the
//!    thing exhausting to use?
//!
//! # Comparing two different curves needs care
//!
//! Two metrics that look obvious are wrong here, and both were wrong in the first
//! version of this file.
//!
//! Correlating commanded speed with stimulus velocity penalises a curve for being a
//! curve: a nonlinear response to a sinusoid is not a sinusoid, so the Pearson
//! correlation falls even when timing and direction are perfect. Rank correlation is
//! used instead, which any monotone curve leaves untouched, so what it measures is
//! timing and direction only.
//!
//! Raggedness in units per second is likewise not comparable between a fast curve
//! and a slow one, since the faster one has more units per second of everything. It
//! is reported relative to the mean speed of the same run.

use std::path::PathBuf;

use shared::capture::{corrected, default_path, Capture};
use shared::{HeadFrame, Pointer, Settings, Smoothing};

/// The pointer speed that counts as "placing it carefully".
const FINE_SPEED_UNITS_PER_S: f32 = 20.0;

/// The pointer speed that counts as "getting across the screen", chosen so that a
/// 1920 px monitor takes about two and a half seconds.
const TRAVEL_SPEED_UNITS_PER_S: f32 = 800.0;

/// A typical screen, for turning a top speed into a time anyone can picture.
const SCREEN_WIDTH_PX: f32 = 1920.0;

/// Lags searched when working out how far behind the stimulus the output is.
const MAX_LAG_SAMPLES: usize = 40;

/// Window for the fastest-sustained-speed measure. A single report over a single
/// tick measures the quantiser, not the pointer.
const SPEED_WINDOW_S: f32 = 0.2;

/// Above this the filter is wide open anyway, so raggedness measured over faster
/// movement says nothing about the filtering. Slow deliberate movement is where the
/// smoothing acts and where a ragged pointer is actually felt.
const SLOW_MAX_MDPS: f32 = 5000.0;

/// The head movement whose onset is timed, in mdps. A brisk turn: the case where
/// lag would be felt as sluggishness.
const ONSET_STEP_MDPS: f32 = 30000.0;

/// A comfortable head sweep, in degrees, well inside the neck's range rather than at
/// the end of it.
///
/// This is the constraint the curve has to answer to, and it took a second pass to
/// notice: a curve that is slow in the middle can only cover a screen if the wearer
/// turns their head *fast*, because they cannot turn it *far*. Neck range is the
/// scarce resource, not head speed.
const COMFORTABLE_SWEEP_DEG: f32 = 40.0;

struct Report {
    /// Pointer travel while the wearer holds still, in units per second. The
    /// headline stillness number: whatever this is, the wearer can see it.
    still_travel_per_s: f32,
    /// Share of ticks that report anything at all while holding still.
    still_busy_ticks: f32,
    /// Resting movement as the curve sees it, after filtering.
    still_rms: [f32; 2],
    /// Rank correlation with the stimulus velocity, at the lag that fits best.
    tracking: f32,
    lag_samples: usize,
    /// Mean tick-to-tick change in commanded speed, over the mean speed itself.
    roughness: f32,
    /// Fastest the pointer sustained over [`SPEED_WINDOW_S`], in units per second.
    top_speed_seen: f32,
    /// Head rate for a careful movement and for crossing a screen, and how far the
    /// careful one sits above the resting movement of the same channel.
    fine_rate_mdps: f32,
    travel_rate_mdps: f32,
    headroom: f32,
}

fn main() {
    let mut path: Option<PathBuf> = None;
    let mut sweep = false;

    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--sweep" => sweep = true,
            other => path = Some(PathBuf::from(other)),
        }
    }

    let path = path.unwrap_or_else(default_path);
    let capture = match Capture::load(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("could not read the capture: {e}");
            std::process::exit(1);
        }
    };

    let frame = HeadFrame::stored();
    let bias = capture.bias();

    describe(&capture, &bias);

    let configs: [(&str, Settings); 2] = [
        ("block C", Settings::unshaped()),
        ("proposed", Settings::default()),
    ];
    let reports: Vec<Report> = configs
        .iter()
        .map(|(_, s)| run(&capture, &frame, bias, *s))
        .collect();

    compare(&capture, &configs, &reports);
    curve_table(&configs);
    lag_table(&configs, capture.period_s);

    if sweep {
        grid(&capture, &frame, bias);
    } else {
        println!("\npass --sweep for the grid the defaults were picked from");
    }
}

fn describe(capture: &Capture, bias: &[f32; 3]) {
    println!(
        "capture: {} samples over {:.1} s of device time",
        capture.samples.len(),
        capture.span_seconds()
    );
    println!(
        "  measured sample period {:.2} ms ({:.0} Hz), {} sample(s) lost, {} long gap(s)",
        capture.period_s * 1000.0,
        1.0 / capture.period_s,
        capture.lost,
        capture.long_gaps
    );
    println!(
        "  gyro bias mdps {:+.0} {:+.0} {:+.0}",
        bias[0], bias[1], bias[2]
    );
    let g = capture.gravity();
    println!("  gravity mg {:+.0} {:+.0} {:+.0}", g[0], g[1], g[2]);
}

/// Drives the pipeline over the whole capture and measures what came out.
fn run(capture: &Capture, frame: &HeadFrame, bias: [f32; 3], settings: Settings) -> Report {
    let mut pointer = Pointer::new(settings);

    let mut still_units = 0.0f32;
    let mut still_seconds = 0.0f32;
    let mut still_ticks = 0.0f32;
    let mut still_busy = 0.0f32;
    let mut still_square = [0.0f32; 2];

    // Commanded speed against wanted stimulus velocity, per channel, over the phases
    // where a stimulus existed. The continuous speed is used rather than the emitted
    // integers because the integers are quantised by a whole unit, which buries a lag
    // of a few milliseconds.
    let mut series: [(Vec<f32>, Vec<f32>); 2] =
        [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
    let mut jerk_sum = 0.0f32;
    let mut speed_sum = 0.0f32;
    let mut previous_speed = [0.0f32; 2];
    let mut emitted: Vec<[f32; 2]> = Vec::with_capacity(capture.samples.len());

    let settled_from = capture.settled().first().map_or(u32::MAX, |s| s.index);

    for sample in &capture.samples {
        let (yaw, pitch) = frame.project(corrected(sample, bias));
        let moved = pointer.update(yaw, pitch, sample.dt);
        let (fy, fp) = pointer.filtered();

        let speed = [signed_speed(&settings, fy), signed_speed(&settings, fp)];
        emitted.push(moved.map_or([0.0, 0.0], |m| [m.dx as f32, m.dy as f32]));

        if sample.phase == "still" && sample.index >= settled_from {
            still_seconds += sample.dt;
            still_ticks += 1.0;
            still_square[0] += fy * fy;
            still_square[1] += fp * fp;
            if let Some(m) = moved {
                still_units += (m.dx.abs() + m.dy.abs()) as f32;
                still_busy += 1.0;
            }
        }

        if shared::capture::phase_seconds(&sample.phase).is_some() {
            let filtered = [fy, fp];
            for axis in 0..2 {
                series[axis].0.push(speed[axis]);
                series[axis].1.push(sample.wanted[axis]);

                if filtered[axis].abs() < SLOW_MAX_MDPS {
                    jerk_sum += (speed[axis] - previous_speed[axis]).abs();
                    speed_sum += speed[axis].abs();
                }
            }
        }
        previous_speed = speed;
    }

    let ticks = still_ticks.max(1.0);
    let still_rms = [
        (still_square[0] / ticks).sqrt(),
        (still_square[1] / ticks).sqrt(),
    ];

    let (tracking, lag_samples) = best_lag(&series);

    let fine_rate = settings
        .rate_for_speed(FINE_SPEED_UNITS_PER_S)
        .unwrap_or(0.0);
    let travel_rate = settings
        .rate_for_speed(TRAVEL_SPEED_UNITS_PER_S)
        .unwrap_or(0.0);
    let resting = still_rms[0].max(still_rms[1]).max(1.0);

    Report {
        still_travel_per_s: still_units / still_seconds.max(1e-3),
        still_busy_ticks: still_busy / ticks,
        still_rms,
        tracking,
        lag_samples,
        roughness: jerk_sum / speed_sum.max(1e-6),
        top_speed_seen: sustained_speed(&emitted, capture.period_s),
        fine_rate_mdps: fine_rate,
        travel_rate_mdps: travel_rate,
        headroom: fine_rate / resting,
    }
}

fn signed_speed(settings: &Settings, rate: f32) -> f32 {
    let speed = settings.speed_units_per_s(rate);
    if rate < 0.0 {
        -speed
    } else {
        speed
    }
}

/// Fastest the pointer actually sustained, over a window long enough that the
/// quantiser is not what is being measured.
fn sustained_speed(emitted: &[[f32; 2]], period_s: f32) -> f32 {
    let window = ((SPEED_WINDOW_S / period_s) as usize).max(2);
    if emitted.len() <= window {
        return 0.0;
    }

    let seconds = window as f32 * period_s;
    let mut best = 0.0f32;

    for axis in 0..2 {
        let mut sum: f32 = emitted[..window].iter().map(|e| e[axis].abs()).sum();
        best = best.max(sum / seconds);

        for i in window..emitted.len() {
            sum += emitted[i][axis].abs() - emitted[i - window][axis].abs();
            best = best.max(sum / seconds);
        }
    }

    best
}

/// Rank correlation with the stimulus at the lag that fits best, averaged over the
/// two channels.
///
/// Ranks rather than values, so the number says how well the output followed the
/// intended movement in time and direction without also grading the shape of the
/// curve. Any monotone curve leaves ranks alone.
fn best_lag(series: &[(Vec<f32>, Vec<f32>); 2]) -> (f32, usize) {
    let mut best = (f32::MIN, 0usize);

    for lag in 0..MAX_LAG_SAMPLES {
        let mut sum = 0.0;
        for (out, want) in series {
            if out.len() <= lag + 2 {
                continue;
            }
            sum += spearman(&out[lag..], &want[..want.len() - lag]);
        }
        let mean = sum / 2.0;
        if mean > best.0 {
            best = (mean, lag);
        }
    }

    best
}

fn spearman(a: &[f32], b: &[f32]) -> f32 {
    pearson(&ranks(a), &ranks(b))
}

/// Average ranks, so that the many exact zeros a dead zone produces do not get an
/// arbitrary order imposed on them.
fn ranks(v: &[f32]) -> Vec<f32> {
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(|&a, &b| v[a].total_cmp(&v[b]));

    let mut out = vec![0.0; v.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i + 1;
        while j < order.len() && v[order[j]] == v[order[i]] {
            j += 1;
        }
        let mean = (i + j - 1) as f32 / 2.0;
        for &k in &order[i..j] {
            out[k] = mean;
        }
        i = j;
    }
    out
}

fn pearson(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let (a, b) = (&a[..n], &b[..n]);
    let ma = a.iter().sum::<f32>() / n as f32;
    let mb = b.iter().sum::<f32>() / n as f32;

    let mut cov = 0.0;
    let mut va = 0.0;
    let mut vb = 0.0;
    for i in 0..n {
        let (da, db) = (a[i] - ma, b[i] - mb);
        cov += da * db;
        va += da * da;
        vb += db * db;
    }
    if va == 0.0 || vb == 0.0 {
        return 0.0;
    }
    cov / (va * vb).sqrt()
}

fn compare(capture: &Capture, configs: &[(&str, Settings); 2], reports: &[Report]) {
    println!("\nheld still, and moving, through the real pipeline");
    println!("  {:<44} {:>10} {:>10}", "", configs[0].0, configs[1].0);

    let row = |label: &str, values: [String; 2]| {
        println!("  {label:<44} {:>10} {:>10}", values[0], values[1]);
    };
    let pair = |f: &dyn Fn(&Report) -> String| [f(&reports[0]), f(&reports[1])];
    let setting = |f: &dyn Fn(&Settings) -> String| [f(&configs[0].1), f(&configs[1].1)];

    row(
        "dead zone, mdps",
        setting(&|s| format!("{:.0}", s.dead_zone_mdps)),
    );
    row(
        "resting rate the curve sees, mdps rms",
        pair(&|r| format!("{:.0}/{:.0}", r.still_rms[0], r.still_rms[1])),
    );
    row(
        "pointer travel while still, units/s",
        pair(&|r| format!("{:.2}", r.still_travel_per_s)),
    );
    row(
        "ticks reporting anything while still",
        pair(&|r| format!("{:.0}%", r.still_busy_ticks * 100.0)),
    );
    row(
        "head rate for a careful 20 units/s, deg/s",
        pair(&|r| format!("{:.2}", r.fine_rate_mdps / 1000.0)),
    );
    row(
        "that, over resting movement",
        pair(&|r| format!("{:.0}x", r.headroom)),
    );
    row(
        "head rate to cross a screen in 2.4 s, deg/s",
        pair(&|r| format!("{:.1}", r.travel_rate_mdps / 1000.0)),
    );
    row(
        "rank correlation with the stimulus",
        pair(&|r| format!("{:+.2}", r.tracking)),
    );
    row(
        &format!(
            "lag behind it, ms (one sample is {:.0})",
            capture.period_s * 1000.0
        ),
        pair(&|r| format!("{:.0}", r.lag_samples as f32 * capture.period_s * 1000.0)),
    );
    row(
        "roughness, relative to its own mean speed",
        pair(&|r| format!("{:.3}", r.roughness)),
    );
    row(
        "fastest sustained, units/s",
        pair(&|r| format!("{:.0}", r.top_speed_seen)),
    );
    row(
        "time to cross 1920 px at top speed, s",
        setting(&|s| format!("{:.2}", SCREEN_WIDTH_PX / s.top_speed_units_per_s)),
    );
}

fn curve_table(configs: &[(&str, Settings); 2]) {
    println!("\nhead rate to pointer speed, units per second");
    println!("  {:>8} {:>10} {:>10}", "deg/s", configs[0].0, configs[1].0);
    for deg in [0.5, 1.0, 2.0, 3.0, 5.0, 10.0, 20.0, 30.0, 45.0, 60.0, 80.0] {
        let mdps = deg * 1000.0;
        println!(
            "  {:>8.1} {:>10.0} {:>10.0}",
            deg,
            configs[0].1.speed_units_per_s(mdps),
            configs[1].1.speed_units_per_s(mdps)
        );
    }

    println!(
        "\nreach: screens covered by one {:.0} degree sweep, on a 1920 px monitor",
        COMFORTABLE_SWEEP_DEG
    );
    println!(
        "  {:>8} {:>10} {:>10}   the wearer can turn fast, but not far",
        "deg/s", configs[0].0, configs[1].0
    );
    for deg in [5.0, 10.0, 25.0, 40.0, 60.0] {
        println!(
            "  {:>8.1} {:>10.2} {:>10.2}",
            deg,
            reach(&configs[0].1, deg * 1000.0) / SCREEN_WIDTH_PX,
            reach(&configs[1].1, deg * 1000.0) / SCREEN_WIDTH_PX
        );
    }
}

/// Pointer units covered by one comfortable head sweep performed at a given rate.
///
/// A sweep of `A` degrees at rate `r` takes `A / r` seconds, so it covers
/// `speed(r) * A / r` units. With a straight line that is the same at any rate; with
/// a curve it is not, which is precisely the reach a curve gives up.
fn reach(settings: &Settings, rate_mdps: f32) -> f32 {
    if rate_mdps <= 0.0 {
        return 0.0;
    }
    COMFORTABLE_SWEEP_DEG * settings.speed_units_per_s(rate_mdps) / (rate_mdps / 1000.0)
}

/// What the filtering costs, computed rather than measured. The stimulus swings twice
/// in ten seconds, which cannot resolve tens of milliseconds; the filter's own time
/// constant can.
///
/// The second column per config is the one that matters. Lag in milliseconds is not
/// what a wearer perceives: what they see is how far the pointer is from where they
/// meant it to be, which is the lag multiplied by the speed it is travelling at. A
/// long time constant at a crawl costs almost no distance.
fn lag_table(configs: &[(&str, Settings); 2], period_s: f32) {
    println!("\nwhat the filtering costs");
    println!(
        "  {:>8} {:>10} {:>9} {:>10} {:>9}",
        "deg/s", "C tau ms", "C units", "prop tau", "prop units"
    );

    for deg in [1.0, 5.0, 15.0, 30.0, 60.0] {
        let mdps = deg * 1000.0;
        let cost = |s: &Settings| {
            let tau = s.smoothing.time_constant_ms(mdps);
            (tau, s.speed_units_per_s(mdps) * tau / 1000.0)
        };
        let (ctau, cunits) = cost(&configs[0].1);
        let (ptau, punits) = cost(&configs[1].1);
        println!("  {deg:>8.1} {ctau:>10.0} {cunits:>9.1} {ptau:>10.0} {punits:>9.1}");
    }

    println!(
        "\nonset: a step from rest to {:.0} deg/s",
        ONSET_STEP_MDPS / 1000.0
    );
    for (name, settings) in configs {
        let (t63, t90) = onset(settings.smoothing, period_s);
        println!("  {name:<10} 63% after {t63:>4.0} ms, 90% after {t90:>4.0} ms");
    }
}

/// How long the filter takes to catch up with a movement that starts from rest.
///
/// This is the number that decided how the adaptive cutoff reads its speed. Taking it
/// from the established value alone means that at the instant a movement begins the
/// filter still believes the head is still, and responds as slowly as it possibly
/// can; taking the faster of the established value and the incoming sample cuts the
/// figures below by more than half.
fn onset(smoothing: Smoothing, period_s: f32) -> (f32, f32) {
    let mut smoother = shared::pointer::Smoother::default();
    smoother.update(0.0, period_s, smoothing);

    let mut t63 = f32::NAN;

    for tick in 1..400 {
        let value = smoother.update(ONSET_STEP_MDPS, period_s, smoothing);
        let elapsed = tick as f32 * period_s * 1000.0;

        if t63.is_nan() && value >= 0.63 * ONSET_STEP_MDPS {
            t63 = elapsed;
        }
        if value >= 0.90 * ONSET_STEP_MDPS {
            return (t63, elapsed);
        }
    }

    (t63, f32::INFINITY)
}

/// The grids the defaults were chosen from. Printed rather than asserted on, because
/// the last step is a person wearing the thing.
///
/// Two of them, because the decisions separate cleanly. The dead zone and the cutoff
/// answer to what happens while holding still, which is measurable here and settled.
/// The shape answers to a trade between precision and reach, which is measurable but
/// not decidable: no number in this file says how much neck movement a person is
/// willing to spend.
fn grid(capture: &Capture, frame: &HeadFrame, bias: [f32; 3]) {
    let default = Settings::default();

    println!("\nsweep 1: the dead zone, against what a still head does anyway");
    println!(
        "  {:>5} {:>8} {:>6} {:>7}",
        "dead", "still/s", "busy%", "fine°/s"
    );

    for dead in [0.0, 100.0, 250.0, 500.0, 1000.0] {
        let settings = Settings {
            dead_zone_mdps: dead,
            ..default
        };
        let r = run(capture, frame, bias, settings);
        println!(
            "{} {:>5.0} {:>8.2} {:>6.0} {:>7.2}",
            mark(&settings, &default),
            dead,
            r.still_travel_per_s,
            r.still_busy_ticks * 100.0,
            r.fine_rate_mdps / 1000.0
        );
    }

    println!("\nsweep 2: the filter. raggedness against lag, both of which are felt");
    println!(
        "  {:>4} {:>5} {:>9} {:>6} {:>9} {:>8} {:>8}",
        "fc", "beta", "rest rms", "rough", "lag units", "onset63", "onset90"
    );

    for cutoff in [0.0, 0.8, 1.2, 2.0, 4.0] {
        for beta in [0.25, 0.5, 1.0] {
            let smoothing = filter(cutoff, beta);
            let settings = Settings {
                smoothing,
                ..default
            };
            let r = run(capture, frame, bias, settings);
            let (t63, t90) = onset(smoothing, capture.period_s);

            // Lag as the wearer sees it, at a moderate deliberate movement: the time
            // constant multiplied by the speed the pointer is doing at that rate.
            let moderate = 15000.0;
            let lag_units = settings.speed_units_per_s(moderate)
                * smoothing.time_constant_ms(moderate)
                / 1000.0;

            println!(
                "{} {:>4.1} {:>5.2} {:>9.0} {:>6.3} {:>9.1} {:>8.0} {:>8.0}",
                mark(&settings, &default),
                cutoff,
                beta,
                r.still_rms[1],
                r.roughness,
                lag_units,
                t63,
                t90
            );

            if matches!(smoothing, Smoothing::Off) {
                break;
            }
        }
    }

    println!("\nsweep 3: the shape. precision against reach, in screens per sweep");
    println!(
        "  {:>4} {:>5} {:>5} {:>7} {:>6} {:>7} {:>7} {:>7}",
        "exp", "lin", "top", "fine°/s", "head", "slow", "medium", "brisk"
    );

    for exponent in [1.0, 1.4, 1.8, 2.2] {
        for linear_share in [0.10, 0.15, 0.25] {
            for top in [2360.0, 3000.0] {
                let settings = Settings {
                    curve_exponent: exponent,
                    linear_share,
                    top_speed_units_per_s: top,
                    ..default
                };
                let r = run(capture, frame, bias, settings);
                println!(
                    "{} {:>4.1} {:>5.2} {:>5.0} {:>7.2} {:>6.0} {:>7.2} {:>7.2} {:>7.2}",
                    mark(&settings, &default),
                    exponent,
                    linear_share,
                    top,
                    r.fine_rate_mdps / 1000.0,
                    r.headroom,
                    reach(&settings, 10000.0) / SCREEN_WIDTH_PX,
                    reach(&settings, 25000.0) / SCREEN_WIDTH_PX,
                    reach(&settings, 50000.0) / SCREEN_WIDTH_PX
                );
            }
        }
    }
}

fn filter(cutoff_min_hz: f32, beta_hz_per_dps: f32) -> Smoothing {
    if cutoff_min_hz == 0.0 {
        Smoothing::Off
    } else {
        Smoothing::Adaptive {
            cutoff_min_hz,
            beta_hz_per_dps,
        }
    }
}

fn mark(settings: &Settings, default: &Settings) -> &'static str {
    if settings == default {
        "*"
    } else {
        " "
    }
}
