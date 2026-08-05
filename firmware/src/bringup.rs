//! I2C bring-up checks, run once at boot.
//!
//! The onboard IMU is the control: it sits on its own bus with a known answer,
//! so if it replies the I2C code here is sound and any silence on the external
//! bus is wiring or the part. Establishing that first saved a long hunt through
//! healthy hardware once, so it stays.

use defmt::{info, warn};
use embassy_nrf::gpio::{Input, Level, Output, OutputDrive, Pin as GpioPin, Pull};
use embassy_nrf::peripherals::{P0_02, P0_03, P0_07, P0_27, TWISPI0, TWISPI1};
use embassy_nrf::twim::{self, Twim};
use embassy_nrf::{interrupt, Peri};
use embassy_time::{with_timeout, Duration, Timer};

use crate::Irqs;

/// A healthy bus answers in well under a millisecond.
const PROBE_TIMEOUT: Duration = Duration::from_millis(100);

/// Long enough for a pull-up to bring a released line up before it is sampled.
const SETTLE: Duration = Duration::from_millis(5);

/// The BMP280 and BME280 both report their identity in register 0xD0.
const BMP_CHIP_ID: u8 = 0xD0;

/// The LSM6DS3TR-C reports its identity in WHO_AM_I, and answers 0x6a.
const LSM_WHO_AM_I: u8 = 0x0F;

/// SDO low gives 0x76, SDO high gives 0x77.
const BMP_ADDRS: [u8; 2] = [0x76, 0x77];

/// SA0 low gives 0x6a, SA0 high gives 0x6b.
const LSM_ADDRS: [u8; 2] = [0x6A, 0x6B];

/// Runs every check and reports what it found.
pub async fn run(
    twim0: &mut Peri<'static, TWISPI0>,
    twim1: &mut Peri<'static, TWISPI1>,
    sda: &mut Peri<'static, P0_03>,
    scl: &mut Peri<'static, P0_02>,
    imu_sda: &mut Peri<'static, P0_07>,
    imu_scl: &mut Peri<'static, P0_27>,
) {
    let mut ram = [0u8; 8];

    let mut imu_found = false;
    for addr in LSM_ADDRS {
        if let Some(id) = read_reg(twim1, imu_sda, imu_scl, &mut ram, addr, LSM_WHO_AM_I).await {
            info!("onboard IMU at {:#x}: WHO_AM_I {:#x}", addr, id);
            imu_found = true;
        }
    }

    if imu_found {
        info!("control passed: the I2C code here works");
    } else {
        warn!("control failed: the onboard IMU is silent, so suspect this firmware");
    }

    check_lines(sda, scl).await;

    let mut sensor_found = false;
    for addr in BMP_ADDRS {
        if let Some(id) = read_reg(twim0, sda, scl, &mut ram, addr, BMP_CHIP_ID).await {
            match id {
                0x58 => info!("pressure sensor at {:#x}: BMP280", addr),
                0x60 => info!("pressure sensor at {:#x}: BME280", addr),
                other => info!("device at {:#x}: chip id {:#x}, unexpected", addr, other),
            }
            sensor_found = true;
        }
    }

    if !sensor_found {
        warn!("no pressure sensor on P0.03/P0.02, block E stays blocked");
    }
}

/// Checks the external bus electrically, before any transfer is attempted.
async fn check_lines(sda: &mut Peri<'static, P0_03>, scl: &mut Peri<'static, P0_02>) {
    {
        let sda = Input::new(sda.reborrow(), Pull::None);
        let scl = Input::new(scl.reborrow(), Pull::None);
        Timer::after(SETTLE).await;
        info!(
            "idle level: SDA high={}, SCL high={}",
            sda.is_high(),
            scl.is_high()
        );
    }
    {
        let _drive = Output::new(sda.reborrow(), Level::Low, OutputDrive::Standard);
        let other = Input::new(scl.reborrow(), Pull::Up);
        Timer::after(SETTLE).await;
        info!(
            "SDA low: SCL still high={} (false means the lines are one node)",
            other.is_high()
        );
    }
}

/// Reads one register from one address on a freshly built peripheral, which
/// clears any wedge left by an earlier nack. The nRF TWIM sticks after a nack,
/// so rebuilding per attempt is what makes probing several addresses work.
async fn read_reg<T: twim::Instance, S: GpioPin, C: GpioPin>(
    twim: &mut Peri<'static, T>,
    sda: &mut Peri<'static, S>,
    scl: &mut Peri<'static, C>,
    ram: &mut [u8],
    addr: u8,
    reg: u8,
) -> Option<u8>
where
    Irqs: interrupt::typelevel::Binding<T::Interrupt, twim::InterruptHandler<T>>,
{
    // The internal pull-ups run alongside whatever the board provides. They are
    // weak, around 13k, which is fine at 100 kHz over short leads but wants real
    // 4.7k resistors once the wiring is permanent.
    let mut config = twim::Config::default();
    config.sda_pullup = true;
    config.scl_pullup = true;

    let mut twi = Twim::new(
        twim.reborrow(),
        Irqs,
        sda.reborrow(),
        scl.reborrow(),
        config,
        ram,
    );

    let mut value = [0u8; 1];
    match with_timeout(PROBE_TIMEOUT, twi.write_read(addr, &[reg], &mut value)).await {
        Ok(Ok(())) => Some(value[0]),
        _ => None,
    }
}
