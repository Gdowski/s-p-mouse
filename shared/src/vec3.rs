//! Three-element vector helpers, in the sensor frame.
//!
//! Only [`magnitude`] is reachable from outside the crate, because only it has a caller
//! there: the firmware's calibration uses it to decide whether the wearer moved enough
//! for a phase to count. The rest are the innards of [`crate::HeadFrame`], which is the
//! thing both sides are meant to share, and exposing them separately would invite two
//! callers to build a frame two different ways.

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn magnitude(v: [f32; 3]) -> f32 {
    libm::sqrtf(dot(v, v))
}

/// Returns the zero vector for a zero input rather than a NaN, so a failed
/// calibration degrades to "no movement" instead of poisoning every later
/// projection.
pub(crate) fn normalise(v: [f32; 3]) -> [f32; 3] {
    let m = magnitude(v);
    if m == 0.0 {
        return [0.0; 3];
    }
    [v[0] / m, v[1] / m, v[2] / m]
}

/// Removes whatever of `v` lies along `unit`, leaving the perpendicular part.
pub(crate) fn subtract_projection(v: [f32; 3], unit: [f32; 3]) -> [f32; 3] {
    let along = dot(v, unit);
    [
        v[0] - along * unit[0],
        v[1] - along * unit[1],
        v[2] - along * unit[2],
    ]
}
