//! When the dock is on screen (`SPEC.md` §3.4). Pure logic.

use config::DockPosition;

/// How close to its edge the pointer brings a hidden dock back.
pub const EDGE: f32 = 2.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct Conditions {
    pub auto_hide: bool,
    /// The active window covers the whole screen.
    pub fullscreen: bool,
    pub pointer_at_edge: bool,
    pub pointer_over_dock: bool,
    /// A menu or a drag keeps the dock in place.
    pub busy: bool,
}

pub fn shown(c: Conditions) -> bool {
    if c.busy {
        return true;
    }
    if c.fullscreen {
        // Only an auto-hiding dock can be summoned over a full screen window.
        return c.auto_hide && (c.pointer_at_edge || c.pointer_over_dock);
    }
    // A program asking for attention does not keep the dock: its icon hops up
    // by itself and goes again.
    !c.auto_hide || c.pointer_at_edge || c.pointer_over_dock
}

/// The rectangle of the dock window: left, top, width, height.
pub type Frame = (f32, f32, f32, f32);

/// Whether the pointer is at the screen edge the dock stands at. `area` is the
/// left, right and bottom of the screen.
pub fn at_edge(position: DockPosition, (x, y): (f32, f32), area: (f32, f32, f32)) -> bool {
    let (left, right, bottom) = area;
    match position {
        DockPosition::Bottom => y >= bottom - EDGE,
        DockPosition::Left => x <= left + EDGE,
        DockPosition::Right => x >= right - EDGE,
    }
}

/// Whether the pointer is on the dock, or anywhere between it and the screen's
/// edge: leaving through that strip must not hide it.
pub fn over_dock(position: DockPosition, (x, y): (f32, f32), dock: Frame) -> bool {
    let (left, top, width, height) = dock;
    match position {
        DockPosition::Bottom => x >= left && x < left + width && y >= top,
        DockPosition::Left => y >= top && y < top + height && x < left + width,
        DockPosition::Right => y >= top && y < top + height && x >= left,
    }
}

/// Why the dock is where it is, for the log.
pub fn reason(c: Conditions) -> &'static str {
    if c.busy {
        "a menu, a drag or an overlay"
    } else if c.fullscreen {
        "a full screen window"
    } else if !c.auto_hide {
        "auto-hide is off"
    } else if c.pointer_at_edge {
        "the pointer is at the edge"
    } else if c.pointer_over_dock {
        "the pointer is over the dock"
    } else {
        "nothing holds it"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(change: impl FnOnce(&mut Conditions)) -> Conditions {
        let mut conditions = Conditions::default();
        change(&mut conditions);
        conditions
    }

    #[test]
    fn stays_unless_hiding_is_asked_for() {
        assert!(shown(Conditions::default()));
        assert!(!shown(with(|c| c.fullscreen = true)));
        assert!(!shown(with(|c| {
            c.fullscreen = true;
            c.pointer_at_edge = true;
        })));
    }

    #[test]
    fn auto_hide_returns_for_the_pointer_or_a_menu() {
        let hidden = with(|c| c.auto_hide = true);
        assert!(!shown(hidden));
        for change in [
            |c: &mut Conditions| c.pointer_at_edge = true,
            |c: &mut Conditions| c.pointer_over_dock = true,
            |c: &mut Conditions| c.busy = true,
        ] {
            let mut conditions = hidden;
            change(&mut conditions);
            assert!(shown(conditions));
        }
    }

    #[test]
    fn the_strip_below_the_dock_counts_as_the_dock() {
        // A dock 300 wide from x = 100, its top at y = 900.
        let dock = (100.0, 900.0, 300.0, 70.0);
        let over = |x, y| over_dock(DockPosition::Bottom, (x, y), dock);
        assert!(over(200.0, 950.0));
        // Right at the bottom row of the screen, below the dock window.
        assert!(over(200.0, 1028.0));
        assert!(!over(200.0, 899.0));
        assert!(!over(99.0, 950.0));
        assert!(!over(400.0, 950.0));
    }

    #[test]
    fn a_side_dock_wakes_at_its_own_edge() {
        let area = (0.0, 1920.0, 1032.0);
        assert!(at_edge(DockPosition::Left, (1.0, 500.0), area));
        assert!(!at_edge(DockPosition::Left, (1919.0, 500.0), area));
        assert!(at_edge(DockPosition::Right, (1919.0, 500.0), area));
        assert!(at_edge(DockPosition::Bottom, (500.0, 1031.0), area));
        assert!(!at_edge(DockPosition::Bottom, (500.0, 500.0), area));
        // A left dock 70 wide from x = 8, between y = 300 and 700.
        let dock = (8.0, 300.0, 70.0, 400.0);
        assert!(over_dock(DockPosition::Left, (2.0, 500.0), dock));
        assert!(!over_dock(DockPosition::Left, (2.0, 800.0), dock));
        assert!(!over_dock(DockPosition::Left, (200.0, 500.0), dock));
        let dock = (1842.0, 300.0, 70.0, 400.0);
        assert!(over_dock(DockPosition::Right, (1918.0, 500.0), dock));
        assert!(!over_dock(DockPosition::Right, (1800.0, 500.0), dock));
    }
}
