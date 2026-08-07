//! Loading a session recorded by `firmware/tools/capture.py`.
//!
//! Host side only, which is why it sits behind the `std` feature. It belongs in
//! this crate rather than in the tool that uses it because the tests need it too,
//! and because the stimulus definition below has to match the one the capture
//! script drew on the screen. Two copies of that would eventually disagree, and the
//! disagreement would look like a sensor problem.
//!
//! # The capture has two clocks and only one of them is a clock
//!
//! The `t` column is when the host received a line, and RTT delivers lines in
//! bursts: in `mount-b.csv` the median gap between arrivals is under a thousandth of a
//! millisecond and the 99th percentile is 122 ms, for samples the device produced at
//! a steady rate. Feeding those gaps to anything time-based produces nonsense, and
//! the nonsense looks like the head jerking.
//!
//! The `index` column is the device's own counter, incremented once per sample, so
//! it says exactly which samples exist and which are missing. What it does not say
//! is how long a sample took, so the period is recovered from the total span
//! divided by the number of samples in it. That works because the device's loop
//! period is fixed, and it is the reason [`Capture::period_s`] is measured rather than
//! assumed: `mount-a.csv` came out at 11.6 ms per sample against a nominal 10, because
//! that firmware waited out the period after logging instead of on a ticker.
//! `mount-b.csv`, after the fix, came out at 9.98.
//!
//! One consequence is worth knowing about when reading correlations. Phase labels
//! and target positions are attached by the host when a line arrives, so they carry
//! the host's lag with them. That puts a ceiling on how well any algorithm can
//! appear to track the stimulus, and it is a property of the recording rather than
//! of the algorithm.

use std::fs;
use std::path::Path;

use crate::{ACCEL_MG_PER_COUNT, GYRO_MDPS_PER_COUNT};

/// Must match `tools/capture.py`.
pub const CYCLES_PER_PHASE: f32 = 2.0;

/// The first part of the still phase is someone settling into position, not
/// stillness. Measured over the whole phase it is worth several degrees per second.
pub const SETTLE_FRACTION: f32 = 0.5;

/// Used only when a capture is too short to measure its own period.
pub const NOMINAL_PERIOD_S: f32 = 0.01;

/// A run of missing samples longer than this is not credited in full. One surviving
/// sample should not be asked to account for half a second of head movement.
pub const MAX_GAP_PERIODS: u32 = 5;

/// Duration of each guided phase, from `tools/capture.py`.
pub fn phase_seconds(name: &str) -> Option<f32> {
    match name {
        "yaw" | "pitch" => Some(10.0),
        "diagonal" => Some(8.0),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Sample {
    /// The device's sample counter.
    pub index: u32,
    /// When the host received the line, in seconds since the capture started. Not a
    /// sample time: see the module docs.
    pub arrived: f32,
    /// Sample time on the device's own clock, reconstructed from `index`.
    pub t: f32,
    /// Seconds since the previous sample.
    pub dt: f32,
    /// Raw gyro, converted to millidegrees per second. Bias is still in it.
    pub gyro_mdps: [f32; 3],
    pub accel_mg: [f32; 3],
    /// Die temperature, when the capture has it. Older ones do not.
    pub temp_c: Option<f32>,
    pub phase: String,
    /// Where the target was, normalised to plus or minus one per axis.
    pub target: [f32; 2],
    /// How fast the target was moving, in field widths per second.
    ///
    /// From the analytic stimulus rather than by differentiating `target`, because
    /// the target only moves once per rendered frame while samples arrive faster, so
    /// a numerical derivative is mostly zeroes and steps.
    pub wanted: [f32; 2],
}

#[derive(Debug, Clone)]
pub struct Capture {
    pub samples: Vec<Sample>,
    /// Sample period, measured from the capture rather than assumed.
    pub period_s: f32,
    /// Samples the device produced that never reached the file.
    pub lost: u32,
    /// Missing runs longer than [`MAX_GAP_PERIODS`], which are not credited in full.
    pub long_gaps: u32,
}

impl Capture {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut lines = text.lines();

        let header = lines.next().ok_or("empty capture")?;
        let columns: Vec<&str> = header.split(',').map(str::trim).collect();
        let column = |name: &str| {
            columns
                .iter()
                .position(|c| *c == name)
                .ok_or_else(|| format!("capture has no {name} column"))
        };

        let (at, idx) = (column("t")?, column("index")?);
        let (gx, gy, gz) = (column("gx")?, column("gy")?, column("gz")?);
        let (ax, ay, az) = (column("ax")?, column("ay")?, column("az")?);
        let (phase, tx, ty) = (column("phase")?, column("target_x")?, column("target_y")?);

        // Optional, because the captures taken before block D have no temperature in
        // them, and they are still the reference for everything block C measured.
        let temp = columns.iter().position(|c| *c == "temp_centi_c");

        let mut samples: Vec<Sample> = Vec::new();

        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split(',').collect();
            if f.len() < columns.len() {
                return Err(format!("short row: {line}"));
            }

            let number = |i: usize| -> Result<f32, String> {
                f[i].trim()
                    .parse::<f32>()
                    .map_err(|e| format!("{}: {e}", f[i]))
            };

            samples.push(Sample {
                index: f[idx]
                    .trim()
                    .parse::<u32>()
                    .map_err(|e| format!("{}: {e}", f[idx]))?,
                arrived: number(at)?,
                t: 0.0,
                dt: 0.0,
                gyro_mdps: [
                    number(gx)? * GYRO_MDPS_PER_COUNT,
                    number(gy)? * GYRO_MDPS_PER_COUNT,
                    number(gz)? * GYRO_MDPS_PER_COUNT,
                ],
                accel_mg: [
                    number(ax)? * ACCEL_MG_PER_COUNT,
                    number(ay)? * ACCEL_MG_PER_COUNT,
                    number(az)? * ACCEL_MG_PER_COUNT,
                ],
                temp_c: match temp {
                    Some(i) => Some(number(i)? / 100.0),
                    None => None,
                },
                phase: f[phase].trim().to_string(),
                target: [number(tx)?, number(ty)?],
                wanted: [0.0, 0.0],
            });
        }

        if samples.is_empty() {
            return Err("capture has no samples".into());
        }

        let mut capture = Self {
            samples,
            period_s: NOMINAL_PERIOD_S,
            lost: 0,
            long_gaps: 0,
        };
        capture.rebuild_clock();
        capture.fill_stimulus();
        Ok(capture)
    }

    /// Puts every sample on the device's own uniform grid.
    fn rebuild_clock(&mut self) {
        let first = &self.samples[0];
        let last = self.samples.last().expect("checked non-empty");
        let ticks = last.index.saturating_sub(first.index);

        if ticks > 0 {
            self.period_s = (last.arrived - first.arrived) / ticks as f32;
        }

        let (origin, period) = (first.index, self.period_s);
        let mut previous: Option<u32> = None;

        for sample in &mut self.samples {
            sample.t = (sample.index - origin) as f32 * period;

            let step = previous.map_or(1, |p| sample.index.saturating_sub(p));
            previous = Some(sample.index);

            self.lost += step.saturating_sub(1);
            if step > MAX_GAP_PERIODS {
                self.long_gaps += 1;
            }
            sample.dt = step.min(MAX_GAP_PERIODS) as f32 * period;
        }
    }

    /// Works out how fast the target was moving at each sample.
    fn fill_stimulus(&mut self) {
        let mut phase_start = 0.0;
        let mut current = String::new();

        for sample in &mut self.samples {
            if sample.phase != current {
                current = sample.phase.clone();
                phase_start = sample.t;
            }

            let Some(duration) = phase_seconds(&current) else {
                continue;
            };

            let w = core::f32::consts::TAU * CYCLES_PER_PHASE / duration;
            let elapsed = sample.t - phase_start;
            let swing = libm::cosf(w * elapsed) * w;

            sample.wanted = match current.as_str() {
                "yaw" => [swing, 0.0],
                "pitch" => [0.0, swing],
                // Quarter-cycle apart, so the two axes are not simply
                // proportional. A pure diagonal would be indistinguishable from a
                // single tilted axis, which is the thing the recording exposes.
                _ => [
                    swing,
                    libm::cosf(w * elapsed + core::f32::consts::FRAC_PI_2) * w,
                ],
            };
        }
    }

    pub fn phase(&self, name: &str) -> Vec<&Sample> {
        self.samples.iter().filter(|s| s.phase == name).collect()
    }

    /// The part of a stillness phase after the wearer has settled into position.
    pub fn settled_in(&self, name: &str) -> Vec<&Sample> {
        let phase = self.phase(name);
        let skip = (phase.len() as f32 * SETTLE_FRACTION) as usize;
        phase.into_iter().skip(skip).collect()
    }

    /// The part of the opening still phase after the wearer has settled.
    pub fn settled(&self) -> Vec<&Sample> {
        self.settled_in("still")
    }

    /// Every stillness phase the capture contains, in order.
    ///
    /// More than one is the point: a protocol that sits still at both ends of a session
    /// measures what the bias did in between, which is the question a single startup
    /// calibration cannot ask.
    pub fn stillness_phases(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for sample in &self.samples {
            let still = sample.phase == "still" || sample.phase.starts_with("still-");
            if still && !names.contains(&sample.phase) {
                names.push(sample.phase.clone());
            }
        }
        names
    }

    /// Gyro bias, from the settled part of the opening still phase.
    ///
    /// Derived here rather than stored, so replaying a capture exercises the same
    /// thing the firmware does at every boot.
    pub fn bias(&self) -> [f32; 3] {
        self.bias_in("still")
    }

    pub fn bias_in(&self, name: &str) -> [f32; 3] {
        Self::mean(&self.settled_in(name), |s| s.gyro_mdps)
    }

    /// Gravity, in milli-g, which says how the board was mounted.
    pub fn gravity(&self) -> [f32; 3] {
        Self::mean(&self.settled(), |s| s.accel_mg)
    }

    /// Mean die temperature over a phase, when the capture records it.
    pub fn temperature_in(&self, name: &str) -> Option<f32> {
        let phase = self.settled_in(name);
        let readings: Vec<f32> = phase.iter().filter_map(|s| s.temp_c).collect();
        if readings.is_empty() {
            return None;
        }
        Some(readings.iter().sum::<f32>() / readings.len() as f32)
    }

    fn mean(samples: &[&Sample], pick: impl Fn(&Sample) -> [f32; 3]) -> [f32; 3] {
        if samples.is_empty() {
            return [0.0; 3];
        }
        let n = samples.len() as f32;
        let mut sum = [0.0f32; 3];
        for s in samples {
            let v = pick(s);
            for axis in 0..3 {
                sum[axis] += v[axis];
            }
        }
        [sum[0] / n, sum[1] / n, sum[2] / n]
    }

    /// Length of the capture on the device's clock.
    pub fn span_seconds(&self) -> f32 {
        match (self.samples.first(), self.samples.last()) {
            (Some(a), Some(b)) => b.t - a.t,
            _ => 0.0,
        }
    }
}

/// Bias-corrected gyro for one sample.
pub fn corrected(sample: &Sample, bias: [f32; 3]) -> [f32; 3] {
    [
        sample.gyro_mdps[0] - bias[0],
        sample.gyro_mdps[1] - bias[1],
        sample.gyro_mdps[2] - bias[2],
    ]
}

/// The capture the constants in [`crate::Settings::default`] were derived from.
///
/// `mount-b.csv`, on the proper head mount, at a true 100 Hz, with temperature, thirty
/// seconds of stillness at each end and the slow and point-and-hold phases. `mount-a.csv`
/// stays in the repository because block C's numbers are quoted against it, but it was
/// recorded through a taped-on board and its still phase is 1.5 usable seconds.
pub fn default_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../firmware/captures/mount-b.csv")
}
