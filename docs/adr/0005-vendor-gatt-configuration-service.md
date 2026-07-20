# 5. Vendor GATT configuration service

Status: Accepted
Date: 2026-07-20

## Context

The mouse needs tuning: dead zone, sensitivity, sip/puff thresholds, button
mappings. Those settings have to be readable and writable from the companion
app, separately from the HID mouse interface.

## Decision

Expose a custom (vendor-specific) GATT service with its own 128-bit UUID for
configuration, alongside the standard HID service.

## Consequences

Settings and a live sensor preview travel over a channel we control, without
touching the HID interface. The exact characteristics and UUID are defined when
the service is built.
