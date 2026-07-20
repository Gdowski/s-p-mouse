# 3. Embassy async executor

Status: Accepted
Date: 2026-07-20

## Context

The firmware runs several things at once: reading the IMU, reading the pressure
sensor, sending HID reports, and handling BLE. A single superloop makes timing
and back-pressure between these awkward.

## Decision

Use Embassy as the async runtime, with its nRF HAL.

## Consequences

Each job is an independent async task instead of hand-managed state in one loop.
Embassy has good nRF examples and integrates with the tooling we use. We depend
on a fast-moving ecosystem and pin versions to stay reproducible.
