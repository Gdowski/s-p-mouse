//! USB HID mouse transport.
//!
//! One of two consumers of [`crate::hid`]. BLE in block F becomes the other, and
//! neither needs to know about the input sources.

use defmt::{info, warn};
use embassy_executor::Spawner;
use embassy_nrf::peripherals::USBD;
use embassy_nrf::usb::vbus_detect::HardwareVbusDetect;
use embassy_nrf::usb::Driver;
use embassy_nrf::Peri;
use embassy_usb::class::hid::{self, HidBootProtocol, HidSubclass, HidWriter, State};
use embassy_usb::{Builder, UsbDevice};
use static_cell::StaticCell;
use usbd_hid::descriptor::{MouseReport, SerializedDescriptor};

use crate::Irqs;

type UsbDriver = Driver<'static, HardwareVbusDetect>;

/// pid.codes vendor id with its test product id. Fine for development; a real
/// product id has to be requested before this ships to anyone.
const VID: u16 = 0x1209;
const PID: u16 = 0x0001;

/// A mouse report is 5 bytes, so this is the smallest packet that fits.
const REPORT_SIZE: usize = 8;

/// How often the host asks for a report. 8 ms is 125 Hz, which is smooth for
/// pointer motion without being wasteful.
const POLL_MS: u8 = 8;

/// Builds the USB device and spawns both halves: the stack itself, and the
/// report writer that drains the shared HID queue.
pub fn start(spawner: &Spawner, usbd: Peri<'static, USBD>) {
    static CONFIG_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static BOS_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static MSOS_DESC: StaticCell<[u8; 128]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static HID_STATE: StaticCell<State> = StaticCell::new();

    let driver = Driver::new(usbd, Irqs, HardwareVbusDetect::new(Irqs));

    let mut config = embassy_usb::Config::new(VID, PID);
    config.manufacturer = Some("s-p-mouse");
    config.product = Some("Sip-and-Puff Mouse");
    config.serial_number = Some("0001");
    config.max_power = 100;
    config.max_packet_size_0 = 64;

    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESC.init([0; 256]),
        BOS_DESC.init([0; 256]),
        MSOS_DESC.init([0; 128]),
        CONTROL_BUF.init([0; 64]),
    );

    let writer = HidWriter::<_, REPORT_SIZE>::new(
        &mut builder,
        HID_STATE.init(State::new()),
        hid::Config {
            report_descriptor: MouseReport::desc(),
            request_handler: None,
            poll_ms: POLL_MS,
            max_packet_size: REPORT_SIZE as u16,
            // Declaring the boot protocol makes the mouse work before any OS
            // driver loads: BIOS and UEFI menus, bootloaders, login screens.
            // For an assistive device that is where it is needed most.
            hid_subclass: HidSubclass::Boot,
            hid_boot_protocol: HidBootProtocol::Mouse,
        },
    );

    match run_stack(builder.build()) {
        Ok(token) => spawner.spawn(token),
        Err(_) => warn!("usb stack task already running"),
    }
    match write_reports(writer) {
        Ok(token) => spawner.spawn(token),
        Err(_) => warn!("usb hid writer task already running"),
    }
}

#[embassy_executor::task]
async fn run_stack(mut device: UsbDevice<'static, UsbDriver>) -> ! {
    // Reaching here proves the device was built. It says nothing about the host,
    // which is exactly the distinction worth logging: without it, a charge-only
    // cable and a broken descriptor look identical.
    info!("usb stack running, waiting for a host");
    device.run().await
}

#[embassy_executor::task]
async fn write_reports(mut writer: HidWriter<'static, UsbDriver, REPORT_SIZE>) -> ! {
    // Nothing may be sent before the host has configured the endpoint, so this
    // only returns once a real host has enumerated and configured us.
    writer.ready().await;
    info!("hid endpoint configured by the host");

    loop {
        let update = crate::hid::receive().await;

        let report = MouseReport {
            buttons: update.buttons,
            x: update.dx,
            y: update.dy,
            wheel: update.wheel,
            pan: 0,
        };

        if writer.write_serialize(&report).await.is_err() {
            // Unplugged mid-write, or the host stopped polling. Waiting for the
            // endpoint again is the whole recovery.
            warn!("hid write failed, waiting for the endpoint");
            writer.ready().await;
        }
    }
}
