//! Everything about the pointer's feel that is a number rather than a mechanism.
//!
//! Gathered into one struct because block G has to persist it and block H has to
//! let the wearer edit it, and because a curve described by three fields in three
//! different modules is one that nobody can reason about. The serialisation itself
//! waits for block G, where the wire format is actually decided.

/// How the raw head rate is smoothed before anything else looks at it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Smoothing {
    /// Straight through. Kept as a real option rather than a degenerate set of
    /// numbers, so the comparison against an unfiltered pipeline stays honest.
    Off,

    /// Smooths hard when the head is moving slowly and barely at all when it is
    /// moving fast.
    ///
    /// The trade a fixed filter cannot escape is that the lag it costs is felt
    /// exactly when the wearer is moving, while the jitter it removes only matters
    /// when they are not. Letting the cutoff follow the speed sidesteps that: it is
    /// the idea behind the 1 euro filter (Casiez, Roussel and Vogel, 2012), which
    /// was designed for this problem in interactive pointing.
    ///
    /// That filter raises its cutoff with the *derivative* of what it filters,
    /// because it filters position. This one filters a rate already, so the
    /// quantity standing in for speed is the signal's own magnitude.
    Adaptive {
        /// Cutoff with the head held still, in hertz. Sets how hard the resting
        /// case is filtered.
        cutoff_min_hz: f32,
        /// How fast the cutoff opens up, in hertz per degree per second.
        beta_hz_per_dps: f32,
    },
}

impl Smoothing {
    /// Cutoff frequency at a given head rate, or `None` when nothing is filtered.
    pub fn cutoff_hz(&self, rate_mdps: f32) -> Option<f32> {
        match *self {
            Self::Off => None,
            Self::Adaptive {
                cutoff_min_hz,
                beta_hz_per_dps,
            } => Some(cutoff_min_hz + beta_hz_per_dps * libm::fabsf(rate_mdps) / 1000.0),
        }
    }

    /// What the filtering costs in lag at a given head rate, in milliseconds.
    ///
    /// Worth having as a number in its own right: a lag measured against a stimulus
    /// that swings twice in ten seconds cannot resolve tens of milliseconds, while
    /// the filter's own time constant is exact.
    pub fn time_constant_ms(&self, rate_mdps: f32) -> f32 {
        match self.cutoff_hz(rate_mdps) {
            None => 0.0,
            Some(cutoff) => 1000.0 / (core::f32::consts::TAU * cutoff),
        }
    }
}

/// The head-rate to pointer-speed mapping, and the filtering in front of it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct Settings {
    /// Movement below this is not treated as movement at all.
    pub dead_zone_mdps: f32,

    /// The head rate that earns full speed. Anything faster earns the same.
    pub reference_rate_mdps: f32,

    /// Pointer speed at the reference rate, in HID units per second.
    pub top_speed_units_per_s: f32,

    /// How sharply the response bends. One is a straight line; larger keeps the
    /// slow end slow and spends the range at the fast end.
    pub curve_exponent: f32,

    /// How much of the response stays a straight line, from zero to one. Without
    /// some of it the gain just above the dead zone is nearly nil, which reads as a
    /// second dead zone stacked on the first.
    pub linear_share: f32,

    pub smoothing: Smoothing,
}

impl Settings {
    /// Reproduces the block C behaviour: one straight line, no filtering.
    ///
    /// Kept because it is the thing every later change has to be better than, and a
    /// baseline that has to be reconstructed by hand is a baseline nobody checks
    /// against. The top speed is the old 2500 mdps per unit at a 10 ms tick,
    /// expressed in this form.
    pub fn unshaped() -> Self {
        Self {
            dead_zone_mdps: 1000.0,
            reference_rate_mdps: 60000.0,
            top_speed_units_per_s: 2360.0,
            curve_exponent: 1.0,
            linear_share: 1.0,
            smoothing: Smoothing::Off,
        }
    }

    /// Pointer speed in HID units per second for a head rate in millidegrees per
    /// second. Sign is ignored; the caller puts it back.
    ///
    /// One function, used both by the pipeline and by the tools that print curves,
    /// so a table in the documentation cannot drift away from the device's actual
    /// behaviour.
    pub fn speed_units_per_s(&self, rate_mdps: f32) -> f32 {
        let above = libm::fabsf(rate_mdps) - self.dead_zone_mdps;
        let span = self.reference_rate_mdps - self.dead_zone_mdps;

        if above <= 0.0 || span <= 0.0 {
            return 0.0;
        }

        // Clamped rather than extrapolated. Beyond a full-speed turn there is no
        // more precision to be had, and for something strapped to a head a
        // sneeze should not be able to fling the pointer across three monitors.
        let x = (above / span).min(1.0);

        let shaped =
            self.linear_share * x + (1.0 - self.linear_share) * libm::powf(x, self.curve_exponent);

        self.top_speed_units_per_s * shaped
    }

    /// The head rate that produces a given pointer speed, by bisection.
    ///
    /// The useful direction for judging a curve: asking what the wearer has to do
    /// to place the pointer slowly says something about precision, where asking how
    /// fast the pointer goes for a given movement does not. Returns `None` when the
    /// speed is out of range.
    pub fn rate_for_speed(&self, speed_units_per_s: f32) -> Option<f32> {
        if speed_units_per_s <= 0.0 || speed_units_per_s > self.top_speed_units_per_s {
            return None;
        }

        let mut low = self.dead_zone_mdps;
        let mut high = self.reference_rate_mdps;

        for _ in 0..60 {
            let mid = 0.5 * (low + high);
            if self.speed_units_per_s(mid) < speed_units_per_s {
                low = mid;
            } else {
                high = mid;
            }
        }

        Some(0.5 * (low + high))
    }
}

impl Default for Settings {
    /// Measured, not chosen. `shared/examples/replay.rs` is the derivation, it runs
    /// against `firmware/captures/mount-b.csv`, and `cargo run --example replay --
    /// --sweep` prints the three grids each of these came out of.
    fn default() -> Self {
        Self {
            // Measured against fifteen seconds of a wearer holding still on a proper
            // head mount: removing this entirely lets the pointer creep 0.80 units per
            // second, and 250 mdps of it brings that to 0.07, which is a pixel every
            // fourteen seconds. Going further to 500 reaches zero but costs another 9%
            // of head movement for a careful placement, which is the wrong way to spend
            // it for something already invisible.
            //
            // The first head mount said this earned nothing. That capture had 1.5
            // seconds of settled stillness in it, which was not enough time for a creep
            // to accumulate.
            dead_zone_mdps: 250.0,

            // Around the 99th percentile of what the wearer's head actually reached
            // while tracking a target. Rates above it earn no extra speed.
            reference_rate_mdps: 60000.0,

            // Faster than block C's 2360, which is not a change made for its own
            // sake. A curve that is gentle at the bottom is necessarily slower in the
            // middle, and the middle is where reach comes from: a wearer can turn
            // their head fast but not far, so the same 40 degree sweep covers less
            // screen. Raising the top and lowering the linear share move the bottom
            // of the curve in opposite directions, so together they buy back the
            // reach and leave the precision where it was.
            //
            // At full tilt this crosses a 1920 px screen in 0.64 s, which is where
            // the device stops being the limit.
            top_speed_units_per_s: 3000.0,

            // The shape. 1.8 with a tenth of the response left straight gives a
            // careful 20 units/s at 2.6 deg/s of head movement, against 0.8 deg/s for
            // block C's straight line, so fine placement now happens 12 times above
            // resting movement instead of 3 times above it.
            //
            // This is the one parameter the replay cannot settle. Higher is more
            // precise and costs reach; lower is the reverse. Block K exposes it.
            curve_exponent: 1.8,
            linear_share: 0.10,

            // Halves the raggedness of slow movement, measured on the capture, for
            // about 4 units of lag at a moderate turn. Opening the cutoff faster
            // would halve the lag again and give back a fifth of the raggedness,
            // which is the wrong way round: four units of lag is not perceptible and
            // a ragged pointer is.
            smoothing: Smoothing::Adaptive {
                cutoff_min_hz: 1.2,
                beta_hz_per_dps: 0.5,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_monotone_and_bounded() {
        let s = Settings::default();
        let mut previous = 0.0;

        for step in 0..=1200 {
            let rate = step as f32 * 100.0;
            let speed = s.speed_units_per_s(rate);
            assert!(speed >= previous, "went backwards at {rate} mdps");
            assert!(
                speed <= s.top_speed_units_per_s + 1e-3,
                "overshot at {rate}"
            );
            previous = speed;
        }
    }

    #[test]
    fn the_curve_starts_at_the_dead_zone_and_reaches_full_speed() {
        let s = Settings::default();

        assert_eq!(s.speed_units_per_s(s.dead_zone_mdps), 0.0);
        assert_eq!(s.speed_units_per_s(-s.dead_zone_mdps), 0.0);

        let top = s.speed_units_per_s(s.reference_rate_mdps);
        assert!((top - s.top_speed_units_per_s).abs() < 1e-3);

        // Clamped, not extrapolated.
        assert!((s.speed_units_per_s(500000.0) - s.top_speed_units_per_s).abs() < 1e-3);
    }

    #[test]
    fn a_shaped_curve_needs_more_head_movement_for_a_slow_pointer() {
        // The whole point of the curve: fine positioning should sit further above
        // the movement a still head makes by itself.
        let slow = 20.0;
        let shaped = Settings::default().rate_for_speed(slow).unwrap();
        let straight = Settings::unshaped().rate_for_speed(slow).unwrap();

        assert!(
            shaped > straight,
            "shaped {shaped} should demand more than straight {straight}"
        );
    }

    #[test]
    fn the_linear_share_keeps_the_gain_off_zero_just_above_the_dead_zone() {
        let s = Settings::default();
        let just_above = s.dead_zone_mdps + 50.0;

        assert!(s.speed_units_per_s(just_above) > 0.0);

        let pure_power = Settings {
            linear_share: 0.0,
            ..s
        };
        assert!(s.speed_units_per_s(just_above) > pure_power.speed_units_per_s(just_above));
    }
}
