//! Mapping sensor axes onto the directions a person means.
//!
//! The gyroscope's axes are fixed to the board, but "left" and "up" are in the
//! frame of the wearer's head. Any tilt in how the board is mounted spreads one
//! head movement across all three sensor axes, and no two people will mount it
//! alike, so a fixed axis-per-direction mapping is wrong in principle rather than
//! merely imprecise.
//!
//! Instead, two unit vectors are learned from guided movement and the rate is
//! projected onto them.
//!
//! Both halves live here on purpose: the guided calibration that produces a frame,
//! and the stored frame that is used in a normal build. Only one of the two is
//! compiled in at a time, so each build leaves the other unused. Allowing that
//! here, rather than gating a dozen helpers individually, keeps the file readable
//! while still catching genuinely dead code in whichever half is active.

#![allow(dead_code)]

use defmt::{info, warn, Format};
use embassy_time::{Duration, Instant, Timer};

use crate::imu::{Error, Imu};

/// How long each directed movement is sampled for.
const MOVE_TIME: Duration = Duration::from_millis(2500);

/// Time given to return to centre, which is deliberately not sampled: the return
/// stroke points the opposite way and would cancel the movement it follows.
const RETURN_TIME: Duration = Duration::from_millis(1500);

/// Sampling period, matching the 104 Hz output data rate.
const SAMPLE_PERIOD: Duration = Duration::from_millis(10);

/// The mean rate over a movement phase has to reach this for the phase to count
/// as a movement at all, rather than as someone sitting still.
const MIN_MEAN_MDPS: f32 = 8_000.0;

/// Two learned movements should be close to perpendicular. Beyond this much
/// overlap the calibration is more likely to be a botched instruction than a
/// genuinely odd mounting.
const MAX_OVERLAP: f32 = 0.5;

/// Unit vectors in the sensor frame for the two directions the wearer means.
#[derive(Debug, Clone, Copy, Format)]
pub struct HeadFrame {
    /// Turning right is positive, which matches a cursor moving right.
    yaw: [f32; 3],
    /// Tilting down is positive, which matches HID where positive y is down.
    pitch: [f32; 3],
}

impl HeadFrame {
    /// The mapping measured from `captures/mount-a.csv`.
    ///
    /// Stored rather than re-derived at every boot because it is geometry: it
    /// describes where the board sits, and that does not drift. Gyro bias does
    /// drift, with temperature, but re-measuring it costs a second of sitting
    /// still, so the two are treated differently on purpose. Re-measure what drifts
    /// and is cheap; keep what is geometric and expensive to obtain.
    ///
    /// Block G replaces this constant with the same values read out of flash, and
    /// block H has the companion app write them.
    pub fn stored() -> Self {
        Self {
            yaw: [-0.998, 0.050, 0.029],
            pitch: [-0.043, -0.309, -0.950],
        }
    }

    /// Falls back to single axes, for when no calibration applies.
    /// Known to be wrong for any real mounting, but it keeps the device usable.
    pub fn fallback() -> Self {
        Self {
            yaw: [-1.0, 0.0, 0.0],
            pitch: [0.0, 0.0, -1.0],
        }
    }

    /// Projects an angular rate onto the two head directions, in the same units
    /// it came in.
    pub fn project(&self, rate: [i32; 3]) -> (f32, f32) {
        let v = [rate[0] as f32, rate[1] as f32, rate[2] as f32];
        (dot(v, self.yaw), dot(v, self.pitch))
    }
}

/// Walks the wearer through two directed movements and derives the mapping.
///
/// The prompts are deliberately one-directional. A back-and-forth movement would
/// give a better-conditioned axis, but only an axis: its sign would still be
/// ambiguous and would need resolving separately. Asking for one direction makes
/// the plain sum of the samples point the right way already, so the sign comes for
/// free.
///
/// Nor is any principal-component work needed. During a deliberate turn the signal
/// is around 30 deg/s while the noise measured on this part is about 0.03 deg/s,
/// so a mean over a couple of hundred samples is already far better conditioned
/// than the mounting itself.
pub async fn calibrate(imu: &mut Imu<'_>) -> Result<HeadFrame, Error> {
    info!("calibration: turn your head RIGHT and hold it there");
    let yaw_raw = sample_movement(imu).await?;

    info!("calibration: back to centre");
    Timer::after(RETURN_TIME).await;

    info!("calibration: tilt your head DOWN and hold it there");
    let pitch_raw = sample_movement(imu).await?;

    info!("calibration: back to centre");
    Timer::after(RETURN_TIME).await;

    let yaw_mag = magnitude(yaw_raw);
    let pitch_mag = magnitude(pitch_raw);

    if yaw_mag < MIN_MEAN_MDPS || pitch_mag < MIN_MEAN_MDPS {
        warn!(
            "calibration: too little movement (yaw {} mdps, pitch {} mdps), keeping the fallback",
            yaw_mag as i32, pitch_mag as i32
        );
        return Ok(HeadFrame::fallback());
    }

    let yaw = normalise(yaw_raw);

    // Nobody turns their head without nodding slightly, so the two measured
    // directions always overlap a little. Removing the yaw component from pitch
    // is what stops a purely sideways movement from also dragging the cursor up.
    let overlap = dot(normalise(pitch_raw), yaw);
    let pitch = normalise(subtract_projection(pitch_raw, yaw));

    if libm::fabsf(overlap) > MAX_OVERLAP {
        warn!(
            "calibration: the two movements were {} percent aligned, which is more \
             likely a misread instruction than an odd mounting",
            (libm::fabsf(overlap) * 100.0) as i32
        );
    }

    info!(
        "calibration done: yaw [{} {} {}] pitch [{} {} {}], overlap {} percent",
        milli(yaw[0]),
        milli(yaw[1]),
        milli(yaw[2]),
        milli(pitch[0]),
        milli(pitch[1]),
        milli(pitch[2]),
        (overlap * 100.0) as i32
    );

    info!(
        "paste into HeadFrame::stored(): yaw [{} {} {}] pitch [{} {} {}], thousandths",
        milli(yaw[0]),
        milli(yaw[1]),
        milli(yaw[2]),
        milli(pitch[0]),
        milli(pitch[1]),
        milli(pitch[2])
    );

    Ok(HeadFrame { yaw, pitch })
}

/// Sums the rate over one movement window. The sum, not the peak: a peak is one
/// noisy sample, while the sum is the whole gesture.
async fn sample_movement(imu: &mut Imu<'_>) -> Result<[f32; 3], Error> {
    let mut sum = [0.0f32; 3];
    let mut count = 0.0f32;
    let deadline = Instant::now() + MOVE_TIME;

    while Instant::now() < deadline {
        let rate = imu.read().await?.gyro_mdps();
        for axis in 0..3 {
            sum[axis] += rate[axis] as f32;
        }
        count += 1.0;
        Timer::after(SAMPLE_PERIOD).await;
    }

    if count == 0.0 {
        return Ok(sum);
    }

    Ok([sum[0] / count, sum[1] / count, sum[2] / count])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn magnitude(v: [f32; 3]) -> f32 {
    libm::sqrtf(dot(v, v))
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let m = magnitude(v);
    if m == 0.0 {
        return [0.0; 3];
    }
    [v[0] / m, v[1] / m, v[2] / m]
}

/// Removes whatever of `v` lies along `unit`, leaving the perpendicular part.
fn subtract_projection(v: [f32; 3], unit: [f32; 3]) -> [f32; 3] {
    let along = dot(v, unit);
    [
        v[0] - along * unit[0],
        v[1] - along * unit[1],
        v[2] - along * unit[2],
    ]
}

/// defmt has no float formatting worth using here, and thousandths are plenty for
/// reading a unit vector off a log.
fn milli(x: f32) -> i32 {
    (x * 1000.0) as i32
}
