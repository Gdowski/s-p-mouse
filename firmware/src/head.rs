//! The guided calibration that produces a head frame.
//!
//! Only the prompting and the sampling live here, because only they need the
//! hardware. The geometry they feed, and the projection that uses the result, are in
//! the `shared` crate where they can be tested on a desk.
//!
//! Compiled only into a `--features calibrate` build. The mapping describes where
//! the board is bolted, which changes when somebody moves it and not otherwise, so a
//! normal build has no reason to carry the ritual around.

use defmt::{info, warn};
use embassy_time::{Duration, Instant, Ticker, Timer};
use shared::vec3::magnitude;
use shared::HeadFrame;

use crate::imu::{Error, Imu};

/// How long each directed movement is sampled for.
const MOVE_TIME: Duration = Duration::from_millis(2500);

/// Time given to return to centre, which is deliberately not sampled: the return
/// stroke points the opposite way and would cancel the movement it follows.
const RETURN_TIME: Duration = Duration::from_millis(1500);

/// Sampling period, matching the 104 Hz output data rate.
const SAMPLE_PERIOD: Duration = Duration::from_millis(10);

/// The mean rate over a movement phase has to reach this for the phase to count as a
/// movement at all, rather than as someone sitting still.
const MIN_MEAN_MDPS: f32 = 8_000.0;

/// Two learned movements should be close to perpendicular. Beyond this much overlap
/// the calibration is more likely to be a botched instruction than a genuinely odd
/// mounting.
const MAX_OVERLAP: f32 = 0.5;

/// Walks the wearer through two directed movements and derives the mapping.
///
/// The prompts are deliberately one-directional. A back-and-forth movement would give
/// a better-conditioned axis, but only an axis: its sign would still be ambiguous and
/// would need resolving separately. Asking for one direction makes the plain sum of
/// the samples point the right way already, so the sign comes for free.
///
/// Nor is any principal-component work needed. During a deliberate turn the signal is
/// around 30 deg/s while the noise measured on this part is about 0.03 deg/s, so a
/// mean over a couple of hundred samples is already far better conditioned than the
/// mounting it is measuring.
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

    let (frame, overlap) = HeadFrame::from_movements(yaw_raw, pitch_raw);

    if libm::fabsf(overlap) > MAX_OVERLAP {
        warn!(
            "calibration: the two movements were {} percent aligned, which is more \
             likely a misread instruction than an odd mounting",
            (libm::fabsf(overlap) * 100.0) as i32
        );
    }

    let (yaw, pitch) = (frame.yaw(), frame.pitch());
    info!(
        "paste into HeadFrame::stored(): yaw [{} {} {}] pitch [{} {} {}], thousandths, \
         overlap {} percent",
        milli(yaw[0]),
        milli(yaw[1]),
        milli(yaw[2]),
        milli(pitch[0]),
        milli(pitch[1]),
        milli(pitch[2]),
        (overlap * 100.0) as i32
    );

    Ok(frame)
}

/// Sums the rate over one movement window. The sum, not the peak: a peak is one noisy
/// sample, while the sum is the whole gesture.
async fn sample_movement(imu: &mut Imu<'_>) -> Result<[f32; 3], Error> {
    let mut sum = [0.0f32; 3];
    let mut count = 0.0f32;
    let deadline = Instant::now() + MOVE_TIME;
    let mut ticker = Ticker::every(SAMPLE_PERIOD);

    while Instant::now() < deadline {
        let rate = imu.read().await?.gyro_mdps();
        for axis in 0..3 {
            sum[axis] += rate[axis] as f32;
        }
        count += 1.0;
        ticker.next().await;
    }

    if count == 0.0 {
        return Ok(sum);
    }

    Ok([sum[0] / count, sum[1] / count, sum[2] / count])
}

/// defmt has no float formatting worth using here, and thousandths are plenty for
/// reading a unit vector off a log.
fn milli(x: f32) -> i32 {
    (x * 1000.0) as i32
}
