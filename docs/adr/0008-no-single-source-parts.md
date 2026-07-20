# 8. No single-source parts

Status: Accepted
Date: 2026-07-20

## Context

The goal is that anyone can build this device, now and years from now. A part
that comes from a single shop or seller breaks that promise.

## Decision

No part in the BOM is single-source: each has a documented, widely available
substitute. In firmware, board- and sensor-specific code is isolated behind
traits and feature flags, so swapping a board or sensor is a one-module change.

## Consequences

Swapping the pressure sensor or moving to another nRF52840 board is small and
local. The "medical" parts are built from commodities (Luer-lock fittings,
syringe filters, catheters) that are sold everywhere. This constrains part
choices to ones with real alternatives.
