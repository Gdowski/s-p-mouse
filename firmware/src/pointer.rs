//! Turning a head rate into pointer movement.
//!
//! Every constant here was measured on a real head from a recorded session rather
//! than picked by feel, and the replay harness in `tools/` is how they were
//! checked. Block D grows this module: sensitivity curve, smoothing, recentering.

use crate::hid::MouseUpdate;

/// Rejects the movement a still head still makes: breathing, pulse, the small
/// corrections a neck makes to hold a position.
///
/// Measured in the projected channels on a headband mount, resting movement is
/// 349 mdps rms on yaw and 514 on pitch, with peaks to 2220. This sits at roughly
/// twice the worse channel, which is far enough above the noise to hold the
/// pointer still and far enough below the 2000 mdps and up of deliberate slow
/// movement to stay out of its way.
///
/// The peaks are not the target. Resting movement has a mean of zero, so the
/// signed accumulator below cancels it rather than integrating it, which turns an
/// occasional peak into a moment of dither instead of a drift.
const DEAD_ZONE_MDPS: i32 = 1_000;

/// Millidegrees per second per unit of pointer movement.
///
/// A least-squares fit of the recorded session says the wearer naturally wanted
/// about 1950 here. That figure came from tracking a target the width of a
/// terminal window, so it understates the range someone would use across a whole
/// monitor, and this steps back from it deliberately rather than trusting it
/// outright. It still ends up more than twice as responsive as the value picked by
/// guesswork beforehand.
const MDPS_PER_UNIT: i32 = 2_500;

/// Carries the sub-unit remainder between ticks.
///
/// A HID report moves the pointer in whole units, and at a 10 ms tick one unit per
/// tick is already 100 units a second. Truncating every tick therefore discards
/// everything slower than that entirely. Replaying a recorded session through the
/// previous version, which did truncate, 35% of all deliberate movement produced
/// no cursor motion at all: nothing moved until the head turned faster than
/// 5.5 deg/s, and then it jumped straight to full speed.
///
/// Keeping the remainder turns slow movement into an occasional single unit, which
/// is what placing a pointer accurately depends on.
#[derive(Default)]
struct Axis {
    residual: i32,
}

impl Axis {
    fn step(&mut self, rate_mdps: i32) -> i8 {
        let magnitude = rate_mdps.abs() - DEAD_ZONE_MDPS;

        if magnitude <= 0 {
            // Drop the remainder rather than letting it leak out later. A pointer
            // that keeps creeping after the wearer has stopped is worse than one
            // that starts a fraction of a unit late.
            self.residual = 0;
            return 0;
        }

        self.residual += if rate_mdps < 0 { -magnitude } else { magnitude };

        let units = self.residual / MDPS_PER_UNIT;
        // Subtract the unclamped amount, so movement beyond what a report can
        // carry is discarded instead of banked and replayed after the wearer
        // stops.
        self.residual -= units * MDPS_PER_UNIT;

        units.clamp(i8::MIN as i32, i8::MAX as i32) as i8
    }
}

/// Shapes both channels, keeping their remainders independent.
#[derive(Default)]
pub struct Pointer {
    yaw: Axis,
    pitch: Axis,
}

impl Pointer {
    /// Returns `None` when there is nothing to report, so a still head costs no
    /// USB traffic.
    pub fn update(&mut self, yaw_mdps: i32, pitch_mdps: i32) -> Option<MouseUpdate> {
        let dx = self.yaw.step(yaw_mdps);
        let dy = self.pitch.step(pitch_mdps);

        if dx == 0 && dy == 0 {
            return None;
        }

        Some(MouseUpdate {
            dx,
            dy,
            ..Default::default()
        })
    }
}
