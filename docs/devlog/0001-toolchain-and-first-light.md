
# 1. Toolchain and first light

Date: 2026-08-01

## Initial setup

I had to connect to the SWD on XIAO nRF52840, which is only available through test points, so I had to remember how to use a soldering station and get to work.
To save myself some work, I used GND from the edge pin, so only two fragile wires
had to go onto pads.

![Underside of the XIAO nRF52840, two wires soldered to the SWD pads.](media/swd_soldering.jpeg){ width="520" }

*Two wires, not four. GND comes from a castellated edge pin instead of a pad, and
reset is not needed at all, which leaves only SWDIO and SWCLK on the small pads.*

It worked first try.
`probe-rs info` reported `nRF52840_xxAA`.

## The probe was older than the tool

`probe-rs` then refused to attach, with an error about failing to open the probe.
The cause was three levels down in the message: `probe-rs` requires CMSIS-DAP
firmware 2.2.0 or newer.

So I had to check the fw on the probe itself.

```bash
lsusb -v -d 2e8a:000c | grep bcdDevice
```

`bcdDevice 1.01` means firmware 1.0.1.
Updated FW properly attached to the MCU.

## Keeping the bootloader was worth it

The obvious way to flash a bare-metal Rust binary is to take the whole 1 MB of
flash from address zero. Reading the flash first showed why that would be a
mistake here. The board arrives populated:

| Address | Contents |
| --- | --- |
| `0x00000000` | MBR |
| `0x00001000` | SoftDevice s140 |
| `0x00027000` | application slot |
| `0x000F4000` | UF2 bootloader |

Our binary is larger than the 4 KB MBR, so starting at zero would run into the
SoftDevice, which the `probe-rs` nRF52 flash algorithm refuses to overwrite. And
it would break the boot path into the UF2 bootloader for no gain, since the
application slot is 820 KB and this firmware needs single-digit kilobytes.

So the firmware lives at `0x27000` and nothing is erased. Both flashing routes
stay available: `probe-rs` over SWD, and double-tap RESET for UF2 drag and drop.
The reasoning at the time was that the UF2 route is a safety net if the two
hand-soldered SWD wires ever fail.

## Running from an offset needs VTOR

First flash, and the log line appeared, then an immediate HardFault. The stack
trace named external interrupt 17, which is RTC1, the Embassy time driver, and
the fault address was inside the MBR rather than inside our code.

Reset on a Cortex-M always fetches from address zero. Our vector table is at
`0x27000`, so unless VTOR is pointed at it, the core keeps dispatching interrupts
through the MBR's table and the first timer tick jumps into a SoftDevice that
was never enabled.

`cortex-m-rt` has a feature for exactly this:

```toml
cortex-m-rt = { version = "0.7", features = ["set-vtor"] }
```

The symptom is worth remembering, because it looks like a timer bug. One log line
comes out, proving the firmware runs, and then it dies a few microseconds later.
The cause is placement, not timing.

## The sensor hunt, and what I got wrong

Wiring the BMP280 pressure sensor was supposed to be the easy half of the block.
It took the rest of the session and never worked, and the way it failed is the
most useful thing in this entry.

Every diagnostic I wrote was wrong in a different way.

**Sweeping all 112 I2C addresses.** The nRF TWIM peripheral sticks after a
not-acknowledged address, so a full sweep is 111 nacks in a row and manufactures
the very failure it is meant to detect. Fix: rebuild the peripheral per probe,
and ask the two addresses the part actually uses instead of sweeping.

**Reading the line level against an internal pull-down.** This looks decisive.
It is not. The internal pull-down is about 13k, so a perfectly correct 10k
external pull-up divides to roughly 1.87 V, under the 2.31 V high threshold, and
reads low. A correct bus fails this test.

**Measuring rise time by polling.** Meant to replace the previous test with
something quantitative. Both lines returned zero polls, which I read as proof of
a working pull-up on each. An unconnected pin also reads high immediately, so
zero polls proved nothing at all.

Three plausible measurements, three wrong conclusions, each one sending me to
check hardware that was fine.

What finally cut through was not a better measurement. It was a question:
the board has an IMU on it already, shouldn't the scan find that?

It should not, because the onboard LSM6DS3TR-C is on its own bus. But that is
exactly what makes it a control. It is a known-good I2C device with a known
answer, reachable by the same code, on a bus no hand-soldered wire touches. If it
replies, the I2C code is sound and the silence elsewhere is hardware.

It replied, at `0x6a`, with `WHO_AM_I` reading `0x6a`. One test, half a second,
and the entire class of "maybe my firmware is wrong" was gone.

Two details had to be right for that to work, and either one alone leaves the
part completely silent. The IMU is powered through P1.08 rather than
permanently, and it draws its supply straight from that pin, so the pin needs
high drive on the high side, `OutputDrive::Standard0HighDrive1`. That is in the
board's device tree and in no pinout diagram.

The control test now runs at every boot. It costs 50 ms and answers "code or
hardware" before any other question gets asked.

As for the pressure sensor: the wires reach the module's pull-up resistors, 10k
measured end to end. It has 3.3 V across its own pins, CSB is high so it is in
I2C mode, and there is no short. Every link in the chain is individually
verified except the chip, and the chip never answers. Something on that
breadboard was getting warm earlier in the session. Block E waits for a
replacement.

## Result

SWD by hand, `probe-rs` flashing to the application slot, `defmt` logs over RTT,
Embassy running, LED blinking, and the onboard IMU answering over I2C.

<!-- Raw HTML, so MkDocs does not rewrite this path the way it does for markdown
     images. With directory URLs the page sits one level down, hence the ../ -->
<video src="../media/led_blinking.mp4" width="300" autoplay loop muted playsinline></video>

*Not much to look at, but every layer in the chain has to work for this to
happen: two hand-soldered wires, SWD, the flash algorithm writing to the
application slot, VTOR pointing at the right vector table, and the Embassy timer
actually ticking.*

The lesson I want to keep: when a measurement and a conclusion disagree, suspect
the measurement. And when you have a known-good part on the same code path, test
that first. It is not a clever debugging technique, it is just cheaper than being
clever.
