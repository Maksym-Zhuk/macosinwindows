//! Icons grow under the pointer and let their neighbours make room. Pure
//! logic: the view asks how much each icon has grown.

use std::f32::consts::PI;

/// How far from the pointer an icon still feels it, in slots.
pub const REACH_SLOTS: f32 = 2.5;

/// How much an icon `distance` away from the pointer is scaled: 1 far away,
/// `peak` right under it, with a smooth swell between. `level` (0 to 1) is how
/// far the whole effect has come.
pub fn scale(distance: f32, reach: f32, peak: f32, level: f32) -> f32 {
    let t = (distance.abs() / reach.max(1.0)).min(1.0);
    let swell = 0.5 + 0.5 * (t * PI).cos();
    1.0 + (peak - 1.0).max(0.0) * swell * level.clamp(0.0, 1.0)
}

/// Moves `level` towards `target` (0 or 1) by `step` of the whole way.
pub fn approach(level: f32, target: f32, step: f32) -> f32 {
    if level < target {
        (level + step).min(target)
    } else {
        (level - step).max(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_under_the_pointer_grows_most() {
        assert_eq!(scale(0.0, 110.0, 2.0, 1.0), 2.0);
        let near = scale(30.0, 110.0, 2.0, 1.0);
        let far = scale(80.0, 110.0, 2.0, 1.0);
        assert!(near < 2.0 && near > far && far > 1.0);
        assert_eq!(scale(110.0, 110.0, 2.0, 1.0), 1.0);
        assert_eq!(scale(500.0, 110.0, 2.0, 1.0), 1.0);
    }

    #[test]
    fn it_does_not_matter_on_which_side_the_pointer_is() {
        assert_eq!(scale(-40.0, 110.0, 1.8, 1.0), scale(40.0, 110.0, 1.8, 1.0));
    }

    #[test]
    fn the_level_scales_the_whole_effect() {
        assert_eq!(scale(0.0, 110.0, 2.0, 0.0), 1.0);
        assert!((scale(0.0, 110.0, 2.0, 0.5) - 1.5).abs() < 1e-6);
        // Icons never shrink.
        assert_eq!(scale(0.0, 110.0, 0.5, 1.0), 1.0);
    }

    #[test]
    fn the_level_comes_and_goes_in_steps() {
        assert_eq!(approach(0.0, 1.0, 0.25), 0.25);
        assert_eq!(approach(0.9, 1.0, 0.25), 1.0);
        assert_eq!(approach(0.1, 0.0, 0.25), 0.0);
        assert_eq!(approach(1.0, 1.0, 0.25), 1.0);
    }
}
