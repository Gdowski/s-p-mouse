# 11. Shaped response and speed-adaptive smoothing

Status: Accepted
Date: 2026-08-05

## Context

Block C mapped head rate to pointer speed with one straight line and one dead zone.
That works, and it left two problems that a straight line cannot solve at once.

The first is that precision and noise occupy the same region. With a single gain, the
head rate needed to place the pointer carefully at 20 units per second was 1.5 deg/s,
while a wearer holding still produces 0.35 to 0.41 deg/s rms in the two steered
channels, with peaks past 1.7. Fine positioning was happening four times above
involuntary movement, which is not enough separation to hit a small target.

The second is that a single gain has to serve both placing the pointer on a button
and getting it across a screen. Raising it for one ruins the other.

Two things stayed constant through the work and shaped what follows. Neck range,
rather than head speed, is the scarce resource: a wearer can turn their head fast but
not far, so the pointer distance covered by one comfortable 40 degree sweep is the
figure that decides whether the device is tiring. And lag matters in units, not in
milliseconds: what a wearer perceives is how far the pointer is from where they meant
it, which is the filter's time constant multiplied by the speed it is travelling at.

## Decision

Pointer speed is a shaped function of head rate rather than a proportional one:

```text
x     = clamp((|rate| - dead_zone) / (reference_rate - dead_zone), 0, 1)
speed = top_speed * (linear_share * x + (1 - linear_share) * x^exponent)
```

with `exponent` 1.8 and `linear_share` 0.1. The linear term exists because a pure
power curve has almost no gain just above the dead zone, which reads as a second dead
zone stacked on the first. Rates above `reference_rate` earn no extra speed.

In front of it, the rate is low-pass filtered with a cutoff that rises with speed:

```text
cutoff = cutoff_min + beta * |rate|
alpha  = dt / (dt + 1 / (2*pi*cutoff))
```

This is the idea behind the 1 euro filter (Casiez, Roussel and Vogel, 2012), adapted
in one respect: that filter raises its cutoff with the derivative of what it filters,
because it filters position, while this one filters a rate already, so the quantity
standing in for speed is the signal's own magnitude. It takes the larger of the
established value and the incoming sample, which is a deliberate departure from the
principled reading and is justified under Consequences.

`top_speed` rises from block C's 2360 units per second to 3000. This is not a separate
decision but part of the same one: a curve that is gentle at the bottom is necessarily
slower in the middle, and the middle is where reach comes from. Raising the top and
lowering the linear share move the bottom of the curve in opposite directions, so
together they buy the reach back without giving up the precision.

The stage order is filter, dead zone, curve, sub-unit remainder. Filtering comes first
because a threshold and a curve both behave badly on noise. The remainder comes last
because it exists only to undo the integer HID report at the end of the chain.

Every constant lives in one `Settings` struct, and every one of them was chosen by
replaying `firmware/captures/mount-b.csv` through the implementation itself.

## Consequences

Measured against the block C behaviour, on `mount-b.csv`:

| | block C | this |
| --- | --- | --- |
| Head rate for a careful 20 units/s | 1.50 deg/s | 2.62 deg/s |
| That, over resting movement | 4x | 12x |
| Raggedness during slow movement | 0.208 | 0.143 |
| Lag behind the stimulus | 60 ms | 100 ms |
| Pointer travel while holding still | 0.07 units/s | 0.07 units/s |
| Reach per 40 degree sweep, at 25 deg/s | 0.80 screens | 0.56 screens |
| Reach per 40 degree sweep, at 60 deg/s | 0.82 screens | 1.04 screens |
| Time to cross 1920 px at full tilt | 0.81 s | 0.64 s |

Fine positioning moves from four times above involuntary movement to twelve times
above it, and the raggedness of slow movement falls by a third. Those were the point
and they survived.

One claim did not. These constants were first chosen against `mount-a.csv`, recorded
with the board held against a head and containing 1.5 seconds of settled stillness,
where the same table showed the pointer wandering 0.64 units per second under block C
and not at all under this. Replayed against `mount-b.csv` the two settings sit at 0.07
apiece, so that improvement was not the change doing its job.

It is tempting to blame the hand and the evidence does not support it: pitch resting
movement fell from 514 to 352 mdps rms while yaw rose from 349 to 410. What the two
recordings certainly differ in is length, and 1.5 seconds is less than one cycle of
breathing. The stillness comparison was between two recordings that differed in more
ways than the setting it was crediting, and only a second recording could have said
so.

The lag row is the cost, and it is the one figure this change makes worse. The 60 ms
under block C is the wearer's own tracking lag with no filter in the path at all; the
filter adds 40 ms on top. That is at the edge of what is felt in pointing, and
`beta_hz_per_dps` is the knob for it: doubling it halves the lag and gives back about a
twentieth of the raggedness.

Reach is genuinely given up in the middle of the range. A comfortable sweep performed
at 25 deg/s now covers 0.56 of a screen where it covered 0.80, and the new curve only
catches the old one somewhere above 40 deg/s, beating it from there on. That is an
acceptable trade because reach already has an answer and precision has none: a cursor
stopped at a screen edge leaves the head free to move, so a wearer who runs out of neck
pushes into the edge, resets their posture and carries on. A wearer who wants distance
can also simply move faster, which is exactly what the curve rewards. It is the reason
`exponent` was not pushed higher.

The dead zone stays, at 250 mdps, and it earns its place. Removing it entirely lets the
pointer creep 0.80 units per second while the wearer holds still; 250 mdps brings that
to 0.07, a pixel every fourteen seconds. Going on to 500 reaches zero but costs another
9% of head movement for a careful placement, which is a poor way to spend it on
something already invisible.

This too was read the other way round at first. On `mount-a.csv` the dead zone appeared
to earn nothing, because that capture contained 1.5 seconds of settled stillness, which
is not long enough for a creep to accumulate into anything. Thirty seconds at each end
of a session is now part of the recording protocol for exactly this reason.

Taking the filter's cutoff from the larger of the established value and the incoming
sample lets noise briefly widen its own passband, which is the objection to it, and it
does: resting movement after filtering goes from 202/214 to 224/227 mdps rms. Nothing
downstream is worse for it. Pointer travel while holding still is 0.07 units per second
either way, the raggedness of slow movement comes out marginally better, and the time to
reach 63% of a brisk turn falls from 50 ms to 20 ms. The cost lands entirely on an
intermediate number.

Expressed as distance rather than time, the filter costs 0.4 units of lag at a crawl,
5 at a moderate turn and 15 at full speed, because a long time constant at a low speed
covers almost no ground. That is the reading on which `beta_hz_per_dps` was left at 0.5
rather than raised: doubling it would halve those figures and give back about a
twentieth of the raggedness, and a few units of lag are not perceptible where a ragged
pointer is. The measured 40 ms in the table above is the same cost read the other way,
and whether it or the raggedness matters more is a preference, which is why block K
exposes it.

`exponent` is the one parameter that a replay cannot settle, because no measurement
says how much neck movement a person is willing to spend. It is the first thing to
change after wearing the device, and block K exposes it along with the rest.

The device now needs `powf` on every sample, which is software on this part. At two
channels and 100 Hz it is a fraction of a percent of the core, and the whole firmware
is 29 KB against an 820 KB slot.
