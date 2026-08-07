//! Streams raw IMU samples for a host to capture.
//!
//! Deliberately dumb. It knows nothing about phases, prompts or calibration: the
//! host drives the stimulus and therefore owns the timeline, so it is the host
//! that knows what movement each sample belongs to. Keeping the schedule off the
//! device means changing the calibration sequence never needs a reflash.
//!
//! Raw counts rather than converted units, because the conversion is itself part
//! of what gets tuned, and counts are exact. Temperature is the exception: its scale
//! is fixed and nobody is going to tune it, and hundredths of a degree are readable
//! where counts of 256 to the degree are not. Nothing is calibrated here either:
//! the capture includes a still period, so the algorithm being replayed derives
//! the bias itself. That is what makes a replay a real test of it.

use defmt::info;
use embassy_time::{Duration, Ticker};

use crate::imu::{Error, Imu};

/// Matches the 104 Hz output data rate.
const SAMPLE_PERIOD: Duration = Duration::from_millis(10);

/// Streams until the board is reset. The host decides when it has enough.
///
/// The index is the point of this loop as much as the samples are. Arrival times on
/// the host are useless as sample times, because RTT delivers lines in bursts: in
/// `captures/mount-b.csv` the median gap between arrivals is under a thousandth of a
/// millisecond and the 99th percentile is 122 ms, for samples produced at a steady
/// rate. A counter that increments once per sample is what lets the host tell a
/// dropped sample from a late one, and it is what the replay rebuilds its clock from.
///
/// The ticker is what makes the achieved rate the nominal one. Waiting out the sample
/// period *after* the read and the log instead put `mount-a.csv` at 11.6 ms per sample
/// against a nominal 10; with the ticker `mount-b.csv` came out at 9.98. Nothing
/// downstream assumes either figure, because a loop whose period depends on how long a
/// log takes is one that can quietly change again.
pub async fn run(imu: &mut Imu<'_>) -> Result<Error, Error> {
    info!("RECORD ready: RAW index temp_centi_c gx gy gz ax ay az, nominally 104 Hz");

    let mut index = 0u32;
    let mut ticker = Ticker::every(SAMPLE_PERIOD);

    loop {
        let r = imu.read().await?;
        info!(
            "RAW {} {} {} {} {} {} {} {}",
            index,
            r.temp_centi_c(),
            r.gyro[0],
            r.gyro[1],
            r.gyro[2],
            r.accel[0],
            r.accel[1],
            r.accel[2]
        );
        index = index.wrapping_add(1);
        ticker.next().await;
    }
}
