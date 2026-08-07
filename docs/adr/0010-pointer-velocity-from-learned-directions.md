# 10. Pointer velocity from learned directions

Status: Accepted
Date: 2026-08-05

## Context

The gyroscope's axes are fixed to the board. The directions a wearer means, left
and up, are in the frame of their head. Any tilt in how the board is mounted spreads
a single head movement across all three sensor axes, and no two people mount a board
alike, so naming one axis "left" is correct for at most one mounting.

Two output models are available. Head angle can map to cursor position, which
requires integrating the gyroscope and correcting the resulting drift. Or head
angular rate can map to cursor velocity, which integrates nothing. The earlier
prototype used the second, and measurement on this one showed no reason to change.

## Decision

Head angular rate maps to pointer velocity. Nothing is integrated.

The mapping from sensor axes to the wearer's directions is two unit vectors, learned
once per mounting from guided movement and applied by dot product:

```text
dx = gyro · yaw_dir
dy = gyro · pitch_dir
```

The vectors are treated as geometry: measured once, stored, and re-measured only when
the board is physically moved or the wearer asks. Gyro bias is treated separately, as
something that drifts and is cheap to re-measure, so it is taken at every startup.

## Consequences

There is no accumulated angle, so the classic gyroscope problem of integration error
growing without bound does not arise. Fusing the accelerometer to correct such drift
would be solving a problem this design does not have.

There is also no absolute relationship between head posture and cursor position, so
"recenter" is not a re-origin. It is a clutch, the equivalent of lifting a mouse off
the desk.

One clutch comes free. A cursor clipped at a screen edge stops moving while the head
does not, so pushing into an edge and then bringing the head back to a comfortable
posture costs nothing and needs no mechanism. That is worth stating because the
opposite reading is available and wrong: the clipping is not a problem for the design
to solve, it is the design's own way of letting the wearer sort their posture out.

The clutch that does need building is the one on a click. Clicking moves the head, and
on this device the click is a breath, so it moves it more than a finger would. Freezing
movement for about half a second answers that, and the same freeze is a window in which
the head can be repositioned deliberately, which is what the previous prototype used it
for. One mechanism, both jobs. Its trigger is the click, so it belongs to block E rather
than to block D.

The real adversary is involuntary movement rather than drift. Measured with the board
held against a head, a wearer holding still produces 349 to 514 mdps rms with peaks past
2000, because a still head is still breathing. Dead zone, smoothing and stillness-based
bias tracking all exist to reject that, and the accelerometer's useful role is detecting
stillness, not correcting angle.

Block D re-measured that figure on a strap, over thirty seconds rather than 1.5, and got
352 to 410 mdps rms with peaks past 1600. It is the same order and it moved in both
directions, pitch down and yaw up, so the shape of the argument holds. The second figure
is the one to work from, and the first was quoted more precisely than 1.5 seconds of
data can support.

Block D measured the last of those and it turned out not to be needed in that form.
Over the ten minutes of `captures/bench.csv`, recorded with no wearer, gyro bias moves
by 9 to 18 mdps, and temperature explains all but 2 to 4 of that. It is a thermal
effect rather than a random walk, so the answer, if one is ever wanted, is a
coefficient applied to a temperature the device already reads, not a detector trying to
work out whether the wearer is holding still. The accelerometer could not have served
that role for yaw anyway: turning the head is rotation about gravity, which leaves the
gravity vector exactly where it was.

Because the mapping is a projection rather than an axis choice, it is insensitive to
mounting by construction. Measured against an independent reference, the learned yaw
direction sits 7.1 degrees from the gravity direction the accelerometer reports, and
each channel tracks its own axis at 0.89 to 0.90 on data it was not fitted on.

Those two figures were 7.2 and 0.88 to 0.89 when this was written. Block D found that
the analysis had been placing each sample on the stimulus using its arrival time at the
host, which RTT delivers in bursts, so every sample carried up to a burst gap of phase
error. Correcting it moved the learned directions by less than a thousandth, which is
the more useful result: the mapping was never sensitive to it.

Block D also found the limit of that cross-check. It compares the learned yaw axis
against where gravity sat while the wearer held still, so it grades the wearer's posture
during that phase alongside the fit. `mount-b.csv` and `frame.csv`, one board on one
mount, gave 2.2 and 6.9 degrees, differing only in how upright the head happened to be.
The check still does its job, which is catching a fit that has gone somewhere physically
impossible, but it is not a measure of how well the board is mounted, and a smaller
number is not a better mounting.

HID reports carry whole units, and at a 10 ms tick one unit is already 100 units per
second, so the low end of the range quantises away unless the sub-unit remainder is
carried between ticks. Replaying a recorded session without that, 35% of deliberate
movement produced no cursor motion at all. Carrying the remainder is therefore part
of this decision rather than an optimisation of it.
