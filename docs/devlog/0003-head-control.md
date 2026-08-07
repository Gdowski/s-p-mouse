# 3. Head control

Date: 2026-08-05

The cursor now follows my head. That part took an afternoon. Working out what
"follows my head" even means took the rest of it, and produced most of what is
worth writing down.

## The mapping cannot be a pair of axis names

The obvious way to steer a cursor from a gyroscope is to pick one axis for left
and right and another for up and down. I did that first, and it worked, in the
sense that the cursor moved.

It is wrong in principle rather than merely imprecise. The gyroscope's axes are
glued to the board. Left and up are in the frame of my head. Tilt the board against
my head by ten degrees and one head movement spreads itself across all three
sensor axes, so no single axis is left or up any more. Nobody mounts a board
perfectly, and no two people mount one the same way.

I noticed this the honest way, by looking at the numbers while moving: all three
axes moved for every movement, and each had a component of the others.

So the mapping is not a choice of axes. It is two direction vectors, learned per
person, per mounting:

```rust
dx = gyro · yaw_dir
dy = gyro · pitch_dir
```

There is an easy proof that this matters. The same board, held against my head
instead of lying on the desk, reads gravity on a completely different axis: `+1003
mg` on X against my head, having been on Z on the bench. Any hardcoded axis choice
was only ever going to be right for one of those.

## What actually defines the two directions

Worth spelling out, because "learn two vectors" is doing a lot of work in that
sentence.

**The output is a velocity, not a position.** Head rate maps to cursor rate: turn
faster, the cursor moves faster; stop turning, it stops. Nothing is integrated
anywhere, so there is no accumulated angle that could drift away from the truth.
That matters later, because it means the classic gyro problem, integration error
growing without bound, simply does not arise here.

**A direction vector is a question, and a dot product answers it.** At any instant
the gyroscope reports a 3-vector: the axis the head is rotating about, scaled by
how fast. If `yaw_dir` is the unit vector along "the axis my head turns about when I
look right", then

```
dx = gyro · yaw_dir
```

is exactly the component of the current rotation that is turning-right, in the same
millidegrees per second the gyro reported. Rotation about any perpendicular axis
contributes nothing to that dot product, which is the whole reason this is
mount-independent: it asks "how much of this is turning right" instead of "which
numbered axis is turning right".

**Finding `yaw_dir` is a sum and a normalise.** The calibration asks for one
directed movement, turn right and hold. Throughout it, every sample is a vector
pointing along the same physical axis, differing only in length as the head speeds
up and slows down. Add them all up and the common direction reinforces while
zero-mean noise averages towards nothing. Normalise the sum to length one and that
is the axis, sign included.

The sign is why the prompt is one-directional. A back-and-forth sweep would give a
better-conditioned axis, but only an axis: the two ends cancel, and you would then
need a second step to decide which end is "right". Asking for one direction makes
the sum point the correct way for free.

It is also why there is no principal-component analysis here, which is the textbook
answer to "find the dominant axis of a cloud of vectors". PCA earns its keep when
the signal is comparable to the noise. During a deliberate turn the signal is about
30 deg/s and the measured noise of this part is 0.03 deg/s, a ratio of a thousand
to one. A mean over two hundred samples is already better conditioned than the
mounting it is measuring.

**Gram-Schmidt is one subtraction.** Turning your head always nods it slightly, so
the measured `pitch_dir` contains a little `yaw_dir`. The amount of it is
`pitch · yaw`, since that is what a dot product measures, so remove exactly that
much and renormalise:

```
pitch_dir ← normalise( pitch_raw − (pitch_raw · yaw_dir) · yaw_dir )
```

Geometrically: keep only the part of pitch that is perpendicular to yaw. Without
it, a purely sideways movement would also drag the cursor up.

**The least-squares version answers a slightly different question.** Instead of a
directed hold, use the moving target: the host knows the target's velocity `v(t)`
at every sample, so ask for the vector `a` that best predicts it from the gyro,
minimising `Σ (v(t) − a · g(t))²`. Differentiating gives the normal equations

```
( Σ g gᵀ ) a = Σ g v
```

which is a 3x3 solve. The right-hand side, `Σ g·v`, is precisely the
cross-correlation the simpler method uses; the difference is that least squares
also divides through by the gyro's own covariance, so it fits *magnitude* as well as
direction. That extra is a calibrated gain: the projection then predicts wanted
cursor speed directly, instead of needing a scale constant chosen by hand.

Scored on held-out data the two came out the same, so the code keeps the simpler
one. But the gain the fit reported is what told me the hand-picked scale was more
than twice too slow.

**The units, end to end.** Raw counts, times 8.75 to get millidegrees per second,
projected onto a direction, minus a dead zone, divided by a scale to get whole HID
units, with the remainder carried into the next tick.

## A test rig, but not the one I was going to build

I was about to build something mechanical to make repeatable head movements,
because waving a board around by hand is not a measurement.

Two cheaper things replaced it.

The first is a target on screen that moves, which you follow with your head. This
is more repeatable than an instruction like "turn right and hold", because
following a mark gives smooth motion rather than a jerk, but that is not the main
point. **The host draws the target, so the host knows where it was at every
instant.** Every recorded sample gets stored next to the movement it was supposed
to be. That is the ground truth I wanted the rig for, without the rig.

The second is recording once and replaying forever. The algorithm is arithmetic
over a stream of samples; it does not need hardware. Capture 35 seconds of real
head movement to a CSV and every later change is testable at a desk in seconds,
against exactly the same input, with no headband and no neck involved.

The device knows nothing about any of this. It streams raw counts and the schedule
lives on the host, so changing the calibration sequence never needs a reflash.

## The check that made me believe it

Turning your head is rotation about the vertical. The accelerometer independently
knows which way is down, and it knows nothing whatsoever about the target on the
screen.

The learned yaw direction and the measured gravity direction came out **7.2 degrees
apart.**

Two unrelated measurements agreeing is worth more than any number the algorithm
reports about itself. Scored on the one phase it was not fitted on, each channel
tracks its own axis at 0.88 to 0.89 and leaks about 0.2 into the other.

## The bug that only a real head could show

Here is the version I would have shipped: subtract a dead zone, divide by a scale,
send whole units. It works. Replay a real session through it and 35% of all my
deliberate head movement produced **no cursor motion at all.**

A HID report moves the pointer in whole units, and at a 10 ms tick one unit per
tick is already 100 units a second. So everything slower than that truncated to
zero. Nothing moved until my head turned faster than 5.5 deg/s, and then it went
straight to full speed.

| Head rate | Before | After |
| --- | --- | --- |
| 2 deg/s | 0 units/s | 40 units/s |
| 3 deg/s | 0 units/s | 80 units/s |
| 5 deg/s | 0 units/s | 160 units/s |
| 10 deg/s | 100 units/s | 360 units/s |

The fix is to keep the sub-unit remainder between ticks, so slow movement becomes
an occasional single unit. For a device whose whole job is placing a pointer
accurately, that is not a refinement, it is the feature.

The tell that this needed real data: on the bench the gyroscope noise is 0.03
deg/s, so I set the dead zone from that. On a head, resting movement is 349 to 514
mdps rms with peaks past 2000, because a head that is holding still is still
breathing. Both numbers are correct measurements of different things, and only one
of them is the one that matters.

*Added later, in block D:* this session was recorded with me holding the board against
my head, and its still phase is 1.5 usable seconds long, which is less than one breath.
Recorded again on a strap and over thirty seconds, pitch comes out at 352 mdps rms
rather than 514 and yaw at 410 rather than 349. The conclusion survives, since the bench
figure is still an order of magnitude too small to set a dead zone from, but these two
numbers were not measured over long enough to be quoted this precisely.

## Two things that did not pan out

I argued hard for orthogonalising the two learned directions, since nobody turns
their head without nodding slightly. Measured overlap on real captures: 2.4%. It
earned nothing. It stays as insurance against a worse mounting, but it is not
what makes this work.

I then replaced the estimator with a joint least-squares fit, on the grounds that
Gram-Schmidt privileges one axis. Scored on held-out data it is the same, within
noise. The residual 0.2 of cross-talk is not in the mapping at all: it is in me.
Necks couple turning to nodding, and people overshoot and correct in both
directions at once.


## Calibrate once, not every boot

The first version ran the guided calibration at every startup, which means
performing a ritual before every single test. The rule it settled into:

**Re-measure what drifts and is cheap. Store what is geometric and expensive.**

Gyro bias drifts with temperature and costs one second of sitting still, so it is
measured every boot. Across three sessions and three different board orientations
it came out within 5% each time, which is how I know it belongs to the part and not
to the session.

The head mapping does not drift. It describes where the board is bolted, and that
changes only when somebody moves it. So the calibration is a one-off: run it with
`--features calibrate`, it prints the two vectors, paste them in, and every normal
build uses them with no ritual at all. Eventually the companion app asks for a
recalibration when the wearer wants one, which is the only time it is actually
needed.

![The console dot to be followed by the user to calibrate the device axis.](media/calibration_test.gif)

*The horizontal phase. Following a mark gives smooth movement where an instruction
gives a jerk, and because the host is the one drawing it, the host knows what
movement every recorded sample was supposed to be.*

## Result

Head movement moves the cursor, over USB, as a plain HID mouse. Mount-independent,
calibrated once, and with the slow end of the range actually usable.

The pressure sensor is still dead, so breath still waits. But the mouse steers.
