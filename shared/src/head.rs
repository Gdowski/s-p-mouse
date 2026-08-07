//! Mapping sensor axes onto the directions a person means.
//!
//! The gyroscope's axes are fixed to the board, but "left" and "up" are in the
//! frame of the wearer's head. Any tilt in how the board is mounted spreads one
//! head movement across all three sensor axes, and no two people will mount it
//! alike, so a fixed axis-per-direction mapping is wrong in principle rather than
//! merely imprecise.
//!
//! Instead, two unit vectors are learned from guided movement and the rate is
//! projected onto them. The prompting and sampling that produce those vectors need
//! the hardware and stay in the firmware; the geometry is here, where it can be
//! tested.

use crate::vec3::{dot, normalise, subtract_projection};

/// Unit vectors in the sensor frame for the two directions the wearer means.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct HeadFrame {
    /// Turning right is positive, which matches a cursor moving right.
    yaw: [f32; 3],
    /// Tilting down is positive, which matches HID where positive y is down.
    pitch: [f32; 3],
}

impl HeadFrame {
    /// The mapping measured from `firmware/captures/mount-b.csv`, on the proper head
    /// mount rather than the taped-on one block C used.
    ///
    /// Stored rather than re-derived at every boot because it is geometry: it
    /// describes where the board sits, and that does not drift. Gyro bias does
    /// drift, with temperature, but re-measuring it costs a second of sitting
    /// still, so the two are treated differently on purpose. Re-measure what
    /// drifts and is cheap; keep what is geometric and expensive to obtain.
    ///
    /// What improved with the mount is the separation of the two directions: they came
    /// out 90.0 degrees apart before any orthogonalising, against 89 before, and the
    /// yaw channel leaks 0.03 into pitch on the phase it was not fitted on, against
    /// 0.17. Each channel tracks its own axis at 0.91 there.
    ///
    /// The gravity cross-check is 2.2 degrees on this capture and 6.9 on `frame.csv`,
    /// which is the same board on the same mount. That is not instability in the fit:
    /// the check compares the learned yaw axis against where gravity sat during the
    /// still phase, so it measures how upright the wearer's head happened to be as much
    /// as it measures the mounting. It is worth having as a sanity check on the fit and
    /// worth nothing as a measure of mount quality.
    ///
    /// Block G replaces this constant with the same values read out of flash, and
    /// block H has the companion app write them.
    pub fn stored() -> Self {
        Self {
            yaw: [-0.975, 0.183, 0.126],
            pitch: [-0.152, -0.135, -0.979],
        }
    }

    /// Falls back to single axes, for when no calibration applies.
    /// Known to be wrong for any real mounting, but it keeps the device usable.
    pub fn fallback() -> Self {
        Self {
            yaw: [-1.0, 0.0, 0.0],
            pitch: [0.0, 0.0, -1.0],
        }
    }

    /// Builds a frame from the mean rate over two directed movements, and reports
    /// how much the two overlapped before they were made perpendicular.
    ///
    /// Nobody turns their head without nodding slightly, so the measured pitch
    /// always contains a little yaw. The amount of it is exactly `pitch · yaw`,
    /// since that is what a dot product measures, so removing that much and
    /// renormalising leaves only the part of pitch that is perpendicular to yaw.
    /// Without it, a purely sideways movement would also drag the cursor up.
    ///
    /// The overlap comes back rather than being judged here, because what counts
    /// as too much is a question about the wearer's instructions, and the caller
    /// is the one talking to them.
    pub fn from_movements(yaw_raw: [f32; 3], pitch_raw: [f32; 3]) -> (Self, f32) {
        let yaw = normalise(yaw_raw);
        let overlap = dot(normalise(pitch_raw), yaw);
        let pitch = normalise(subtract_projection(pitch_raw, yaw));
        (Self { yaw, pitch }, overlap)
    }

    /// Projects an angular rate onto the two head directions, in the same units it
    /// came in.
    ///
    /// A direction vector is a question and a dot product answers it: the gyro
    /// reports the axis the head is rotating about scaled by how fast, so its
    /// component along `yaw` is precisely how much of the current rotation is
    /// turning-right. Rotation about any perpendicular axis contributes nothing,
    /// which is the whole reason this is mount-independent.
    pub fn project(&self, rate: [f32; 3]) -> (f32, f32) {
        (dot(rate, self.yaw), dot(rate, self.pitch))
    }

    pub fn yaw(&self) -> [f32; 3] {
        self.yaw
    }

    pub fn pitch(&self) -> [f32; 3] {
        self.pitch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vec3::magnitude;

    #[test]
    fn learned_directions_are_unit_length_and_perpendicular() {
        // Two movements that overlap heavily, which is the case the
        // orthogonalisation exists for.
        let (frame, overlap) = HeadFrame::from_movements([10.0, 1.0, 0.0], [4.0, 6.0, 0.0]);

        assert!((magnitude(frame.yaw()) - 1.0).abs() < 1e-5);
        assert!((magnitude(frame.pitch()) - 1.0).abs() < 1e-5);
        assert!(dot(frame.yaw(), frame.pitch()).abs() < 1e-5);
        assert!(overlap > 0.5, "overlap should be reported, got {overlap}");
    }

    #[test]
    fn a_movement_along_yaw_does_not_move_the_pitch_channel() {
        let (frame, _) = HeadFrame::from_movements([10.0, 1.0, 0.0], [0.0, 0.0, -8.0]);
        let (yaw, pitch) = frame.project([20.0, 2.0, 0.0]);

        assert!(yaw > 20.0, "yaw channel should see the movement, got {yaw}");
        assert!(
            pitch.abs() < 1e-4,
            "pitch channel should stay put, got {pitch}"
        );
    }

    #[test]
    fn a_zero_movement_degrades_to_zero_rather_than_nan() {
        let (frame, _) = HeadFrame::from_movements([0.0; 3], [0.0; 3]);
        let (yaw, pitch) = frame.project([1000.0, 1000.0, 1000.0]);

        assert_eq!((yaw, pitch), (0.0, 0.0));
    }
}
