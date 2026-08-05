# 2. USB mouse

Date: 2026-08-05

The pressure sensor is dead and a replacement is not here yet, which turns out to
block exactly one block of the plan. Breath is block E. Everything else runs
without it, and the onboard IMU already answers, so a complete head-controlled
mouse is reachable with the parts on the desk. Block B first, because once USB
HID works, the IMU readings in block C have somewhere to go and you can see head
movement on screen instead of reading numbers in a log.

## One seam, two transports

Block B has two items and the second one is the one that matters in a year:
a single HID output layer both transports write to.

The device has to be a mouse over USB when plugged in and over BLE otherwise.
Written carelessly, that means every input source knows about both transports, and
adding BLE means touching the head-tracking code, the breath code, and whatever
comes after. So the transports and the input sources never meet. There is a queue
between them:

```rust
pub struct MouseUpdate {
    pub dx: i8,
    pub dy: i8,
    pub wheel: i8,
    pub buttons: u8,
}
```

Input sources call `hid::send`. Whichever transport is active calls
`hid::receive`. Block F adds a consumer and changes no producer.

A queue rather than a latest-value signal, because pointer movement is a stream
of deltas and a dropped delta is lost distance. But deliberately a short queue,
eight deep, so that a stalled transport blocks the producers instead of banking
motion. That distinction showed up immediately: while USB was not enumerating,
the demo movement task filled the queue and stopped. With an unbounded queue it
would have banked several seconds of movement and replayed it as one jump the
moment a host appeared.

## Two things that stop USB and look like something else

`USBD` on the nRF52840 is clocked from the 32 MHz crystal. Embassy defaults to
the internal oscillator, sensibly, because plenty of boards have no crystal. On
that default the device does not appear at all, which reads as a cable fault or a
bad descriptor rather than a clock configuration:

```rust
let mut config = Config::default();
config.hfclk_source = HfclkSource::ExternalXtal;
```

VBUS detection needs its own interrupt bound, `CLOCK_POWER`, alongside `USBD`.
Miss it and the stack waits forever for a bus it cannot see.

## Boot protocol, on purpose

The HID interface declares the boot subclass and the mouse boot protocol. That
makes the device work before any operating system driver loads: BIOS and UEFI
menus, bootloaders, login screens.

For a general-purpose mouse that is a nicety. For an assistive device it is the
point. A mouse that only works once you are logged in is not much use to someone
who cannot use another mouse to log in.

## The cable

First flash, and nothing. The firmware said it was ready:

```
[INFO] usb stack running, waiting for a host
```

and never said the other line:

```
[INFO] hid endpoint configured by the host
```

Those two log lines exist precisely to separate these cases, because a
charge-only cable and a broken descriptor produce identical silence otherwise.
The first line proves the device was built and the descriptors are in place. The
second only arrives when a real host has enumerated and configured the endpoint.

The first without the second means the host never saw us. `lsusb` had no XIAO on
it at all, not even the UF2 bootloader, which pointed at the cable rather than
the firmware. It was a charge-only USB-C cable. New cable, and the cursor traced
its two laps.

The demo movement is finite on purpose. The board is plugged into the machine I
am working on, and a pointer that never stops moving makes that machine unusable.

## Result

```
idVendor    0x1209    iManufacturer  s-p-mouse
idProduct   0x0001    iProduct       Sip-and-Puff Mouse
bInterfaceClass       3  Human Interface Device
bInterfaceSubClass    1  Boot Interface Subclass
bInterfaceProtocol    2  Mouse
wMaxPacketSize   0x0008     bInterval  8
```

`bInterval 8` is 125 Hz, smooth for pointer motion without being wasteful. The
ids are pid.codes `0x1209:0x0001`, their test product id, which needs replacing
with a real one before this goes to anyone.

![The cursor tracing a square, driven by hardcoded movement in the firmware.](media/mouse_moving.gif)

*Two laps of a square, then it stops and hands the pointer back. A square is a
deliberately unmistakable shape: drift or a stuck axis would not return to where
it started.*

Next: read the IMU axes and put them where `demo_input` is now. One warning to
myself, since it is the same shape as the two traps above. The LSM6DS3TR-C powers
up with both sensors disabled and an output data rate of zero. `WHO_AM_I` answers
correctly and every axis reads zero, which looks like a dead part. `CTRL1_XL` and
`CTRL2_G` have to be written first.
