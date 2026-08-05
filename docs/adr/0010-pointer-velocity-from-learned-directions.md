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

```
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

There is also no absolute relationship between head posture and cursor position.
"Recenter" therefore is not a re-origin; it is a clutch, the equivalent of lifting a
mouse off the desk. It is needed because a cursor clipped at a screen edge stops
moving while the head does not, so the wearer's comfortable posture ends up
corresponding to an uncomfortable cursor position.

The same clutch is what makes clicking accurate, which is a second reason to have it
rather than a nicety. Clicking moves the head, and on this device the click is a
breath, so it moves it more than a finger would. The previous prototype froze
movement for about half a second on a click for exactly this reason. That makes the
clutch a dependency of block E rather than a refinement of block D.

The real adversary is involuntary movement rather than drift. Measured on a headband
mount, a wearer holding still produces 349 to 514 mdps rms with peaks past 2000,
because a still head is still breathing. Dead zone, smoothing and stillness-based
bias tracking all exist to reject that, and the accelerometer's useful role is
detecting stillness, not correcting angle.

Because the mapping is a projection rather than an axis choice, it is insensitive to
mounting by construction. Measured against an independent reference, the learned yaw
direction sits 7.2 degrees from the gravity direction the accelerometer reports, and
each channel tracks its own axis at 0.88 to 0.89 on data it was not fitted on.

HID reports carry whole units, and at a 10 ms tick one unit is already 100 units per
second, so the low end of the range quantises away unless the sub-unit remainder is
carried between ticks. Replaying a recorded session without that, 35% of deliberate
movement produced no cursor motion at all. Carrying the remainder is therefore part
of this decision rather than an optimisation of it.
