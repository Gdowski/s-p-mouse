#![no_std]
#![no_main]

mod bringup;
mod hid;
mod imu;
mod usb_transport;

use defmt::info;
use defmt_rtt as _;
use embassy_executor::Spawner;
use embassy_nrf::config::{Config, HfclkSource};
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::peripherals::{TWISPI0, TWISPI1, USBD};
use embassy_nrf::twim::Twim;
use embassy_nrf::usb::vbus_detect;
use embassy_nrf::{bind_interrupts, twim, usb};
use embassy_time::{Duration, Timer};
use hid::MouseUpdate;
use imu::Imu;
use panic_probe as _;
use static_cell::StaticCell;

/// The onboard RGB LED is common-anode, so a low pin lights it.
const LED_ON: Level = Level::Low;
const LED_OFF: Level = Level::High;

const HEARTBEAT_ON: Duration = Duration::from_millis(50);
const HEARTBEAT_OFF: Duration = Duration::from_millis(1950);

bind_interrupts!(struct Irqs {
    TWISPI0 => twim::InterruptHandler<TWISPI0>;
    TWISPI1 => twim::InterruptHandler<TWISPI1>;
    USBD => usb::InterruptHandler<USBD>;
    CLOCK_POWER => vbus_detect::InterruptHandler;
});

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // USBD is clocked from the 32 MHz crystal and will not enumerate on the
    // internal oscillator, which is what Embassy defaults to. The symptom is a
    // device that never appears at all, which reads like a cable or descriptor
    // fault rather than a clock one.
    let mut config = Config::default();
    config.hfclk_source = HfclkSource::ExternalXtal;
    let mut p = embassy_nrf::init(config);

    info!("firmware up on nRF52840");

    // The IMU draws its supply straight from this pin, so it needs high drive on
    // the high side. Held for the whole run, because block C reads the IMU
    // continuously.
    let _imu_power = Output::new(p.P1_08, Level::High, OutputDrive::Standard0HighDrive1);
    Timer::after(Duration::from_millis(50)).await;

    bringup::run(
        &mut p.TWISPI0,
        &mut p.TWISPI1,
        &mut p.P0_03,
        &mut p.P0_02,
        &mut p.P0_07,
        &mut p.P0_27,
    )
    .await;

    usb_transport::start(&spawner, p.USBD);

    start_imu(&spawner, p.TWISPI1, p.P0_07, p.P0_27);

    // Slow blink, so it reads as a heartbeat rather than as the busy pattern the
    // earlier bring-up used.
    let mut led = Output::new(p.P0_26, LED_OFF, OutputDrive::Standard);
    loop {
        led.set_level(LED_ON);
        Timer::after(HEARTBEAT_ON).await;
        led.set_level(LED_OFF);
        Timer::after(HEARTBEAT_OFF).await;
    }
}

/// Builds the IMU on its own bus and starts the task that steers the pointer.
///
/// The raw axes keep going to the log alongside the pointer updates, because which
/// physical axis is yaw depends on how the board ends up sitting on the headband.
/// That mapping gets settled from real numbers rather than guessed.
fn start_imu(
    spawner: &Spawner,
    twim: embassy_nrf::Peri<'static, TWISPI1>,
    sda: embassy_nrf::Peri<'static, embassy_nrf::peripherals::P0_07>,
    scl: embassy_nrf::Peri<'static, embassy_nrf::peripherals::P0_27>,
) {
    static RAM: StaticCell<[u8; 16]> = StaticCell::new();

    let mut config = twim::Config::default();
    config.sda_pullup = true;
    config.scl_pullup = true;

    let twi = Twim::new(twim, Irqs, sda, scl, config, RAM.init([0; 16]));

    match imu_task(twi) {
        Ok(token) => spawner.spawn(token),
        Err(_) => defmt::warn!("imu task already running"),
    }
}

/// Reads the IMU and steers the pointer from it, while still logging the raw
/// axes so the mapping can be checked against measurement.
#[embassy_executor::task]
async fn imu_task(twi: Twim<'static>) -> ! {
    /// Matches the 104 Hz output data rate closely enough, and is well above the
    /// 125 Hz HID poll so no host request goes unanswered.
    const TICK: Duration = Duration::from_millis(10);

    /// Logging every sample floods RTT and is unreadable. Every twentieth is
    /// enough to see what the axes do while you move the board.
    const LOG_EVERY: u32 = 20;

    /// Only has to clear the noise, because the bias is measured and subtracted
    /// at startup. Measured noise on this board is about 30 mdps, so 500 leaves a
    /// wide margin while still passing slow deliberate movement. Before the
    /// calibration existed this had to be 2000 just to swallow the bias, which
    /// threw away everything below 2 deg/s.
    const DEAD_ZONE_MDPS: i32 = 500;

    /// Millidegrees per second per unit of pointer movement. A first cut: block D
    /// replaces this with a proper sensitivity curve, and it wants judging by feel
    /// on a head rather than by arithmetic on a desk.
    const MDPS_PER_UNIT: i32 = 5_000;

    // Provisional, and the reason the raw axes are still logged. Which physical
    // axis is yaw depends on how the board ends up mounted on the headband, so
    // this is a starting point to be confirmed, not a decision.
    const YAW_AXIS: usize = 2;
    const PITCH_AXIS: usize = 0;
    const YAW_SIGN: i32 = 1;
    const PITCH_SIGN: i32 = 1;

    let mut imu = match Imu::new(twi, imu::ADDR).await {
        Ok(imu) => imu,
        Err(e) => {
            defmt::error!("imu setup failed: {}", e);
            loop {
                Timer::after(Duration::from_secs(60)).await;
            }
        }
    };

    // Must happen before the pointer is driven, and the device has to be still.
    match imu.calibrate_gyro().await {
        Ok((bias, still)) => {
            info!("gyro bias mdps {} {} {}", bias[0], bias[1], bias[2]);
            if !still {
                defmt::warn!("device moved during calibration, bias may be off; reset to redo it");
            }
        }
        Err(e) => defmt::warn!("gyro calibration failed, running uncorrected: {}", e),
    }

    info!("imu streaming, and steering the pointer");

    let mut tick = 0u32;

    loop {
        match imu.read().await {
            Ok(r) => {
                let rate = r.gyro_mdps();

                let dx = to_delta(rate[YAW_AXIS] * YAW_SIGN, DEAD_ZONE_MDPS, MDPS_PER_UNIT);
                let dy = to_delta(rate[PITCH_AXIS] * PITCH_SIGN, DEAD_ZONE_MDPS, MDPS_PER_UNIT);

                if dx != 0 || dy != 0 {
                    hid::send(MouseUpdate {
                        dx,
                        dy,
                        ..Default::default()
                    })
                    .await;
                }

                if tick.is_multiple_of(LOG_EVERY) {
                    let a = r.accel_mg();
                    info!(
                        "gyro mdps {} {} {} | accel mg {} {} {} | dx {} dy {}",
                        rate[0], rate[1], rate[2], a[0], a[1], a[2], dx, dy
                    );
                }
            }
            Err(e) => defmt::warn!("imu read failed: {}", e),
        }

        tick = tick.wrapping_add(1);
        Timer::after(TICK).await;
    }
}

/// Applies the dead zone, scales, and clamps into the range a HID report carries.
/// Subtracting the dead zone rather than just gating it keeps the response
/// continuous, so movement starts from zero instead of jumping.
fn to_delta(rate_mdps: i32, dead_zone: i32, per_unit: i32) -> i8 {
    let magnitude = rate_mdps.abs() - dead_zone;
    if magnitude <= 0 {
        return 0;
    }

    let units = magnitude / per_unit;
    let clamped = units.min(i8::MAX as i32) as i8;

    if rate_mdps < 0 {
        -clamped
    } else {
        clamped
    }
}
