#!/usr/bin/env python3
"""Capture a labelled IMU session while guiding the wearer with a moving target.

Run this instead of `cargo run`, against a build with the `record-imu` feature:

    cargo build --release --features record-imu
    python3 tools/capture.py captures/mount-a.csv

Why the target moves rather than the prompt just saying "turn right": following a
mark is far more repeatable than performing an instruction, the motion comes out
smooth instead of jerky, and this script knows where the mark was at every instant.
That last part is the useful one. It means every sample is stored next to the
movement it was supposed to be, which is the ground truth a mechanical rig would
otherwise be needed for.

The device knows nothing about any of this. It streams raw counts; the schedule
lives here, so changing the sequence never needs a reflash.
"""

import argparse
import csv
import math
import queue
import re
import shutil
import signal
import subprocess
import sys
import threading
import time

RAW = re.compile(r"RAW\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)\s+(-?\d+)")
ANSI = re.compile(r"\x1b\[[0-9;]*m")

DEFAULT_ELF = "target/thumbv7em-none-eabihf/release/firmware"
CHIP = "nRF52840_xxAA"

# Sinusoidal rather than a triangle sweep: the ends of a triangle are a velocity
# step, which shows up as a spike the head cannot actually follow. A sine keeps the
# angular rate continuous, so the recording contains movement a neck can produce.
PHASES = [
    ("still", 3.0, "Sit still and look straight ahead", None),
    ("yaw", 10.0, "Follow the dot with your head, keep your eyes on it", "x"),
    ("pause-1", 2.0, "Back to centre", None),
    ("pitch", 10.0, "Follow the dot with your head", "y"),
    ("pause-2", 2.0, "Back to centre", None),
    ("diagonal", 8.0, "Follow the dot, it moves both ways at once", "xy"),
]

# Two cycles over a ten second phase is a comfortable pace to track.
CYCLES_PER_PHASE = 2.0


def target_position(axis, elapsed, duration):
    """Normalised target in [-1, 1] per axis. Centre is (0, 0)."""
    if axis is None:
        return 0.0, 0.0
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


def render(name, prompt, tx, ty, remaining):
    cols, rows = shutil.get_terminal_size((80, 24))
    field_w = max(20, cols - 4)
    field_h = max(7, min(rows - 8, 17))

    col = int((tx + 1.0) / 2.0 * (field_w - 1))
    row = int((ty + 1.0) / 2.0 * (field_h - 1))

    out = ["\x1b[H\x1b[2J"]
    out.append(f"  {prompt}\n")
    out.append(f"  phase {name}, {remaining:4.1f} s left\n\n")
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
    ap.add_argument("--elf", default=DEFAULT_ELF)
    ap.add_argument("--chip", default=CHIP)
    args = ap.parse_args()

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
            sys.exit("no samples arrived: is this a --features record-imu build?")
        if proc.poll() is not None:
            sys.exit("probe-rs exited: check the SWD connection")
        time.sleep(0.1)

    rows = []
    interrupted = False

    def on_sigint(*_):
        nonlocal interrupted
        interrupted = True

    signal.signal(signal.SIGINT, on_sigint)

    started = time.monotonic()
    try:
        for name, duration, prompt, axis in PHASES:
            phase_start = time.monotonic()
            while True:
                now = time.monotonic()
                elapsed = now - phase_start
                if elapsed >= duration or interrupted:
                    break

                tx, ty = target_position(axis, elapsed, duration)
                render(name, prompt, tx, ty, duration - elapsed)

                # Everything queued since the last frame belongs to this target
                # position, to within one frame.
                while True:
                    try:
                        stamp, vals = sink.get_nowait()
                    except queue.Empty:
                        break
                    rows.append(
                        [round(stamp - started, 4)] + vals + [name, round(tx, 4), round(ty, 4)]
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
            ["t", "index", "gx", "gy", "gz", "ax", "ay", "az", "phase", "target_x", "target_y"]
        )
        w.writerows(rows)

    print(f"wrote {len(rows)} samples to {args.output}")
    if rows:
        span = rows[-1][0] - rows[0][0]
        if span > 0:
            print(f"effective rate: {len(rows) / span:.0f} Hz")
        seen = []
        for r in rows:
            if not seen or seen[-1] != r[8]:
                seen.append(r[8])
        print("phases captured:", ", ".join(seen))
    if interrupted:
        print("stopped early")


if __name__ == "__main__":
    main()
