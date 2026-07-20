# 7. BMP280 reference pressure sensor

Status: Accepted
Date: 2026-07-20

## Context

We detect sips and puffs by pressure. The sensor sits in a small sealed chamber
with no airflow, so we measure how much pressure deviates from a resting
baseline, not an absolute value. A breath is roughly plus or minus 10-30 hPa.

## Decision

Use the BMP280, an absolute pressure sensor, as the reference sensor.

## Consequences

Its 300-1100 hPa range with about 0.01 hPa resolution leaves huge headroom for
a plus/minus 30 hPa signal. It is cheap and available everywhere. It is
temperature-sensitive, so the baseline is tracked with a slow moving average.
Alternatives were the MPXV7002DP (expensive, legacy) and the XGZP6897D (single
source); the XGZP stays documented as a barbed-port option that needs no DIY
chamber. This choice is checked by measurement before it is relied on.
