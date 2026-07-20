# Sip-and-Puff Mouse

An open-source assistive device: a mouse controlled by head movement (IMU on a
headband) and breath (sip/puff through a tube). It works as a standard HID
device over both USB and BLE (no drivers, plug and play), and is configured
from a companion app, with settings stored on the device.

Everything is open source: firmware, app, enclosure, BOM, and assembly guide, so
anyone can build one.

## Where to start

- [Conventions](conventions.md): how this repo works.
- [Architecture Decisions](adr/README.md): why the key choices were made.
- [Devlog](devlog/index.md): the build, step by step.

## Ground rules

1. Documentation grows with the code. These docs live in the repo from the
   first commit; decisions are recorded as ADRs.
2. Every milestone gets a devlog entry (text plus a short video/GIF).
3. Conventional commits, CI from the start.
4. Single repo: `firmware`, `app`, `shared`, `hardware`, `docs`.
5. No single-source parts; every BOM item has a documented substitute.
