# 12. Pointer maths in a host-testable crate

Status: Accepted
Date: 2026-08-05

## Context

The pipeline from head rate to pointer movement is pure arithmetic over a stream of
samples. It needs no hardware, and every constant in it has to be chosen by replaying
a recorded session, because a bench measures the part while the constants describe a
person. Over ten minutes with the board on a desk the gyroscope moves 0.10 deg/s rms;
the same measure on a wearer holding still is 0.43.

Block C did that replaying in Python, in `firmware/tools/analyse.py`, against a
transcription of the firmware's arithmetic. That was fine for deriving two direction
vectors, which are a property of the data rather than of the code. It stops being fine
the moment the thing being tuned is the code's own behaviour, because then the tool is
measuring a second implementation and reporting the numbers as if they described the
first. Nothing would announce the day the two drifted apart.

The firmware crate cannot be tested on a host: it is `no_std`, `no_main`, and linked
against a device memory map.

## Decision

The arithmetic that decides how the pointer moves lives in a `shared` crate that
builds for both targets. The firmware depends on it with `default-features = false`,
which is what keeps it `no_std` there; with the default `std` feature it additionally
knows how to load a capture, which is what the tests and the two examples use.

What moves in: the head frame and its projection, the pointer pipeline, the smoother,
and the `Settings` that parameterise them. What stays in the firmware: the I2C driver,
the USB stack, and the calibration prompts, none of which can be tested without the
hardware anyway.

`shared/examples/replay.rs` drives `shared::Pointer`, the same type the firmware
drives. It is the derivation of every constant in `Settings::default`, and `--sweep`
prints the grids each of them came out of. `shared/examples/session.rs` answers the
other half: not what the pointer does, but what the head and the sensor did, which is
where bias drift, sustained slow movement and settling on a target get measured.

## Consequences

The numbers quoted in documentation and in ADR 11 are produced by the code that runs
on the device, so a claim about the firmware's behaviour cannot be true of the tool and
false of the device.

Changes to the feel are testable in seconds against three minutes of real head
movement, with no headband and no neck involved, and the unit tests cover the cases a
capture does not contain: saturation, a zero calibration, monotonicity of the curve.

The repository now has two Rust crates rather than one, and CI has to build both. They
are deliberately not a workspace: the firmware's `.cargo/config.toml` pins a default
target and passes linker scripts, and a workspace would apply that to host builds.

`analyse.py` stays where it is. It answers a different question, namely which two
direction vectors a capture implies, and it does so by two independent estimators whose
comparison is worth keeping reproducible. It is not in the business of predicting what
the firmware will do.

The `Settings` struct exists but is not yet serializable. The wire format is block G's
decision, and inventing one early would mean choosing it without the constraint that
actually matters, which is what fits in a GATT write.
