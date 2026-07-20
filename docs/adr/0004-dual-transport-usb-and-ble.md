# 4. Dual transport (USB + BLE)

Status: Accepted
Date: 2026-07-20

## Context

Users need the mouse to work plugged in and wireless. Wired is reliable and
charges the battery; wireless is what most people will use day to day.

## Decision

Support both USB HID and BLE HID from the same firmware. When USB is connected,
use it (and charge); otherwise use BLE.

## Consequences

The sensor pipeline writes HID reports to one interface that either transport
implements, so switching transport does not touch the pipeline. This shapes the
firmware structure early. The concrete BLE stack is chosen in its own ADR.
