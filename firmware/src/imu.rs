//! LSM6DS3TR-C accelerometer and gyroscope, over I2C.
//!
//! Registers rather than a driver crate: six axes and three configuration writes
//! do not justify the dependency, and `bringup` already talks to this part
//! directly.
//!
//! A recording build streams raw counts and calibrates nothing, so the unit
//! conversions and the bias measurement really are unused there. Allowed for that
//! build only, rather than crate-wide, so that dead code in the build which actually
//! steers the pointer still gets caught.
#![cfg_attr(feature = "record-imu", allow(dead_code))]

use defmt::Format;
use embassy_nrf::twim::{self, Twim};
use embassy_time::{Duration, Timer};

/// Matches the 104 Hz output data rate, so calibration samples are fresh ones.
const SAMPLE_PERIOD: Duration = Duration::from_millis(10);

/// How long the gyroscope needs after being enabled before its output settles.
/// The datasheet turn-on time is tens of milliseconds; this is deliberately well
/// past it, because the only cost is start-up time nobody notices.
const TURN_ON_TIME: Duration = Duration::from_millis(300);

/// SA0 is tied low on this board, giving 0x6a.
pub const ADDR: u8 = 0x6A;

/// Answers 0x6a. Checked at startup so a wiring fault cannot be mistaken for bad
/// data later.
const WHO_AM_I: u8 = 0x0F;
const EXPECTED_ID: u8 = 0x6A;

const CTRL1_XL: u8 = 0x10;
const CTRL2_G: u8 = 0x11;
const CTRL3_C: u8 = 0x12;

/// Temperature low byte. With `IF_INC` set, one burst from here walks through the two
/// temperature bytes, then all six gyro bytes, then all six accelerometer bytes.
///
/// Reading temperature is not free curiosity. Gyro bias drifts with temperature, and a
/// part that is measured cold and then warms up in a headband drifts for the whole
/// session. Logging the two together is the difference between chasing the drift and
/// predicting it, and it costs two bytes in a transfer that was happening anyway.
const OUT_TEMP_L: u8 = 0x20;
const BURST_LEN: usize = 14;

/// 256 counts per degree, with the output reading zero at 25 C.
const TEMP_COUNTS_PER_C: i32 = 256;
const TEMP_ZERO_C: i32 = 25;

/// 104 Hz output data rate, plus or minus 2 g. The rate is comfortably above the
/// 125 Hz HID poll for the head speeds a person can actually produce, and the
/// smallest full scale gives the most resolution for tilt.
const CTRL1_XL_VALUE: u8 = 0x40;

/// 104 Hz output data rate, plus or minus 245 dps. Head movement does not come
/// close to 245 dps, so the narrowest range again buys resolution.
const CTRL2_G_VALUE: u8 = 0x40;

/// `BDU` so a reading cannot mix the high byte of one sample with the low byte of
/// the next, and `IF_INC` so the burst read works at all.
const CTRL3_C_VALUE: u8 = 0x44;

/// Plus or minus 2 g is 0.061 mg per count.
const ACCEL_UG_PER_LSB: i32 = 61;

/// Plus or minus 245 dps is 8.75 mdps per count.
const GYRO_MDPS_NUM: i32 = 875;
const GYRO_MDPS_DEN: i32 = 100;

/// Why a read or a startup check failed.
#[derive(Debug, Clone, Copy, Format)]
pub enum Error {
    /// The transfer itself did not complete.
    Bus(twim::Error),
    /// Something answered, but it is not this part.
    WrongIdentity(u8),
}

/// One synchronised sample, in raw counts. Conversion is offered separately so
/// callers that only need a ratio never pay for it.
#[derive(Debug, Clone, Copy, Default, Format)]
pub struct Reading {
    pub gyro: [i16; 3],
    pub accel: [i16; 3],
    /// Die temperature, in raw counts.
    pub temp: i16,
}

impl Reading {
    /// Die temperature in hundredths of a degree, since defmt has no float
    /// formatting worth using and whole degrees would hide the drift.
    pub fn temp_centi_c(&self) -> i32 {
        TEMP_ZERO_C * 100 + i32::from(self.temp) * 100 / TEMP_COUNTS_PER_C
    }

    /// Angular rate in millidegrees per second.
    pub fn gyro_mdps(&self) -> [i32; 3] {
        self.gyro
            .map(|raw| i32::from(raw) * GYRO_MDPS_NUM / GYRO_MDPS_DEN)
    }

    /// Acceleration in milli-g.
    pub fn accel_mg(&self) -> [i32; 3] {
        self.accel
            .map(|raw| i32::from(raw) * ACCEL_UG_PER_LSB / 1000)
    }
}

/// How many samples the startup bias average is taken over. At 104 Hz this is
/// roughly a second, long enough to average the noise down without making
/// start-up feel slow.
const CALIBRATION_SAMPLES: i32 = 100;

/// If any axis strays this far from its own mean during calibration, the device
/// was being moved and the result is not a bias measurement.
const CALIBRATION_MAX_SPREAD_MDPS: i32 = 5_000;

/// Owns the bus, because nothing else shares it. The external sensor is on the
/// other TWIM.
pub struct Imu<'d> {
    twi: Twim<'d>,
    addr: u8,
    gyro_bias: [i16; 3],
}

impl<'d> Imu<'d> {
    /// Confirms the part is there, then switches both sensors on.
    ///
    /// Both sensors power up disabled with an output data rate of zero. Skip this
    /// and `WHO_AM_I` still answers correctly while every axis reads zero, which
    /// looks exactly like a dead part.
    pub async fn new(twi: Twim<'d>, addr: u8) -> Result<Self, Error> {
        let mut imu = Self {
            twi,
            addr,
            gyro_bias: [0; 3],
        };

        let id = imu.read_reg(WHO_AM_I).await?;
        if id != EXPECTED_ID {
            return Err(Error::WrongIdentity(id));
        }

        imu.write_reg(CTRL3_C, CTRL3_C_VALUE).await?;
        imu.write_reg(CTRL1_XL, CTRL1_XL_VALUE).await?;
        imu.write_reg(CTRL2_G, CTRL2_G_VALUE).await?;

        // The gyroscope does not read true the instant it is enabled. Sampling
        // straight away pulls transient values into the bias average and inflates
        // the spread, which then reads as "the device was moved". Waiting here
        // rather than in the caller keeps the requirement with the part that has
        // it.
        Timer::after(TURN_ON_TIME).await;

        Ok(imu)
    }

    /// Measures the gyroscope's resting bias and subtracts it from every later
    /// reading. The device must be still while this runs.
    ///
    /// Worth doing rather than leaning on a dead zone. Measured on this board the
    /// bias is around 1.3 to 1.4 deg/s per axis while the noise is only about
    /// 0.03 deg/s, so a dead zone wide enough to swallow the bias also throws
    /// away every slow deliberate movement. It also drifts with temperature,
    /// which a fixed dead zone cannot follow.
    ///
    /// Returns the measured bias in millidegrees per second, and whether the
    /// device was still enough to trust it.
    pub async fn calibrate_gyro(&mut self) -> Result<([i32; 3], bool), Error> {
        let mut sum = [0i32; 3];
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];

        for _ in 0..CALIBRATION_SAMPLES {
            let r = self.read().await?;
            for axis in 0..3 {
                let v = i32::from(r.gyro[axis]);
                sum[axis] += v;
                min[axis] = min[axis].min(v);
                max[axis] = max[axis].max(v);
            }
            Timer::after(SAMPLE_PERIOD).await;
        }

        let mut bias_mdps = [0i32; 3];
        let mut still = true;

        for axis in 0..3 {
            let mean = sum[axis] / CALIBRATION_SAMPLES;
            self.gyro_bias[axis] = mean as i16;
            bias_mdps[axis] = mean * GYRO_MDPS_NUM / GYRO_MDPS_DEN;

            let spread = (max[axis] - min[axis]) * GYRO_MDPS_NUM / GYRO_MDPS_DEN;
            if spread > CALIBRATION_MAX_SPREAD_MDPS {
                still = false;
            }
        }

        Ok((bias_mdps, still))
    }

    /// Reads gyro and accelerometer in one transfer, so the two cannot be a
    /// sample apart. Gyro values have the measured bias already removed, so this
    /// returns zero-centred rates once `calibrate_gyro` has run.
    pub async fn read(&mut self) -> Result<Reading, Error> {
        let mut buf = [0u8; BURST_LEN];
        self.twi
            .write_read(self.addr, &[OUT_TEMP_L], &mut buf)
            .await
            .map_err(Error::Bus)?;

        Ok(Reading {
            temp: i16::from_le_bytes([buf[0], buf[1]]),
            gyro: [
                i16::from_le_bytes([buf[2], buf[3]]).saturating_sub(self.gyro_bias[0]),
                i16::from_le_bytes([buf[4], buf[5]]).saturating_sub(self.gyro_bias[1]),
                i16::from_le_bytes([buf[6], buf[7]]).saturating_sub(self.gyro_bias[2]),
            ],
            accel: [
                i16::from_le_bytes([buf[8], buf[9]]),
                i16::from_le_bytes([buf[10], buf[11]]),
                i16::from_le_bytes([buf[12], buf[13]]),
            ],
        })
    }

    async fn read_reg(&mut self, reg: u8) -> Result<u8, Error> {
        let mut value = [0u8; 1];
        self.twi
            .write_read(self.addr, &[reg], &mut value)
            .await
            .map_err(Error::Bus)?;
        Ok(value[0])
    }

    async fn write_reg(&mut self, reg: u8, value: u8) -> Result<(), Error> {
        self.twi
            .write(self.addr, &[reg, value])
            .await
            .map_err(Error::Bus)
    }
}
