# 4. Steadiness and feel

Date: 2026-08-07

The pointer got a lot better this block. It also taught me that a good part of what I
published last time was a measurement of my rig rather than of my algorithm.

Block C ended with the cursor following my head and a set of numbers I was pleased
with. This block added a sensitivity curve and smoothing, which is what it was supposed
to do. Then a proper head mount arrived, I recorded a second session, and three things I
had written down quietly stopped being true.

## Precision and involuntary movement were sharing a range

Block C mapped head rate to pointer speed with one straight line. One gain has to serve
two jobs that pull in opposite directions: placing the pointer on a small button, and
getting it across a screen. Raise it for one and you ruin the other.

Worse, at that gain, placing the pointer carefully at 20 units per second took 1.5
deg/s of head movement. A person holding still produces 0.35 to 0.41 deg/s rms. So the
fine-positioning regime sat four times above the movement my body makes without asking,
which is not enough separation to land on anything small.

The fix is a curve. Speed becomes a shaped function of rate rather than a proportional
one:

```text
x     = clamp((|rate| - dead_zone) / (reference_rate - dead_zone), 0, 1)
speed = top_speed * (linear_share * x + (1 - linear_share) * x^exponent)
```

With `exponent` above one, the slow end gets slower and the range gets spent at the top,
which is exactly the trade I wanted. The linear term is there because a pure power curve
has almost no gain just above the dead zone, and that reads as a second dead zone
stacked on the first.

Fine placement now needs 2.62 deg/s, which is twelve times above resting movement
instead of four.

## The thing I did not see coming: neck range is the scarce resource

A curve that is gentle at the bottom is necessarily slower in the middle. I assumed
that was fine because you can always turn your head faster.

You cannot always turn your head *further*. That is the constraint that matters, and it
took a second pass to notice. The number that decides whether the device is tiring is
not the top speed, it is how much screen one comfortable head sweep covers, and a sweep
at a given rate covers `speed(rate) * angle / rate`. With a straight line that is the
same whatever the rate. With a curve it is not.

| Head rate during a 40 degree sweep | block C | this |
| --- | --- | --- |
| 10 deg/s | 0.75 screens | 0.32 |
| 25 deg/s | 0.80 screens | 0.56 |
| 60 deg/s | 0.82 screens | **1.04** |

So the curve does cost real reach, and only above about 40 deg/s does it pay back. That
is acceptable, but only because of something that turned out to be free, and I had that
backwards too. I had written in ADR 10 that a cursor clipped at a screen edge is a
problem: the cursor stops while the head keeps going, so your comfortable posture ends
up pointing somewhere useless.

It is the opposite. When the cursor is stuck at an edge, the head is free. You push into
the edge, bring your head back to where it is comfortable, and carry on. That is a
clutch, it costs nothing, and it was already there. Recognising that is what made me
willing to spend reach on precision.

The top speed went up alongside the exponent, from 2360 to 3000 units per second.
Raising the top and lowering the linear share move the bottom of the curve in opposite
directions, so together they buy the reach back and leave the precision where it was.

## Smoothing that gets out of the way

A fixed low-pass filter cannot win here. The lag it costs is felt exactly when you are
moving, and the jitter it removes only matters when you are not.

So the cutoff follows the speed: heavy filtering when the head is nearly still, almost
none when it is moving. This is the idea behind the 1 euro filter, adapted in one
respect. That filter raises its cutoff with the derivative of what it filters, because
it filters position. Mine filters a rate already, so the thing standing in for speed is
the signal's own magnitude.

It cuts the raggedness of slow movement by a third, for about 40 ms of lag. Whether that
trade is worth it is a matter of taste, so it is going in the app as a setting rather
than being argued about now.

One detail I got wrong and only found by measuring. I had the cutoff read the speed the
filter had already established, which is the principled version. It means that at the
instant a movement starts, the filter still believes your head is still and responds as
slowly as it possibly can. Taking the larger of the established value and the incoming
sample cuts the time to reach 63% of a brisk turn from 50 ms to 20 ms. The objection is
that noise then widens its own passband, and it does, but nothing downstream can see it:
the pointer travel while holding still is identical and the raggedness is marginally
better. The cost landed entirely on an intermediate number.

## Then the proper mount arrived

Block C's session was recorded with me holding the board against my head. That is fine
for working out which direction is which, which is what block C was about. It is not
fine for measuring how much a still head moves, because a hand holding something against
a head is not still either.

The mount now is a GoPro head strap with everything stripped off it except one band and
the plastic plate the camera would have clipped to. The breadboard carrying the device
is glued to that plate. It cost almost nothing and the board is finally coupled to a
skull instead of to an arm.

![The head strap laid flat, with the breadboard and the board glued to its plate.](media/headband_flat.jpeg){ width="360" }

*Everything that used to hold a camera is gone. What is left is one elastic band and one
plate, which is all a sensor needs.*

![A close view of the breadboard glued to the plastic plate.](media/headband_close.jpeg){ width="360" }

*The join that matters, seen edge on. Anything springy between the plate and the board
would show up in the recordings as movement the wearer never made, and I would have no
way of telling it apart from a neck.*

So: same person, same sensor, a rig that holds still and a longer protocol, thirty
seconds of stillness at each end instead of three. Three things fell over.

**The stillness result was about the recording, not the change.** I had published that
block C's settings let the pointer wander 0.64 units per second while I held still, and
that the new ones brought it to zero. Replay both against the new recording and they
both sit at 0.07. The improvement I had credited to my own work was not there.

I would like to tell you the hand explains it, and I cannot. The resting figures moved
in both directions: pitch fell from 514 to 352 mdps rms with its peak halving, and pitch
is the channel the wandering came from, but yaw went the other way, from 349 to 410. The
two recordings also differ in length, and that matters more than it sounds. Block C's
settled stillness was 1.5 seconds long. Breathing is about a quarter of a hertz, so I
characterised a still head using less than one breath and then published the result to
three significant figures.

What I can say is that the comparison I drew was between two things that differed in
more ways than the one I was taking credit for.

**The dead zone was read backwards.** From the same 1.5 seconds I had concluded that the
dead zone earned nothing, because the curve and the filter were handling resting
movement on their own. With fifteen seconds, removing it lets the pointer creep 0.80
units per second against 0.07 with it. It earns a factor of eleven, not nothing, and I
had been about to take it out.

**The gravity cross-check is not a measure of mount quality.** This was my favourite
number from block C: the learned yaw axis sits 7.2 degrees from the direction the
accelerometer says is down, and the accelerometer knows nothing about the calibration
stimulus, so two unrelated measurements agreeing meant something. It still does. What it
does not mean is what I started using it for. On the new mount I got 2.2 degrees and
congratulated myself on the hardware. Then the same board on the same mount, in a
different recording, gave 6.9.

The check compares the learned yaw axis against where gravity sat *while I was holding
still*, so it grades how upright my head happened to be alongside the fit. It is a fine
sanity check on the mathematics and worthless as a measure of mounting.

None of this was visible from one recording. That is the whole lesson: a single session
cannot tell you whether a result belongs to your algorithm or to your rig, because
nothing in it varies except the thing you are measuring.

## Two clocks, and only one of them was a clock

While chasing the above I found the recording had been lying to me about time, twice.

The capture CSV has a column of timestamps. Those are the times the host *received* each
line, and RTT delivers lines in bursts: the median gap between arrivals is under a
thousandth of a millisecond and the 99th percentile is 122 ms, for samples the device
produced at a perfectly steady rate. Every analysis that used those timestamps was
placing samples on the stimulus with up to a burst gap of phase error. The device also
emits a sample counter, which is the only honest clock in the file, and everything reads
from that now.

Then the counter told me something else. Reconstructing the period from it, block C's
session came out at 11.6 ms per sample against a nominal 10. The loop was waiting out
its sample period *after* doing the read and the log, so the period was 10 ms plus
however long the work took. A 16% error in every speed derived from it. A ticker fixes
the schedule and the next recording came out at 9.98 ms. The loop measures its own
interval and hands it to the pipeline anyway, because a ticker fixes the schedule and
not the arithmetic.

Correcting the first one moved the learned direction vectors by less than a thousandth,
which is the more useful result: the mapping was never sensitive to it.

## Gyro bias, closed by measuring instead of building

The plan for this block included tracking gyro bias continuously, using stillness
detected from the accelerometer.

Two problems. The accelerometer cannot detect stillness in yaw at all, because turning
your head is rotation about the gravity vector and leaves it exactly where it was. And a
slow sustained head rotation is, to a gyroscope, indistinguishable from a bias that is
drifting.

So before writing any of it I recorded ten minutes with the board on a desk and nobody
wearing it, which is the only clean measure of what the part itself does.

Bias moved by 9 to 18 mdps over those ten minutes, and temperature explains all but 2 to
4 of that. It is a thermal effect, not a random walk. Projected through the head
mapping, the drift is 17 mdps per degree on yaw and 51 on pitch, so the temperature has
to move 15 degrees or 5 degrees before it reaches a 250 mdps dead zone, against 1.3
degrees of self-heating over the whole run. There is nothing to track.

That is a feature closed by a measurement instead of by code, which is the cheapest kind
of feature to close. If it ever does come back, the answer is a coefficient against a
temperature the device already reads, not a detector guessing whether the wearer is
holding still.

The same run gave me the sensor's own noise floor with no human in the loop: 0.10 deg/s
rms, against 0.43 for a person sitting as still as they can. A wearer is four times the
sensor. That ratio is the entire reason this whole block exists.

## The tool was measuring a different implementation

One structural change underneath all of this.

Block C picked its constants by replaying captures in Python, against a transcription of
the firmware's arithmetic. That is fine for deriving direction vectors, which are a
property of the data rather than of the code. It stops being fine the moment the thing
being tuned is the code's own behaviour, because then the tool measures a second
implementation and reports the numbers as though they described the first. Nothing would
announce the day the two drifted apart.

So the pipeline moved into a crate that builds for the device and for a desk. The
replay tool drives the same type the firmware drives. Every number in this entry came
out of the code that runs on the board, and the tests replay three minutes of real head
movement on every commit.

## What it feels like

Numbers are not the point of an assistive device, so: it is better. Fine placement is
noticeably easier and the pointer sits still when I stop. Whether the curve is too
aggressive in the middle, and whether 40 ms of filter lag is felt, are questions I
cannot answer from a CSV and am not going to pretend otherwise. Both are going into the
companion app as settings, because they are preferences and they belong to whoever is
wearing the thing.

The pressure sensor is still dead, so breath still waits. But the mouse steers properly
now.
