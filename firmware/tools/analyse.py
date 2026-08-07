#!/usr/bin/env python3
"""Derive the head mapping from a capture, and score it on data it did not see.

    python3 tools/analyse.py captures/mount-b.csv

Two estimators are compared, because they answer slightly different questions.

`corr` is the one the firmware currently implements: cross-correlate the gyro with
the known stimulus velocity to get a direction per axis, then make pitch
perpendicular to yaw. It only ever yields a direction, so the sensitivity stays a
guess. It is also immune to a wrong bias, since the stimulus velocity averages to
zero and takes any constant offset with it.

`lsq` fits both directions at once by least squares against the stimulus velocity.
No axis is privileged, so there is nothing to orthogonalise, and because it fits
magnitude as well as direction it hands back a calibrated gain: the projection
predicts wanted cursor velocity in screen widths per second instead of needing a
scale constant picked by hand.

Both are then scored on a phase they were not fitted on, which is the only number
worth trusting.
"""

import argparse
import csv
import math

GYRO_MDPS_PER_COUNT = 8.75
ACCEL_MG_PER_COUNT = 0.061

# Must match tools/capture.py.
CYCLES_PER_PHASE = 2.0
PHASE_SECONDS = {"yaw": 10.0, "pitch": 10.0, "diagonal": 8.0}

# The first part of the still phase is someone settling into position, not
# stillness. Measured over a shorter window it is worth several deg/s.
SETTLE_FRACTION = 0.5


def load(path):
    with open(path) as f:
        return list(csv.DictReader(f))


def gyro(row):
    return [
        int(row["gx"]) * GYRO_MDPS_PER_COUNT,
        int(row["gy"]) * GYRO_MDPS_PER_COUNT,
        int(row["gz"]) * GYRO_MDPS_PER_COUNT,
    ]


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def norm(v):
    m = math.sqrt(dot(v, v))
    return [x / m for x in v] if m else [0.0, 0.0, 0.0]


def corrcoef(a, b):
    n = len(a)
    if n < 2:
        return 0.0
    ma, mb = sum(a) / n, sum(b) / n
    va = sum((x - ma) ** 2 for x in a)
    vb = sum((x - mb) ** 2 for x in b)
    if va == 0 or vb == 0:
        return 0.0
    return sum((a[i] - ma) * (b[i] - mb) for i in range(n)) / math.sqrt(va * vb)


def solve3(m, rhs):
    """Gaussian elimination with partial pivoting on a 3x3."""
    a = [row[:] + [rhs[i]] for i, row in enumerate(m)]
    for col in range(3):
        piv = max(range(col, 3), key=lambda r: abs(a[r][col]))
        if abs(a[piv][col]) < 1e-12:
            return None
        a[col], a[piv] = a[piv], a[col]
        for r in range(3):
            if r == col:
                continue
            f = a[r][col] / a[col][col]
            for c in range(col, 4):
                a[r][c] -= f * a[col][c]
    return [a[i][3] / a[i][i] for i in range(3)]


def sample_period(rows):
    """Seconds per sample, measured from the file rather than assumed.

    The `t` column is when a line reached the host, and RTT delivers them in bursts:
    the median gap between arrivals here is under a tenth of a millisecond while the
    99th percentile is 119 ms, for samples the device produced at a steady rate. The
    device's own counter is the reliable clock, and the total span is what calibrates
    it. On this capture that gives 11.6 ms per sample against a nominal 10.
    """
    if len(rows) < 2:
        return 0.01
    ticks = int(rows[-1]["index"]) - int(rows[0]["index"])
    if ticks <= 0:
        return 0.01
    return (float(rows[-1]["t"]) - float(rows[0]["t"])) / ticks


def phase_samples(rows, name, bias, period=None):
    """Gyro with bias removed, paired with the stimulus velocity it should match.

    The velocity comes from the analytic stimulus rather than differentiating the
    recorded target, because the target is only refreshed per rendered frame while
    samples arrive faster, so a numerical derivative is full of zeros and steps.

    Elapsed time within a phase comes from the sample counter, not from the arrival
    time. Using arrival times misplaces each sample on the stimulus by as much as the
    burst gap, which on a stimulus swinging twice in ten seconds is several degrees of
    phase error, and that error goes straight into the fitted direction.
    """
    sel = [r for r in rows if r["phase"] == name]
    if not sel:
        return []
    duration = PHASE_SECONDS[name]
    w = 2.0 * math.pi * CYCLES_PER_PHASE / duration
    if period is None:
        period = sample_period(rows)
    origin = int(sel[0]["index"])
    out = []
    for r in sel:
        e = (int(r["index"]) - origin) * period
        g = gyro(r)
        g = [g[i] - bias[i] for i in range(3)]
        if name == "yaw":
            vx, vy = math.cos(w * e) * w, 0.0
        elif name == "pitch":
            vx, vy = 0.0, math.cos(w * e) * w
        else:
            vx, vy = math.cos(w * e) * w, math.cos(w * e + math.pi / 2.0) * w
        out.append((g, vx, vy))
    return out


def fit_corr(samples):
    """Direction per axis by cross-correlation, then Gram-Schmidt."""
    accx = [0.0] * 3
    accy = [0.0] * 3
    for g, vx, vy in samples:
        for k in range(3):
            accx[k] += g[k] * vx
            accy[k] += g[k] * vy
    yaw = norm(accx)
    pitch_raw = norm(accy)
    overlap = dot(pitch_raw, yaw)
    pitch = norm([pitch_raw[i] - overlap * yaw[i] for i in range(3)])
    return yaw, pitch, overlap


def fit_lsq(samples):
    """Both directions at once, by least squares. Returns unnormalised vectors."""
    gram = [[0.0] * 3 for _ in range(3)]
    rx = [0.0] * 3
    ry = [0.0] * 3
    for g, vx, vy in samples:
        for i in range(3):
            rx[i] += g[i] * vx
            ry[i] += g[i] * vy
            for j in range(3):
                gram[i][j] += g[i] * g[j]
    return solve3(gram, rx), solve3(gram, ry)


def score(name, yaw, pitch, samples):
    py = [dot(g, yaw) for g, _, _ in samples]
    pp = [dot(g, pitch) for g, _, _ in samples]
    vx = [v for _, v, _ in samples]
    vy = [v for _, _, v in samples]
    print(f"    on {name}:")
    print(
        "      yaw channel    wanted %+.2f   leaked %+.2f"
        % (corrcoef(py, vx), corrcoef(py, vy))
    )
    print(
        "      pitch channel  wanted %+.2f   leaked %+.2f"
        % (corrcoef(pp, vy), corrcoef(pp, vx))
    )


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("capture")
    args = ap.parse_args()
    rows = load(args.capture)

    still = [r for r in rows if r["phase"] == "still"]
    settled = still[int(len(still) * SETTLE_FRACTION) :]
    bias = [sum(gyro(r)[i] for r in settled) / len(settled) for i in range(3)]

    print("bias, from the settled part of the still phase")
    print("  mdps        %+8.0f %+8.0f %+8.0f" % tuple(bias))

    print("\nhow much a head moves when its owner is holding still")
    for label, seg in (("settling", still[: len(settled)]), ("settled", settled)):
        dev = [
            max(abs(gyro(r)[i] - bias[i]) for r in seg) for i in range(3)
        ]
        rms = [
            math.sqrt(sum((gyro(r)[i] - bias[i]) ** 2 for r in seg) / len(seg))
            for i in range(3)
        ]
        print("  %-9s peak mdps %7.0f %7.0f %7.0f   rms %6.0f %6.0f %6.0f"
              % (label, *dev, *rms))

    grav = [
        sum(int(r[a]) for r in settled) / len(settled) * ACCEL_MG_PER_COUNT
        for a in ("ax", "ay", "az")
    ]
    print("\ngravity, which says how the board is mounted")
    print("  mg          %+8.0f %+8.0f %+8.0f" % tuple(grav))

    # Independent physical check, free of any stimulus: turning your head is
    # rotation about the vertical, and the accelerometer says where vertical is.
    # The learned yaw direction and the gravity vector should be the same axis.
    train = phase_samples(rows, "yaw", bias) + phase_samples(rows, "pitch", bias)
    diag = phase_samples(rows, "diagonal", bias)

    print("\nhow well the head tracked the target")
    for nm in ("yaw", "pitch", "diagonal"):
        s = phase_samples(rows, nm, bias)
        if not s:
            continue
        y, p, _ = fit_corr(s)
        which = p if nm == "pitch" else y
        v = [vy if nm == "pitch" else vx for _, vx, vy in s]
        print("  %-9s %+.2f" % (nm, corrcoef([dot(g, which) for g, _, _ in s], v)))

    print("\n--- corr: fitted on the yaw and pitch phases ---")
    yaw_c, pitch_c, overlap = fit_corr(train)
    print("  yaw   %+.3f %+.3f %+.3f" % tuple(yaw_c))
    print("  pitch %+.3f %+.3f %+.3f" % tuple(pitch_c))
    print("  raw overlap before orthogonalising: %+.1f%% (%.0f deg apart)"
          % (overlap * 100, math.degrees(math.acos(min(1, abs(overlap))))))
    up = norm(grav)
    off = math.degrees(math.acos(min(1.0, abs(dot(yaw_c, up)))))
    print("  cross-check: yaw axis vs gravity axis, %.1f deg apart" % off)
    print("  (yaw is rotation about the vertical, so these must agree; the "
          "accelerometer knows nothing about the stimulus)")
    if diag:
        score("diagonal (held out)", yaw_c, pitch_c, diag)

    # The dead zone acts on the projected channels, so that is where resting
    # movement has to be measured. Per-axis figures would be the wrong target.
    print("\nresting movement in the projected channels, which is what the dead")
    print("zone has to sit above")
    for nm, d in (("yaw", yaw_c), ("pitch", pitch_c)):
        proj = [dot([gyro(r)[i] - bias[i] for i in range(3)], d) for r in settled]
        n = len(proj)
        rms = math.sqrt(sum(v * v for v in proj) / n)
        peak = max(abs(v) for v in proj)
        mean = sum(proj) / n
        print("  %-6s rms %5.0f  peak %5.0f  mean %+5.0f mdps" % (nm, rms, peak, mean))
    print("  a signed accumulator cancels the zero-mean part by itself, so the")
    print("  dead zone only has to beat the rms, not the peaks")

    print("\n--- lsq: fitted on the diagonal phase ---")
    if diag:
        yaw_l, pitch_l = fit_lsq(diag)
        if yaw_l and pitch_l:
            # The raw coefficients map mdps to screen widths per second, so they
            # are around 1e-5. Direction and gain are the readable parts.
            print("  yaw   %+.3f %+.3f %+.3f" % tuple(norm(yaw_l)))
            print("  pitch %+.3f %+.3f %+.3f" % tuple(norm(pitch_l)))
            print("  angle between them: %.0f deg"
                  % math.degrees(math.acos(min(1, abs(dot(norm(yaw_l), norm(pitch_l)))))))
            score("yaw+pitch (held out)", yaw_l, pitch_l, train)
            gain = math.sqrt(dot(yaw_l, yaw_l))
            print("\n  fitted gain: %.1f mdps per screen width per second"
                  % (1.0 / gain if gain else 0.0))
            print("  that is a measured sensitivity, not a constant picked by hand")


if __name__ == "__main__":
    main()
