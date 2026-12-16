//! A small focusable window that the shell closes when the focus leaves it:
//! context menus and the volume slider.

use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Pixels, Point, Render, Subscription,
    Task, Window, WindowOptions, point, size,
};
use platform::window_style::SurfaceHandle;

use crate::{screens, surface_options};

#[derive(Debug, Clone, Copy)]
pub enum Placement {
    /// Centred horizontally, its bottom edge above `bottom`.
    Above { center_x: Pixels, bottom: Pixels },
    /// Its left edge at `left`, hanging below `top`.
    Below { left: Pixels, top: Pixels },
    /// At the pointer.
    At(Point<Pixels>),
    /// Right of something: its left edge at `left`, centred on `center_y`.
    Right { left: Pixels, center_y: Pixels },
    /// Left of something: its right edge at `right`, centred on `center_y`.
    Left { right: Pixels, center_y: Pixels },
}

/// Where a popup of this size goes, kept inside `screen`.
pub fn bounds(
    placement: Placement,
    width: Pixels,
    height: Pixels,
    gap: Pixels,
    screen: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let (x, y) = match placement {
        Placement::Above { center_x, bottom } => (center_x - width / 2., bottom - height - gap),
        Placement::Below { left, top } => (left, top + gap),
        // Opens upwards when there is no room below the pointer.
        Placement::At(at) if at.y + height + gap > screen.bottom() => (at.x, at.y - height),
        Placement::At(at) => (at.x, at.y),
        Placement::Right { left, center_y } => (left + gap, center_y - height / 2.),
        Placement::Left { right, center_y } => (right - width - gap, center_y - height / 2.),
    };
    let x = x
        .min(screen.right() - width - gap)
        .max(screen.origin.x + gap);
    let y = y.min(screen.bottom() - height).max(screen.origin.y);
    Bounds::new(point(x, y), size(width, height))
}

/// Which way a popup moves as it comes: down from where it hangs, or up from
/// below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Drop,
    Rise,
    /// In from the right, this far.
    Right(Pixels),
    /// Out of a dock on the left, or one on the right, by the usual step.
    FromLeft,
    FromRight,
}

impl Placement {
    /// How a popup placed like this comes.
    pub fn way(self) -> Way {
        match self {
            Placement::Above { .. } => Way::Rise,
            Placement::Below { .. } | Placement::At(_) => Way::Drop,
            Placement::Right { .. } => Way::FromLeft,
            Placement::Left { .. } => Way::FromRight,
        }
    }
}

/// Opens a focused popup showing the view. The task must be awaited, never
/// blocked on.
pub fn open<V: Render>(
    bounds: Bounds<Pixels>,
    screen: Bounds<Pixels>,
    way: Way,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    cx: &mut App,
) -> Task<anyhow::Result<AnyWindowHandle>> {
    let options = WindowOptions {
        focus: true,
        // A popup may start off the screen it belongs to and slide in.
        display_id: screens::containing(screen),
        ..surface_options(bounds)
    };
    let theme = cx.global::<ui::Theme>().clone();
    let step = f32::from(theme.motion_offset);
    let offset = match way {
        Way::Drop => (0.0, -step),
        Way::Rise => (0.0, step),
        Way::Right(distance) => (distance.into(), 0.0),
        Way::FromLeft => (-step, 0.0),
        Way::FromRight => (step, 0.0),
    };
    let opening = cx.open_window(options, move |window, cx| {
        crate::motion::remember(window.window_handle().window_id(), offset, cx);
        match SurfaceHandle::of(window) {
            Ok(surface) => {
                cx.foreground_executor()
                    .spawn(async move {
                        let applied = surface.apply_menu(
                            bounds.origin.x.into(),
                            bounds.origin.y.into(),
                            bounds.size.width.into(),
                            bounds.size.height.into(),
                        );
                        if let Err(error) = applied {
                            tracing::warn!(%error, "cannot style a popup");
                        }
                        let at = (bounds.origin.x.into(), bounds.origin.y.into());
                        crate::motion::appear(surface, at, offset, &theme);
                    })
                    .detach();
            }
            Err(error) => tracing::warn!(%error, "cannot style a popup"),
        }
        cx.new(|cx| build(window, cx))
    });
    cx.foreground_executor()
        .spawn(async move { Ok(opening.await?.into()) })
}

/// Calls `act` when the focus leaves the popup after it has had it.
pub fn on_deactivate<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    mut act: impl FnMut(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Subscription {
    let mut was_active = window.is_window_active();
    cx.observe_window_activation(window, move |view, window, cx| {
        if window.is_window_active() {
            was_active = true;
        } else if was_active {
            act(view, window, cx);
        }
    })
}

pub fn close(window: AnyWindowHandle, cx: &mut App) {
    // The window may already be gone; nothing to do then.
    let _ = window.update(cx, |_, window, cx| crate::motion::leave(window, cx));
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;

    fn screen() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(800.)))
    }

    fn origin(placement: Placement) -> Point<Pixels> {
        bounds(placement, px(200.), px(100.), px(8.), screen()).origin
    }

    #[test]
    fn hangs_below_the_bar() {
        let at = origin(Placement::Below {
            left: px(40.),
            top: px(30.),
        });
        assert_eq!(at, point(px(40.), px(38.)));
    }

    #[test]
    fn stays_on_the_screen() {
        let right = origin(Placement::Below {
            left: px(950.),
            top: px(30.),
        });
        assert_eq!(right.x, px(792.));
        let above = origin(Placement::Above {
            center_x: px(0.),
            bottom: px(700.),
        });
        assert_eq!(above, point(px(8.), px(592.)));
        let pointer = origin(Placement::At(point(px(100.), px(780.))));
        assert_eq!(pointer.y, px(680.));
    }
}
