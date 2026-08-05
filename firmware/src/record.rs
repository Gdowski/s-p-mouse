//! Streams raw IMU samples for a host to capture.
//!
//! Deliberately dumb. It knows nothing about phases, prompts or calibration: the
//! host drives the stimulus and therefore owns the timeline, so it is the host
//! that knows what movement each sample belongs to. Keeping the schedule off the
//! device means changing the calibration sequence never needs a reflash.
//!
//! Raw counts rather than converted units, because the conversion is itself part
//! of what gets tuned, and counts are exact. Nothing is calibrated here either:
//! the capture includes a still period, so the algorithm being replayed derives
//! the bias itself. That is what makes a replay a real test of it.

use defmt::info;
use embassy_time::{Duration, Timer};

use crate::imu::{Error, Imu};

/// Matches the 104 Hz output data rate.
const SAMPLE_PERIOD: Duration = Duration::from_millis(10);

/// Streams until the board is reset. The host decides when it has enough.
pub async fn run(imu: &mut Imu<'_>) -> Result<Error, Error> {
    info!("RECORD ready: RAW index gx gy gz ax ay az, raw counts at 104 Hz");

    let mut index = 0u32;

    loop {
        let r = imu.read().await?;
        info!(
            "RAW {} {} {} {} {} {} {}",
            index, r.gyro[0], r.gyro[1], r.gyro[2], r.accel[0], r.accel[1], r.accel[2]
        );
        index = index.wrapping_add(1);
        Timer::after(SAMPLE_PERIOD).await;
    }
}
