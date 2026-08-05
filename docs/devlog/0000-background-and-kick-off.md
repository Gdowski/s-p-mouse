# 0. Background and kick-off

Date: 2026-07-20

## What I am building

A sip & puff mouse. Head movement moves the cursor, sipping and puffing through a
tube does the clicking, and it plugs in as HID mouse with no drivers
to install.

In short, this is a device that could help people with disabilities to use their
PCs either for work or for entertainment. It is open source: firmware, app,
enclosure, bill of materials and assembly guide, so anyone can build one.

## The prototype that already exists

This is not starting from nothing.

Few years ago, together with my brother, we tried to help a friend and created a working prototype.
It's using Arduino as the MCU, it had an IMU and differential pressure sensor
that is connected to catheter tube that is our sip & puff controller. It's all
mounted to a GoPro-style headband and is USB connected and recognized as HID
device.

![The first prototype: headband, enclosure, tube and USB lead.](media/old_device_whole.jpeg){ width="480" }

*The whole thing. The orange tip is the mouthpiece, on a gooseneck so it can be
positioned once and left alone.*

Inside the enclosure it is about as simple as it looks: an Arduino Pro Micro on a
scrap of perfboard with the IMU breakout soldered underneath it. The Pro Micro is
the reason it could be a mouse at all, since its ATmega32U4 has USB on the chip
and can present itself as an HID device without a helper.

![Arduino Pro Micro on perfboard, IMU breakout soldered underneath.](media/old_device_pcb.jpeg){ width="420" }

*The whole of the electronics. The pressure sensor and the tube are off to the
left.*

It works. It also has problems, and they are the reason there is a version two.
The head tracking isn't perfect. The cursor is not precise. There's no recentering, and there's no calibration at all.

During work on that we've figured out that with a bit of polishing, this project
could easily be shared and extended by other people, but somehow, life got us in
different directions and we've never finished it.

## Why it stopped, and why now

Few years passed and I had nothing to do with embedded development, so my skills
(if any) eroded. Recently I was thinking about a side project I could pursue and
got interested in embedded back again because I found out about Embassy, an async
runtime on bare metal, without an RTOS.

I've once already started to work on this project and abandoned it. That is the
honest reason I'm documenting every stage this time, in public, where anyone can
see whether I stopped. I'm hoping that makes it harder to walk away from.

## What stays, what goes

I've decided to keep the core idea of the project the same.

- I will use accelerometer + gyro to map head movements to cursor movements. This
  is where the drift and the centering problems were, so this part has to get
  properly better rather than just rebuilt.
- The catheter tube stays, as it is cheap, easily obtainable, and super
  ergonomic.
- The pressure sensor I will try to use an absolute one because it is much
  cheaper than one I used initially (1/10 of cost). The reasoning and the
  tradeoff are written up as an architecture decision record in the repo.
- The GoPro headband stays, however I'm not sure about the mouth piece design
  yet.

## The rules

Last time this project did not fail on the electronics. It failed because it was
never in a state where somebody else could pick it up, including me, a few years
later. So the rules are about that.

**Documentation grows with the code.** The docs are in the repository from the
first commit, not written up afterwards, and every non-trivial decision is
recorded as an architecture decision record saying what was chosen and what it
costs.

**Every milestone gets an entry like this one**, so progress is
visible and so I can't quietly skip a step.

**Conventional commits and CI from the first commit**, because retrofitting
either one is miserable.

**No part is single-source.** Every item in the bill of materials has a
documented substitute. This is the one I care about most, because it is the
difference between a project somebody can actually build and a project somebody
can only admire. A part going out of stock should not end the story.

**It stays open source.** All of it: firmware, companion app, enclosure, bill of
materials, assembly guide.

## Outro

So that's it, lets what tomorrow will bring.
Link to the GitHub repo and documentation will be added below.
