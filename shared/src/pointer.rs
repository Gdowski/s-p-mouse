//! Turning a head rate into pointer movement.
//!
//! The order of the stages is itself a decision. Smoothing comes first, because
//! everything after it is a threshold or a curve and both behave badly when fed
//! noise. The dead zone comes next, so that what it rejects is the movement that
//! survived filtering rather than the movement the sensor happened to report. The
//! curve follows, because it is the only stage that has an opinion about feel. The
//! sub-unit remainder comes last, since it exists purely to undo the loss of the
//! integer HID report at the very end of the chain.
//!
//! Every constant lives in [`Settings`] and every one of them came out of a
//! recorded session, replayed through this code by `examples/replay.rs`.

use crate::settings::{Settings, Smoothing};

/// Pointer movement for one tick, in HID units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct Move {
    pub dx: i8,
    pub dy: i8,
}

/// A first-order low-pass whose cutoff follows how fast the signal is moving.
///
/// The state is one number, which matters more than it sounds: this runs on every
/// sample on a part with no cache and it has to leave the USB stack alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct Smoother {
    previous: Option<f32>,
}

impl Smoother {
    /// Feeds one sample, taken `dt_s` seconds after the last one.
    pub fn update(&mut self, sample: f32, dt_s: f32, config: Smoothing) -> f32 {
        if matches!(config, Smoothing::Off) {
            self.previous = Some(sample);
            return sample;
        }

        let Some(previous) = self.previous else {
            // Starting from the first sample rather than from zero. Starting from
            // zero would make every reset look like a fast movement away from
            // still, which is a jump the wearer did not make.
            self.previous = Some(sample);
            return sample;
        };

        // The cutoff follows whichever of the two says the head is moving faster.
        //
        // Taking it from the established value alone is the more principled reading,
        // and it is what the 1 euro filter does, but it means that at the instant a
        // movement starts the filter still believes the head is still and responds as
        // slowly as it can. Measured on `mount-b.csv`, reaching 63% of a brisk turn
        // takes 50 ms that way against 20 ms this way.
        //
        // The objection to using the incoming sample is that noise would then widen its
        // own passband. It does: resting movement after filtering goes from 202/214 to
        // 224/227 mdps rms. But the dead zone and the curve sit downstream, and neither
        // the pointer travel while holding still nor the raggedness of slow movement is
        // any worse for it. The cost lands entirely on an intermediate number.
        let Some(cutoff) = config.cutoff_hz(if libm::fabsf(sample) > libm::fabsf(previous) {
            sample
        } else {
            previous
        }) else {
            return sample;
        };
        let tau = 1.0 / (core::f32::consts::TAU * cutoff);

        // Time-based rather than a fixed weight, so a late sample is not treated as
        // if it arrived on schedule. The device's tick is steady, but a capture
        // replayed on a host has gaps wherever the log could not keep up.
        let alpha = dt_s / (dt_s + tau);
        let next = previous + alpha * (sample - previous);

        self.previous = Some(next);
        next
    }

    /// The current filtered value, for callers that want to look without feeding.
    pub fn value(&self) -> Option<f32> {
        self.previous
    }
}

/// One channel: filter, dead zone, curve, remainder.
#[derive(Debug, Clone, Copy, Default)]
struct Axis {
    smoother: Smoother,
    residual: f32,
}

impl Axis {
    fn step(&mut self, rate_mdps: f32, dt_s: f32, settings: &Settings) -> i8 {
        let rate = self.smoother.update(rate_mdps, dt_s, settings.smoothing);
        let speed = settings.speed_units_per_s(rate);

        if speed <= 0.0 {
            // Dropped rather than kept for later. A pointer that carries on
            // creeping after the wearer has stopped is worse than one that starts a
            // fraction of a unit late. The filter's own state is left alone: it
            // needs continuity, and it is what decides when this branch is taken.
            self.residual = 0.0;
            return 0;
        }

        let signed = if rate < 0.0 { -speed } else { speed };

        // A HID report moves the pointer in whole units, and at a 10 ms tick one
        // unit per tick is already 100 units a second, so truncating each tick
        // discards everything slower than that. Replaying a recorded session
        // through a version that truncated, a third of all deliberate movement
        // produced no pointer motion at all. Keeping the remainder turns slow
        // movement into an occasional single unit, which is what placing a pointer
        // accurately depends on.
        self.residual += signed * dt_s;

        let units = libm::truncf(self.residual);

        // Subtract the unclamped amount, so movement beyond what one report can
        // carry is discarded instead of banked and replayed after the wearer stops.
        self.residual -= units;

        units.clamp(i8::MIN as f32, i8::MAX as f32) as i8
    }
}

/// Shapes both channels, keeping their filters and remainders independent.
#[derive(Debug, Clone, Copy)]
pub struct Pointer {
    yaw: Axis,
    pitch: Axis,
    settings: Settings,
}

impl Default for Pointer {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl Pointer {
    pub fn new(settings: Settings) -> Self {
        Self {
            yaw: Axis::default(),
            pitch: Axis::default(),
            settings,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Returns `None` when there is nothing to report, so a still head costs no USB
    /// traffic at all.
    pub fn update(&mut self, yaw_mdps: f32, pitch_mdps: f32, dt_s: f32) -> Option<Move> {
        let dx = self.yaw.step(yaw_mdps, dt_s, &self.settings);
        let dy = self.pitch.step(pitch_mdps, dt_s, &self.settings);

        if dx == 0 && dy == 0 {
            return None;
        }

        Some(Move { dx, dy })
    }

    /// The filtered rate on each channel, which is what the curve actually sees.
    /// Only useful for logging and for the replay tool.
    pub fn filtered(&self) -> (f32, f32) {
        (
            self.yaw.smoother.value().unwrap_or(0.0),
            self.pitch.smoother.value().unwrap_or(0.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: f32 = 0.01;

    fn unfiltered(dead_zone_mdps: f32) -> Settings {
        Settings {
            dead_zone_mdps,
            smoothing: Smoothing::Off,
            ..Settings::default()
        }
    }

    /// Total movement emitted over a run at a steady rate.
    fn travel(settings: Settings, rate_mdps: f32, ticks: usize) -> i32 {
        let mut pointer = Pointer::new(settings);
        (0..ticks)
            .filter_map(|_| pointer.update(rate_mdps, 0.0, TICK))
            .map(|m| m.dx as i32)
            .sum()
    }

    #[test]
    fn a_still_head_reports_nothing() {
        let mut pointer = Pointer::new(unfiltered(250.0));

        for _ in 0..500 {
            assert_eq!(pointer.update(100.0, -80.0, TICK), None);
        }
    }

    #[test]
    fn slow_movement_still_moves_the_pointer() {
        // The block C regression. A rate this slow produces a fraction of a unit
        // per tick, and truncating each tick would emit nothing for ever.
        let settings = unfiltered(250.0);
        let rate = 1500.0;

        assert!(
            settings.speed_units_per_s(rate) * TICK < 1.0,
            "the test is only meaningful below one unit per tick"
        );
        assert!(travel(settings, rate, 200) > 0);
    }

    #[test]
    fn emitted_movement_tracks_the_curve() {
        let settings = unfiltered(250.0);
        let rate = 20000.0;
        let seconds = 2.0;

        let emitted = travel(settings, rate, (seconds / TICK) as usize) as f32;
        let wanted = settings.speed_units_per_s(rate) * seconds;

        // Within a unit, which is all the remainder can ever be holding back.
        assert!(
            (emitted - wanted).abs() <= 1.0,
            "emitted {emitted} against wanted {wanted}"
        );
    }

    #[test]
    fn direction_follows_the_sign_of_the_rate() {
        let settings = unfiltered(250.0);
        assert!(travel(settings, 20000.0, 100) > 0);
        assert!(travel(settings, -20000.0, 100) < 0);
    }

    #[test]
    fn saturation_is_not_banked_and_replayed() {
        let settings = unfiltered(250.0);
        let mut pointer = Pointer::new(settings);

        // A whole second in one tick, which only happens if ticks were missed. The
        // curve wants far more than one report can carry.
        let first = pointer.update(60000.0, 0.0, 1.0).unwrap();
        assert_eq!(first.dx, i8::MAX);

        // Whatever could not be sent is gone, not waiting to fire off later.
        let mut after = 0i32;
        for _ in 0..100 {
            if let Some(m) = pointer.update(0.0, 0.0, TICK) {
                after += m.dx as i32;
            }
        }
        assert_eq!(after, 0);
    }

    #[test]
    fn smoothing_off_is_a_passthrough() {
        let mut smoother = Smoother::default();

        assert_eq!(smoother.update(1234.0, TICK, Smoothing::Off), 1234.0);
        assert_eq!(smoother.update(-9.0, TICK, Smoothing::Off), -9.0);
    }

    #[test]
    fn smoothing_starts_at_the_first_sample_rather_than_at_zero() {
        let mut smoother = Smoother::default();
        let config = Smoothing::Adaptive {
            cutoff_min_hz: 1.2,
            beta_hz_per_dps: 0.5,
        };

        assert_eq!(smoother.update(5000.0, TICK, config), 5000.0);
    }

    #[test]
    fn smoothing_converges_without_overshooting() {
        let config = Smoothing::Adaptive {
            cutoff_min_hz: 1.2,
            beta_hz_per_dps: 0.5,
        };
        let mut smoother = Smoother::default();

        smoother.update(0.0, TICK, config);
        let mut last = 0.0;

        for _ in 0..2000 {
            let out = smoother.update(10000.0, TICK, config);
            assert!(out >= last, "not monotone towards the input");
            assert!(out <= 10000.0 + 1e-3, "overshot the input");
            last = out;
        }

        assert!((last - 10000.0).abs() < 1.0, "did not converge, got {last}");
    }

    #[test]
    fn a_fast_signal_is_filtered_less_than_a_slow_one() {
        let config = Smoothing::Adaptive {
            cutoff_min_hz: 1.2,
            beta_hz_per_dps: 0.5,
        };

        // Fraction of a step that gets through on the tick after it arrives, from a
        // slow starting point and from a fast one.
        let response = |established: f32| {
            let mut smoother = Smoother::default();
            smoother.update(established, TICK, config);
            let out = smoother.update(established + 1000.0, TICK, config);
            (out - established) / 1000.0
        };

        assert!(response(40000.0) > 5.0 * response(0.0));
    }
}
