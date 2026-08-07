#![no_std]
#![no_main]

mod bringup;
#[cfg(feature = "calibrate")]
mod head;
mod hid;
mod imu;
#[cfg(feature = "record-imu")]
mod record;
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
/// The raw axes keep going to the log alongside the pointer updates, so the
/// learned mapping can be checked against what the sensor actually reported.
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

/// Sets the IMU up, then hands over to whichever of the two behaviours is built.
///
/// Splitting these into separate functions rather than threading `cfg` through one
/// body keeps each path readable, and means the recording path does not carry
/// pointer state it never uses.
#[embassy_executor::task]
async fn imu_task(twi: Twim<'static>) -> ! {
    let mut imu = match Imu::new(twi, imu::ADDR).await {
        Ok(imu) => imu,
        Err(e) => {
            defmt::error!("imu setup failed: {}", e);
            park().await
        }
    };

    #[cfg(feature = "record-imu")]
    {
        if let Err(e) = record::run(&mut imu).await {
            defmt::error!("recording failed: {}", e);
        }
        park().await
    }

    #[cfg(not(feature = "record-imu"))]
    steer_pointer(&mut imu).await
}

/// Nothing useful left to do, but a task may not return.
async fn park() -> ! {
    loop {
        Timer::after(Duration::from_secs(60)).await;
    }
}

/// Calibrates, then drives the pointer from head movement, logging the raw axes
/// alongside so the learned mapping can be checked against what the sensor
/// actually reported.
#[cfg(not(feature = "record-imu"))]
async fn steer_pointer(imu: &mut Imu<'_>) -> ! {
    use embassy_time::{Instant, Ticker};
    use shared::{HeadFrame, Pointer};

    /// Matches the 104 Hz output data rate closely enough, and is well above the
    /// 125 Hz HID poll so no host request goes unanswered.
    const TICK: Duration = Duration::from_millis(10);

    /// Logging every sample floods RTT and is unreadable. Every twentieth is
    /// enough to see what the axes do while you move.
    const LOG_EVERY: u32 = 20;

    /// Bounds on the measured interval, in seconds. A wild value could only come from
    /// a stall, and letting one into the filter would look like a flick of the head.
    const MIN_DT: f32 = 0.001;
    const MAX_DT: f32 = 0.1;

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

    // Bias is re-measured every boot because it drifts with temperature and costs a
    // second of sitting still. The head frame is not: it describes where the board
    // is bolted, which changes only when someone moves it.
    #[cfg(feature = "calibrate")]
    let frame = match head::calibrate(imu).await {
        Ok(frame) => frame,
        Err(e) => {
            defmt::warn!("head calibration failed, using the fallback mapping: {}", e);
            HeadFrame::fallback()
        }
    };

    #[cfg(not(feature = "calibrate"))]
    let frame = HeadFrame::stored();

    let mut shaper = Pointer::default();

    // Worth having in the log: every number that decides how this build feels, next
    // to the movement it produced.
    info!(
        "imu streaming, steering the pointer with {}",
        shaper.settings()
    );

    let mut tick = 0u32;

    // A ticker rather than a delay after the work, so the sampling schedule does not
    // drift with however long a read and a log take. Waiting after the work instead put
    // the block C recording at 11.6 ms per sample against this nominal 10, a 16% error
    // in every speed derived from it; on a ticker the next recording came out at 9.98.
    //
    // The interval is measured anyway and handed to the pipeline, because the ticker
    // fixes the schedule and not the arithmetic: a constant that quietly stops
    // describing reality is worse than no constant at all.
    let mut ticker = Ticker::every(TICK);
    let mut previous = Instant::now();

    loop {
        ticker.next().await;

        let now = Instant::now();
        let dt = ((now - previous).as_micros() as f32 / 1_000_000.0).clamp(MIN_DT, MAX_DT);
        previous = now;

        match imu.read().await {
            Ok(r) => {
                let rate = r.gyro_mdps();
                let (yaw, pitch) = frame.project(rate.map(|axis| axis as f32));
                let moved = shaper.update(yaw, pitch, dt);

                if let Some(update) = moved {
                    hid::send(update.into()).await;
                }

                if tick.is_multiple_of(LOG_EVERY) {
                    let a = r.accel_mg();
                    let (dx, dy) = moved.map_or((0, 0), |m| (m.dx, m.dy));
                    // Temperature is in here because the read already fetched it and
                    // because gyro bias moves with it. A session that goes bad after
                    // twenty minutes on a warm head is a different problem from one
                    // that was wrong from the start, and this is what tells them apart.
                    info!(
                        "gyro mdps {} {} {} | accel mg {} {} {} | head {} {} | dx {} dy {} | {} cC",
                        rate[0],
                        rate[1],
                        rate[2],
                        a[0],
                        a[1],
                        a[2],
                        yaw as i32,
                        pitch as i32,
                        dx,
                        dy,
                        r.temp_centi_c()
                    );
                }
            }
            Err(e) => defmt::warn!("imu read failed: {}", e),
        }

        tick = tick.wrapping_add(1);
    }
}
