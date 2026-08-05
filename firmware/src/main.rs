#![no_std]
#![no_main]

mod bringup;
mod hid;
mod usb_transport;

use defmt::info;
use defmt_rtt as _;
use embassy_executor::Spawner;
use embassy_nrf::config::{Config, HfclkSource};
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::peripherals::{TWISPI0, TWISPI1, USBD};
use embassy_nrf::usb::vbus_detect;
use embassy_nrf::{bind_interrupts, twim, usb};
use embassy_time::{Duration, Timer};
use hid::MouseUpdate;
use panic_probe as _;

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

    match demo_input() {
        Ok(token) => spawner.spawn(token),
        Err(_) => defmt::warn!("demo input task already running"),
    }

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

/// Stands in for the IMU until block C. Traces a square, which is unmistakably
/// deliberate: drift or a stuck axis would not return to where it started.
///
/// Deliberately finite. This board is plugged into the developer's own machine,
/// so a pointer that never stops moving makes that machine unusable. A few laps
/// prove the path, then it gets out of the way.
#[embassy_executor::task]
async fn demo_input() -> ! {
    const STEP: i8 = 3;
    const STEPS_PER_SIDE: u32 = 30;
    const TICK: Duration = Duration::from_millis(20);
    const LAPS: u32 = 2;

    let sides = [(STEP, 0), (0, STEP), (-STEP, 0), (0, -STEP)];

    for _ in 0..LAPS {
        for (dx, dy) in sides {
            for _ in 0..STEPS_PER_SIDE {
                hid::send(MouseUpdate {
                    dx,
                    dy,
                    ..Default::default()
                })
                .await;
                Timer::after(TICK).await;
            }
        }
    }

    info!("demo movement done, pointer released");

    loop {
        Timer::after(Duration::from_secs(60)).await;
    }
}
