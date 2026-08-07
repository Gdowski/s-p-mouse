# shared

The arithmetic that decides how the pointer moves, in a crate that builds for the
device and for a desk.

That second part is the point. The pipeline from head rate to pointer movement is pure
arithmetic over a stream of samples, so a recorded session is a complete test input,
and every constant in it had to be chosen from one: a bench measures the part, while
the constants describe a person. Bench gyro noise is 0.03 deg/s, and a wearer holding
still produces 0.35 to 0.51 deg/s rms.

Keeping it here rather than in the firmware means the tool that picks those constants
runs the same code the device runs, instead of a transcription of it that agrees until
one day it quietly does not. See
[ADR 12](../docs/adr/0012-pointer-maths-in-a-host-testable-crate.md).

## What is in it

| | |
| --- | --- |
| `head` | The two learned directions and the projection onto them |
| `pointer` | Filter, dead zone, curve, sub-unit remainder |
| `settings` | Every number that decides the feel, and the curve itself |
| `vec3` | Vector helpers the firmware's calibration shares |
| `capture` | Reading a recorded session, host side only |

The firmware depends on this with `default-features = false`, which is what keeps it
`no_std` there. With the default `std` feature it also knows how to load a capture.

## Replaying a session

```sh
cargo test                              # including the capture, replayed end to end
cargo run --example replay              # what the settings do, against block C
cargo run --example replay -- --sweep   # the grids the defaults came out of
cargo run --example session             # what the recording itself contains
```

`replay` drives `shared::Pointer` itself. It is the derivation of every constant in
`Settings::default`, and the reasoning behind each of them is in
[ADR 11](../docs/adr/0011-shaped-response-and-speed-adaptive-smoothing.md).

`session` asks the other question: not how the pointer behaves, but what the head and
the sensor did. Bias drift against die temperature, how slowly and for how long a
rotation can be sustained, and how long each point-and-hold took to settle. Those are
what the remaining block D decisions turn on, and none of them are in the block C
capture.

Both take a path, and default to the capture the current constants came from. Recording
a new one is on the firmware side: build with `--features record-imu` and run
`firmware/tools/capture.py`.

## Later

The companion app will read and write these settings, which is the other reason this
crate is not inside the firmware. Serialization waits for block G, where the wire
format is decided by what fits in a GATT write.
