#!/usr/bin/env python3
"""Capture a labelled IMU session while guiding the wearer through a protocol.

Run this instead of `cargo run`, against a build with the `record-imu` feature:

    cargo build --release --features record-imu
    python3 tools/capture.py captures/mount-b.csv                  # the default
    python3 tools/capture.py captures/frame.csv --protocol frame
    python3 tools/capture.py captures/bench.csv --protocol bench

Why the target moves rather than the prompt just saying "turn right": following a
mark is far more repeatable than performing an instruction, the motion comes out
smooth instead of jerky, and this script knows where the mark was at every instant.
That last part is the useful one. It means every sample is stored next to the
movement it was supposed to be, which is the ground truth a mechanical rig would
otherwise be needed for.

The device knows nothing about any of this. It streams raw counts and a sample
counter; the schedule lives here, so changing the protocol never needs a reflash.

## The counter, not the clock

Two columns look like time and only one of them is. `t` is when this script received
a line, and RTT delivers them in bursts: measured on `mount-b.csv`, the median gap
between arrivals is under a thousandth of a millisecond while the 99th percentile is
122 ms, for samples the device produced at a steady rate. `index` is the device's own
counter, which says exactly which samples exist and which are missing, and it is what
the analysis rebuilds its clock from.

One consequence is worth knowing. Phase labels and target positions are attached when
a line arrives, so they carry this script's lag with them. That puts a ceiling on how
well any algorithm can be made to look, and it belongs to the recording rather than to
the algorithm.
"""

import argparse
import csv
import math
import queue
import random
import re
import shutil
import signal
import subprocess
import sys
import threading
import time

RAW = re.compile(
    r"RAW\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)"
)
ANSI = re.compile(r"\x1b\[[0-9;]*m")

DEFAULT_ELF = "target/thumbv7em-none-eabihf/release/firmware"
CHIP = "nRF52840_xxAA"

# Two cycles over a ten second phase is a comfortable pace to track.
CYCLES_PER_PHASE = 2.0

# How long the mark stays put in the point-and-hold phase.
HOLD_SECONDS = 3.0

# Fixed, so the protocol produces the same target sequence every time it is run. A
# session that cannot be repeated is not a measurement.
HOLD_SEED = 20260806

# Consecutive marks are at least this far apart, in normalised units, so every jump is
# a real movement rather than a twitch.
HOLD_MIN_JUMP = 0.6

# Sinusoidal rather than a triangle sweep: the ends of a triangle are a velocity
# step, which shows up as a spike the head cannot actually follow. A sine keeps the
# angular rate continuous, so the recording contains movement a neck can produce.
FRAME_PHASES = [
    ("still", 3.0, "Sit still and look straight ahead", None),
    ("yaw", 10.0, "Follow the dot with your head, keep your eyes on it", "x"),
    ("pause-1", 2.0, "Back to centre", None),
    ("pitch", 10.0, "Follow the dot with your head", "y"),
    ("pause-2", 2.0, "Back to centre", None),
    ("diagonal", 8.0, "Follow the dot, it moves both ways at once", "xy"),
]

# The block D protocol. Ordered so that stopping early still leaves something usable:
# the head frame is derived by the end of the diagonal, and everything after it answers
# a separate question.
#
# `still` is thirty seconds rather than three because breathing is around a quarter of
# a hertz, so the three second version contained less than one breath. Every resting
# figure quoted so far rests on about 1.5 seconds of settled data, which is not enough
# to characterise what it claims to.
#
# `creep` is the case that decides whether gyro bias can be tracked continuously. A
# slow sustained rotation and a drifting bias look identical to a gyroscope, and the
# accelerometer cannot break the tie for yaw, because turning your head is rotation
# about gravity and leaves the gravity vector exactly where it was. What does break the
# tie is that a neck runs out of travel and a bias does not, so the question is how
# long a person can keep a slow rotation going, and how slow it can be. That is what
# this measures.
#
# `hold` produces the profile that judges the curve and the smoothing: a step to a
# mark, then a settle. Holding on a target is where a wearer finds out whether the
# pointer is steady, and it also gives the many short stillnesses a bias tracker would
# have to work from.
STEADY_PHASES = [
    ("still", 30.0, "Sit still and look straight ahead. Breathe normally", None),
    ("yaw", 10.0, "Follow the dot with your head, keep your eyes on it", "x"),
    ("pause-1", 2.0, "Back to centre", None),
    ("pitch", 10.0, "Follow the dot with your head", "y"),
    ("pause-2", 2.0, "Back to centre", None),
    ("diagonal", 8.0, "Follow the dot, it moves both ways at once", "xy"),
    ("pause-3", 3.0, "Back to centre", None),
    ("creep-yaw", 15.0, "Turn as SLOWLY as you can, to the right, until the neck runs out", None),
    ("pause-4", 3.0, "Back to centre", None),
    ("creep-pitch", 15.0, "Tilt as SLOWLY as you can, down, until the neck runs out", None),
    ("pause-5", 3.0, "Back to centre", None),
    ("hold", 45.0, "Point your head at the mark. Hold it until the mark moves", "hold"),
    ("still-warm", 30.0, "Sit still again, the same as at the start", None),
]

# No wearer and no prompts: the board sits on the desk from cold while it warms up. The
# only question is what the gyroscope's own bias does over ten minutes, which is the
# thing every startup calibration takes a single snapshot of.
BENCH_PHASES = [
    ("still", 600.0, "Board on the desk. Do not touch it", None),
]

PROTOCOLS = {"steady": STEADY_PHASES, "frame": FRAME_PHASES, "bench": BENCH_PHASES}


def hold_targets(count):
    """The point-and-hold sequence, deterministic given the seed."""
    rng = random.Random(HOLD_SEED)
    marks = [(0.0, 0.0)]
    while len(marks) <= count:
        x, y = rng.uniform(-0.9, 0.9), rng.uniform(-0.9, 0.9)
        px, py = marks[-1]
        if math.hypot(x - px, y - py) >= HOLD_MIN_JUMP:
            marks.append((x, y))
    return marks[1:]


def target_position(axis, elapsed, duration, marks):
    """Normalised target in [-1, 1] per axis. Centre is (0, 0)."""
    if axis is None:
        return 0.0, 0.0

    if axis == "hold":
        return marks[min(int(elapsed / HOLD_SECONDS), len(marks) - 1)]

    phase = 2.0 * math.pi * CYCLES_PER_PHASE * elapsed / duration
    swing = math.sin(phase)
    if axis == "x":
        return swing, 0.0
    if axis == "y":
        return 0.0, swing
    # Quarter-cycle apart, so the two axes are not simply proportional. A pure
    # diagonal would be indistinguishable from a single tilted axis, which is the
    # very thing the recording is meant to expose.
    return swing, math.sin(phase + math.pi / 2.0)


def render(name, prompt, tx, ty, remaining, temp_c):
    cols, rows = shutil.get_terminal_size((80, 24))
    field_w = max(20, cols - 4)
    field_h = max(7, min(rows - 8, 17))

    col = int((tx + 1.0) / 2.0 * (field_w - 1))
    row = int((ty + 1.0) / 2.0 * (field_h - 1))

    out = ["\x1b[H\x1b[2J"]
    out.append(f"  {prompt}\n")
    status = f"  phase {name}, {remaining:5.1f} s left"
    if temp_c is not None:
        status += f", sensor {temp_c:4.1f} C"
    out.append(status + "\n\n")
    for r in range(field_h):
        line = []
        for c in range(field_w):
            if r == row and c == col:
                line.append("\x1b[1;32m@\x1b[0m")
            elif r == field_h // 2 and c == field_w // 2:
                line.append("\x1b[2m+\x1b[0m")
            elif r == field_h // 2 or c == field_w // 2:
                line.append("\x1b[2m.\x1b[0m")
            else:
                line.append(" ")
        out.append("  " + "".join(line) + "\n")
    out.append("\n  ctrl-c to stop early, whatever was captured is kept\n")
    sys.stdout.write("".join(out))
    sys.stdout.flush()


def reader(proc, sink):
    for line in proc.stdout:
        m = RAW.search(ANSI.sub("", line))
        if m:
            sink.put((time.monotonic(), [int(g) for g in m.groups()]))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("output")
    ap.add_argument("--protocol", choices=sorted(PROTOCOLS), default="steady")
    ap.add_argument("--elf", default=DEFAULT_ELF)
    ap.add_argument("--chip", default=CHIP)
    args = ap.parse_args()

    phases = PROTOCOLS[args.protocol]
    total = sum(duration for _, duration, _, _ in phases)

    hold_seconds = max((d for _, d, _, a in phases if a == "hold"), default=0.0)
    marks = hold_targets(int(hold_seconds / HOLD_SECONDS) + 2) if hold_seconds else []

    print(f"protocol {args.protocol}: {len(phases)} phases, {total / 60.0:.1f} minutes")

    proc = subprocess.Popen(
        ["probe-rs", "run", "--chip", args.chip, args.elf],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        bufsize=1,
    )

    sink = queue.Queue()
    threading.Thread(target=reader, args=(proc, sink), daemon=True).start()

    # Wait for the stream to actually start before prompting anyone to move.
    print("waiting for samples from the device...")
    deadline = time.monotonic() + 15.0
    while sink.empty():
        if time.monotonic() > deadline:
            proc.terminate()
            sys.exit(
                "no samples arrived. Is this a --features record-imu build, and is it "
                "current? The RAW line gained a temperature field, so an older build "
                "will not match."
            )
        if proc.poll() is not None:
            sys.exit("probe-rs exited: check the SWD connection")
        time.sleep(0.1)

    rows = []
    interrupted = False
    temp_c = None

    def on_sigint(*_):
        nonlocal interrupted
        interrupted = True

    signal.signal(signal.SIGINT, on_sigint)

    started = time.monotonic()
    try:
        for name, duration, prompt, axis in phases:
            phase_start = time.monotonic()
            while True:
                now = time.monotonic()
                elapsed = now - phase_start
                if elapsed >= duration or interrupted:
                    break

                tx, ty = target_position(axis, elapsed, duration, marks)
                render(name, prompt, tx, ty, duration - elapsed, temp_c)

                # Everything queued since the last frame belongs to this target
                # position, to within one frame.
                while True:
                    try:
                        stamp, vals = sink.get_nowait()
                    except queue.Empty:
                        break
                    temp_c = vals[1] / 100.0
                    rows.append(
                        [round(stamp - started, 4)]
                        + vals
                        + [name, round(tx, 4), round(ty, 4)]
                    )

                time.sleep(1.0 / 30.0)
            if interrupted:
                break
    finally:
        proc.terminate()
        sys.stdout.write("\x1b[H\x1b[2J")

    with open(args.output, "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(
            [
                "t",
                "index",
                "temp_centi_c",
                "gx",
                "gy",
                "gz",
                "ax",
                "ay",
                "az",
                "phase",
                "target_x",
                "target_y",
            ]
        )
        w.writerows(rows)

    print(f"wrote {len(rows)} samples to {args.output}")
    if rows:
        span = rows[-1][0] - rows[0][0]
        if span > 0:
            print(f"effective rate: {len(rows) / span:.0f} Hz")
        print(
            f"sensor {rows[0][2] / 100.0:.1f} C at the start, "
            f"{rows[-1][2] / 100.0:.1f} C at the end"
        )
        seen = []
        for r in rows:
            if not seen or seen[-1] != r[9]:
                seen.append(r[9])
        print("phases captured:", ", ".join(seen))
    if interrupted:
        print("stopped early")


if __name__ == "__main__":
    main()
