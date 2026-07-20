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
- [ ] probe-rs flashing, defmt/RTT logs
- [ ] Blink + async button on Embassy

## Block B: USB mouse

- [ ] USB HID mouse moving the cursor from hardcoded input
- [ ] One HID output layer both transports write to

## Block C: Head control

- [ ] Read the IMU over I2C
- [ ] Map head movement to cursor (raw, drifts)

## Block D: Sensor fusion

- [ ] Fuse gyro + accel to kill drift
- [ ] Dead zone, sensitivity curve, smoothing, recenter
- [ ] `Settings` struct in `shared`, serializable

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
