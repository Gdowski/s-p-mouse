# Roadmap

The plan, block by block. Each block ends with a working result and a devlog
entry.

## Block 0: Foundation

- [x] Repo, structure, licenses, README
- [x] MkDocs + CI (docs deploy, firmware build/clippy/fmt)
- [x] Founding ADRs
- [x] Electronics bought (XIAO nRF52840 Sense, GY-BMP280)
- [ ] Buy pneumatic parts (tubing, PTFE filters, Luer/barb fittings, syringe, catheters)

## Block A: Toolchain and blink

- [ ] Solder headers and SWD wires, wire the BMP280
- [x] probe-rs flashing, defmt/RTT logs
- [x] Blink + async button on Embassy

## Block B: USB mouse

- [x] USB HID mouse moving the cursor from hardcoded input
- [x] One HID output layer both transports write to

## Block C: Head control

- [x] Read the IMU over I2C
- [x] Map head movement to cursor, mount-independent, calibrated once

## Block D: Steadiness and feel

- [x] Dead zone, set from resting movement measured on a head
- [ ] Sensitivity curve, so slow is precise and fast is fast
- [ ] Smoothing
- [ ] `Settings` struct in `shared`, serializable
- [ ] Track gyro bias continuously, using stillness detected from the accelerometer
- [ ] Clutch: freeze movement briefly so the head can be repositioned without the
      cursor following (deferred)
- [ ] Freeze on click, for the same reason the previous prototype did it: the act of
      clicking moves the head, and here the click is a breath, so it moves it more
      (deferred, but block E depends on it being accurate)

## Block E: Breath

- [ ] Build and leak-test the sensor chamber
- [ ] Read the BMP280, characterize the signal, document the pneumatic path
- [ ] Detect sip vs puff with hysteresis and auto-baseline
- [ ] Drag lock

Milestone: a complete wired mouse. Head steers, breath clicks, USB, no drivers.

## Block F: BLE

- [ ] Choose the BLE stack (ADR)
- [ ] BLE HID mouse with pairing/bonding
- [ ] Auto-switch: USB when plugged in, else BLE

## Block G: Configuration

- [ ] Settings protocol over a vendor GATT service
- [ ] Persist settings in flash, with schema versioning
- [ ] Verify the whole chain with a generic BLE app

## Block H: Companion app

- [ ] Choose the platform (ADR)
- [ ] Web app: connect, load, edit, save settings
- [ ] Calibration wizard with live signal preview

## Block I: Power budget

- [ ] Measure the baseline draw (PPK2)
- [ ] Optimize sleep, sampling, BLE intervals
- [ ] Document before/after and estimated battery life

## Block J: Open-source product

- [ ] Enclosure (headband mount, chamber, saliva trap, catheter mount)
- [ ] Assembly guide
- [ ] User documentation

## Block K: Quality of life

A design stage rather than a list of tasks, and deliberately late: what is worth
controlling is only obvious once the thing has been lived with. Earlier blocks build
mechanisms; this one decides which of them the wearer gets to steer, and adds the
comfort features that only matter in daily use.

Block G already persists settings with schema versioning, so this can add fields
without that being a migration crisis.

Candidates, to be argued about rather than assumed:

- [ ] Working area: confine the cursor to a region of the screen, or to one monitor
- [ ] Clutch and freeze-on-click, exposed: duration, and what triggers them
- [ ] Sensitivity curve, exposed: shape, not just a single speed number
- [ ] Dead zone, exposed, since resting movement differs from person to person
- [ ] Per-profile settings, for more than one wearer or more than one mounting
- [ ] Decide which behaviours stay fixed, because every exposed setting is also a
      way to misconfigure the device
