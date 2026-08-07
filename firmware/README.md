# firmware

Rust firmware for the nRF52840 (Seeed XIAO nRF52840 Sense), on the Embassy async
executor with `defmt` logs over RTT.

## Layout

| Module | Role |
| --- | --- |
| `main.rs` | clocks, bring-up, task spawning, the steering loop, heartbeat |
| `hid.rs` | the single HID output seam every input source writes to |
| `usb_transport.rs` | USB HID mouse, one consumer of that seam |
| `imu.rs` | LSM6DS3TR-C driver and the startup gyro bias measurement |
| `head.rs` | the guided calibration prompts, `--features calibrate` only |
| `record.rs` | raw sample stream for a host to capture, `--features record-imu` only |
| `bringup.rs` | one-shot I2C checks, with the onboard IMU as the control |

`hid.rs` exists so that adding BLE in block F means adding a second consumer
rather than touching any input source. It is a short queue, not a latest-value
signal: movement is a stream of deltas and a dropped delta is lost distance. The
queue is deliberately only 8 deep, so if a transport stalls, producers block
instead of building a backlog of stale motion that would later replay as a jump.

Everything that decides how the pointer *feels* is deliberately not here. The
projection, the filter, the curve and the settings that parameterise them live in the
[`shared`](../shared) crate, which builds for a host as well, so the tool that picks
those constants runs the same code the device runs rather than a transcription of it.
See [ADR 12](../docs/adr/0012-pointer-maths-in-a-host-testable-crate.md).

## Head control

Head rate maps to pointer speed and nothing is integrated, so there is no accumulated
angle to drift ([ADR 10](../docs/adr/0010-pointer-velocity-from-learned-directions.md)).
The mapping is two learned unit vectors rather than a choice of axes, because the
gyroscope's axes are glued to the board while left and up belong to the wearer's head.

Two things about the loop are worth knowing before changing it.

The sampling schedule is a `Ticker`, not a delay after the work, so it does not drift
with however long a read and a log take. Waiting after the work instead put the block C
recording at 11.6 ms per sample against a nominal 10, a 16% error in every speed derived
from it; on a ticker the next one came out at 9.98 ms.

The interval is nevertheless *measured* and handed to the pipeline rather than passed as
the nominal 10 ms, because the ticker fixes the schedule and not the arithmetic.

`record.rs` emits an index with every sample and that index is load-bearing. Arrival
times on the host are useless as sample times, because RTT delivers lines in bursts:
in `captures/mount-b.csv` the median gap between arrivals is under a thousandth of a
millisecond while the 99th percentile is 122 ms, for samples produced at a steady rate.
The counter is what lets the host tell a dropped sample from a late one, and it is what
every analysis rebuilds its clock from.

Every sample also carries the die temperature, because gyro bias moves with it and a
part measured cold then warmed up in a headband drifts for the whole session. It comes
out of the same burst read, so it costs two bytes.

## Recording a session

```bash
cargo build --release --features record-imu
python3 tools/capture.py captures/mount-b.csv                 # steady, about 3 min
python3 tools/capture.py captures/frame.csv --protocol frame  # 35 s, mapping only
python3 tools/capture.py captures/bench.csv --protocol bench  # 10 min, no wearer
```

| Protocol | For |
| --- | --- |
| `steady` | block D: long stillness at both ends, the mapping sweeps, slow creeps, point-and-hold |
| `frame` | just re-deriving the mapping after remounting the board |
| `bench` | gyro bias against temperature, board on the desk from cold |

The script owns the schedule, so changing a protocol never needs a reflash, and because
it draws the target it knows what movement every sample was supposed to be. Stopping
early with ctrl-c keeps whatever was captured, and `steady` is ordered so that the
mapping is complete before anything else begins.

## Reading a session back

```bash
cd ../shared
cargo run --example session -- ../firmware/captures/mount-b.csv   # what it contains
cargo run --example replay  -- ../firmware/captures/mount-b.csv   # what the pointer does
cd ../firmware && python3 tools/analyse.py captures/mount-b.csv   # the two directions
```

`session` reports bias drift against temperature, how slowly and for how long the wearer
could sustain a rotation, and how long each point-and-hold took to settle.
`replay` scores the pipeline itself. `analyse.py` derives the mapping by two independent
estimators, kept because the comparison is worth being able to repeat.

To install a new mapping, run `cargo run --release --features calibrate`, follow the
prompts, and paste the printed vectors into `HeadFrame::stored()`. Block G reads them
from flash instead.

## USB

Two details will stop USB working and neither looks like a USB problem.

`USBD` is clocked from the 32 MHz crystal, so `HfclkSource::ExternalXtal` has to
be set in the Embassy config. Embassy defaults to the internal oscillator,
because plenty of boards have no crystal, and on that setting the device simply
never appears. That reads like a cable or descriptor fault, not a clock one.

VBUS detection needs the `CLOCK_POWER` interrupt bound to
`usb::vbus_detect::InterruptHandler`, alongside `USBD` itself.

The device declares the HID boot subclass and mouse boot protocol, so it works
before any OS driver loads: BIOS and UEFI menus, bootloaders, login screens. For
an assistive device that is where it matters most.

The ids are pid.codes `0x1209:0x0001`, their test product id. A real product id
has to be requested before this ships to anyone.

Two log lines separate the failure modes, which otherwise look identical:

| Log | Meaning |
| --- | --- |
| `usb stack running, waiting for a host` | the device was built; says nothing about the host |
| `hid endpoint configured by the host` | a real host enumerated and configured us |

The first without the second means the host never saw the device. A charge-only
USB-C cable does exactly this. Double-tapping RESET is the quickest test: if the
UF2 volume appears, the cable and port carry data.

## Build

```bash
cargo build
cargo clippy -- -D warnings
cargo fmt
```

The target `thumbv7em-none-eabihf` is set in `.cargo/config.toml`.

## Toolchain setup

Flashing and logging both go through `probe-rs`:

```bash
cargo install probe-rs-tools --locked
```

On Linux, add a udev rule so the probe is usable without root. For a Raspberry
Pi Debug Probe (`2e8a:000c`):

```bash
echo 'ATTRS{idVendor}=="2e8a", ATTRS{idProduct}=="000c", TAG+="uaccess"' | \
  sudo tee /etc/udev/rules.d/69-probe-rs-debugprobe.rules
sudo udevadm control --reload
```

Now unplug and replug the probe. This step is not optional: `udevadm control
--reload` only reloads the rules into the daemon, it does not re-run them
against devices that are already connected. Skip it and `probe-rs` keeps
reporting the probe as `(inaccessible)` even though the rule is correct. If
reaching the cable is awkward, `sudo udevadm trigger --action=add
--subsystem-match=usb` has the same effect.

Then confirm it is seen, with no `(inaccessible)` marker:

```bash
probe-rs list
```

### Probe firmware version

`probe-rs` needs CMSIS-DAP firmware 2.2.0 or newer. Debug Probes have shipped
with firmware as old as 1.0.1, which fails at attach time with a misleading
`Failed to open probe` error that looks like a wiring fault. Check the version:

```bash
lsusb -v -d 2e8a:000c | grep bcdDevice
```

`bcdDevice 1.01` means firmware 1.0.1 and needs updating. Download
`debugprobe.uf2` from the [debugprobe
releases](https://github.com/raspberrypi/debugprobe/releases/latest), not
`debugprobe_on_pico.uf2`, which is for a bare Pico. Pinch the top off the
enclosure, hold BOOTSEL while plugging in USB, and copy the file to the
`RPI-RP2` volume that appears. It dismounts and reboots on its own.

## Wiring the debug probe

The XIAO exposes SWD on small pads on the underside of the board. Take GND from
the sturdy castellated edge pin instead of a pad, so only two fragile wires are
needed.

| Debug Probe `D` port | Supplied cable | XIAO |
| --- | --- | --- |
| SC (SWCLK) | orange | SWCLK pad, underside |
| GND | black | GND, edge pin |
| SD (SWDIO) | yellow | SWDIO pad, underside |

No reset line is needed: the `D` port has none, the board has a RESET button,
and `probe-rs` reaches the nRF52 through CTRL-AP.

The `D` port carries no power either, so the XIAO must be powered on its own,
over USB-C or from a battery. Since the probe supplies nothing, there is no risk
of two sources fighting, and USB-C can stay connected throughout.

With the board powered and the wires on, check the link before flashing
anything. This reads the target and writes nothing:

```bash
probe-rs info
```

`info` detects the target itself and ignores `--chip`.

## Flash layout

Nothing needs to be erased. The board arrives with a populated flash, read back
over SWD as:

| Address | Contents |
| --- | --- |
| `0x00000000` | MBR |
| `0x00001000` | SoftDevice s140 |
| `0x00027000` | application slot, 820K |
| `0x000F4000` | UF2 bootloader |
| `0x000FE000` | bootloader settings |

`memory.x` puts us in the application slot at `0x00027000`, so the MBR,
SoftDevice, and bootloader all survive. Both flashing routes therefore stay
available: `probe-rs` over SWD, and double-tap RESET for UF2 drag-and-drop. The
UF2 route is the fallback if the two hand-soldered SWD wires ever fail.

Taking the whole 1 MB from `0x00000000` instead would be worse on two counts.
The binary is larger than the 4K MBR, so it would run into the SoftDevice, which
the `probe-rs` nRF52 flash algorithm refuses to overwrite. And it would break
the boot chain into the UF2 bootloader for no gain, since 820K is far more than
this firmware needs.

Running from the application slot is why `cortex-m-rt` needs its `set-vtor`
feature, enabled in `Cargo.toml`. Reset always fetches from `0x00000000`, and
without `set-vtor` the core keeps dispatching interrupts through the MBR's
vector table there. The first RTC1 tick from the Embassy time driver then jumps
into the disabled SoftDevice and hard-faults, a few microseconds after the first
log line, which makes it look like a timer bug rather than a placement problem.

## Flash and log

```bash
cargo run            # debug
cargo run --release  # release
```

The runner is `probe-rs run --chip nRF52840_xxAA`, which flashes the binary and
then streams `defmt` output over RTT. Log level comes from `DEFMT_LOG`, set to
`debug` in `.cargo/config.toml`.

Flying leads make SWD marginal at full speed. If the connection drops, slow the
clock down:

```bash
cargo run -- --speed 500
```

## Board pins

The onboard RGB LED is common-anode, so driving a pin low lights it.

| Signal | Pin |
| --- | --- |
| LED red | P0.26 |
| LED green | P0.30 |
| LED blue | P0.06 |
| TWISPI0 SDA (external, BMP280) | P0.04, pad D4 |
| TWISPI0 SCL (external, BMP280) | P0.05, pad D5 |
| TWISPI1 SDA (onboard IMU) | P0.07 |
| TWISPI1 SCL (onboard IMU) | P0.27 |
| IMU power enable | P1.08 |
| IMU interrupt | P0.11 |

The external sensor and the onboard IMU sit on separate buses, so their I2C
addresses cannot collide. The LSM6DS3TR-C answers at `0x6a` and its `WHO_AM_I`
register, `0x0f`, reads back `0x6a`.

Two details about the IMU are easy to get wrong and both leave it completely
silent. It is powered through P1.08 rather than permanently, so that pin has to
be driven high and given a few milliseconds. And it draws its supply straight
from the pin, so the pin needs high drive on the high side,
`OutputDrive::Standard0HighDrive1`, matching the `NRF_GPIO_DRIVE_S0H1` in the
board's device tree. With standard drive it never comes up.

Because it is on its own bus with a known answer, the IMU doubles as a control
experiment: if it replies, the I2C code is sound and any failure on D4/D5 is in
the wiring or the part.
