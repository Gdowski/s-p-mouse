# Sip-and-Puff Mouse

An open-source assistive device: a mouse controlled by head movement (IMU on a
headband) and breath (sip/puff through a tube).

## Vision

An open-source assistive device: a mouse controlled by head movement (IMU on a
headband) and breath (sip/puff through a tube). Works as a standard HID device
over both USB and BLE (no drivers, plug and play), configurable via a companion
app, with settings stored on the device.
Everything open source: firmware, app, enclosure, BOM, assembly guide, so that
anyone can build one.

## Hardware

- MCU: Seeed XIAO nRF52840 Sense (onboard LSM6DS3TR-C IMU)
- Pressure: GY-BMP280 in a sealed chamber

Full parts list with substitutes: [hardware/BOM.md](hardware/BOM.md).

## Repository layout

| Path         | Contents                                    |
| ------------ | ------------------------------------------- |
| `firmware/`  | Rust firmware for the nRF52840              |
| `app/`       | Companion configuration app                 |
| `shared/`    | Code shared by firmware and app (settings)  |
| `hardware/`  | BOM, enclosure sources, wiring              |
| `docs/`      | Documentation (MkDocs) and ADRs             |

## Documentation

Docs are built with MkDocs Material and published to GitHub Pages. Start with
[docs/index.md](docs/index.md), the conventions in
[docs/conventions.md](docs/conventions.md), and the architecture decisions in
[docs/adr/](docs/adr/).

## Licensing

| Area          | License                     |
| ------------- | --------------------------- |
| Code          | MIT OR Apache-2.0           |
| Hardware      | CERN-OHL-P-2.0              |
| Documentation | CC-BY-SA-4.0                |

See [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE),
[hardware/LICENSE](hardware/LICENSE), and [docs/LICENSE](docs/LICENSE).

## Status

Block 0 (project foundation) in progress. See the roadmap for the full plan.
