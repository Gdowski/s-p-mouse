# 6. Web Bluetooth companion app

Status: Accepted
Date: 2026-07-20

## Context

The people configuring this device are users and their caregivers, not
developers. Installing software is a real barrier. The settings live behind a
BLE service, so the app needs BLE access.

## Decision

Build the companion app as a website using Web Bluetooth. No install: open a
page and connect.

## Consequences

Lowest barrier to configure and calibrate the device. Web Bluetooth is limited
to Chromium browsers (Chrome, Edge), which we accept. A native app remains a
fallback if that limit becomes a problem.
