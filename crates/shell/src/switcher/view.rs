use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Context, Entity, IntoElement, ObjectFit, ParentElement as _, Render, RenderImage, Styled as _,
    StyledImage as _, Subscription, Window, div, ease_out_quint, img, px,
};
use platform::desktops::{self, DesktopId, DesktopInfo};
use platform::thumbnails::Thumbnail;
use platform::window_ops::{self, Frame};
use platform::window_style::SurfaceHandle;
use platform::windows_tracker::WindowInfo;

use super::raise_bars;
use crate::desktop::{Desktop, on_desktop};
use crate::frames::Frames;

/// Time for the new desktop to be drawn under the window before it goes.
const HOLD: Duration = Duration::from_millis(120);
/// The window goes even if the switch is never reported.
const GIVE_UP: Duration = Duration::from_secs(1);

/// One desktop, a screen wide.
struct Page {
    /// -1 for the desktop before the current one, 1 for the one after.
    offset: i32,
    wallpaper: Option<PathBuf>,
    /// Its windows at their places on the screen.
    windows: Vec<(Thumbnail, Frame)>,
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    Hidden,
    Following,
    Settling {
        start: Instant,
        from: f32,
        to: i32,
    },
    /// Waiting for Windows to show the desktop.
    Switching {
        to: DesktopId,
    },
}

pub struct SwitcherView {
    desktop: Entity<Desktop>,
    surface: Option<SurfaceHandle>,
    /// Size of the screen in logical pixels.
    screen: (f32, f32),
    phase: Phase,
    /// The index of the desktop the offsets are counted from.
    base: usize,
    /// In desktops, from the one at `base`.
    position: f32,
    pages: Vec<Page>,
    /// Screen-sized copies of the wallpapers, by their files. Decoded ahead of
    /// time: a slide is over before a picture could be read.
    wallpapers: HashMap<PathBuf, Arc<RenderImage>>,
    requested: HashSet<PathBuf>,
    /// Changes every time the window is shown.
    generation: u64,
    frames: Frames,
    _followed: Subscription,
}

/// Keeps `position` within the desktops there are, giving way a little past the
/// last one.
pub(crate) fn resist(position: f32, before: bool, after: bool, resistance: f32) -> f32 {
    let position = position.clamp(-1.0, 1.0);
    let open = if position < 0.0 { before } else { after };
    if open {
        position
    } else {
        position * resistance
    }
}

/// The desktop a swipe let go of at `position` ends on, counted from the one it
/// began on.
pub(crate) fn target(position: f32, velocity: f32) -> i32 {
    let direction = if position < 0.0 { -1 } else { 1 };
    let sign = direction as f32;
    if gestures::commits(position * sign, velocity * sign) {
        direction
    } else {
        0
    }
}

/// Where a slide that begins now is counted from: the index of the desktop at
/// offset 0 and the picture's position from it. One that is still running or
/// waiting for Windows is taken over where it is, so that a quick second swipe
/// goes on from there instead of being lost. `None` while fingers hold it.
fn restart(
    phase: Phase,
    base: usize,
    position: f32,
    state: &desktops::State,
) -> Option<(usize, f32)> {
    match phase {
        Phase::Hidden => Some((state.current, 0.0)),
        Phase::Following => None,
        // The desktop being slid to becomes the one slid from; the picture
        // stays where it is.
        Phase::Settling { to, .. } => {
            Some((base.checked_add_signed(to as isize)?, position - to as f32))
        }
        Phase::Switching { to } => state
            .desktops
            .iter()
            .position(|desktop| desktop.id == to)
            .map(|index| (index, 0.0)),
    }
}

impl SwitcherView {
    pub fn new(
        desktop: Entity<Desktop>,
        surface: Option<SurfaceHandle>,
        screen: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Self {
        let followed = cx.observe(&desktop, |this, _, cx| {
            this.load_wallpapers(cx);
            this.arrived(cx);
        });
        Self {
            desktop,
            surface,
            screen,
            phase: Phase::Hidden,
            base: 0,
            position: 0.0,
            pages: Vec::new(),
            wallpapers: HashMap::new(),
            requested: HashSet::new(),
            generation: 0,
            frames: Frames::default(),
            _followed: followed,
        }
    }

    /// Shows the current desktop with its neighbours beside it, or goes on from
    /// where an earlier slide is. False when there is nothing to slide to or
    /// fingers hold a slide already.
    pub fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(surface) = self.surface else {
            return false;
        };
        let desktop = self.desktop.read(cx);
        let state = &desktop.desktops;
        if state.desktops.len() < 2 {
            return false;
        }
        let Some((base, position)) = restart(self.phase, self.base, self.position, state) else {
            return false;
        };
        let windows = &desktop.snapshot.windows;
        let scale = surface.scale();
        // The window may have moved to a monitor of another size.
        let viewport = window.viewport_size();
        self.screen = (viewport.width.into(), viewport.height.into());
        let pages = [-1, 0, 1]
            .into_iter()
            .filter_map(|offset| {
                let index = base.checked_add_signed(offset as isize)?;
                let info = state.desktops.get(index)?;
                let current = index == state.current;
                Some(page(offset, info, current, windows, surface, scale))
            })
            .collect();
        self.pages = pages;
        self.base = base;
        self.position = position;
        self.phase = Phase::Following;
        self.generation += 1;
        cx.spawn(async move |this, cx| {
            surface.set_visible(true);
            surface.raise();
            cx.update(raise_bars);
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
        true
    }

    fn has(&self, offset: i32) -> bool {
        self.pages.iter().any(|page| page.offset == offset)
    }

    pub fn follow(&mut self, position: f32, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Following) {
            return;
        }
        let resistance = cx.global::<ui::Theme>().switcher_resistance;
        self.position = resist(position, self.has(-1), self.has(1), resistance);
        cx.notify();
    }

    pub fn release(&mut self, position: f32, velocity: f32, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Following) {
            return;
        }
        let mut to = target(position, velocity);
        if to != 0 && !self.has(to) {
            to = 0;
        }
        self.phase = Phase::Settling {
            start: Instant::now(),
            from: self.position,
            to,
        };
        cx.notify();
    }

    pub fn step(&mut self, step: i32, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(window, cx) {
            return;
        }
        if self.has(step) {
            self.phase = Phase::Settling {
                start: Instant::now(),
                from: self.position,
                to: step,
            };
        } else {
            self.hide(cx);
        }
    }

    /// The slide is over: switch, or just leave.
    fn settled(&mut self, to: i32, cx: &mut Context<Self>) {
        let state = &self.desktop.read(cx).desktops;
        let current = state.current;
        let target = self
            .base
            .checked_add_signed(to as isize)
            .and_then(|index| Some((index, state.desktops.get(index)?.id)));
        let Some((_, desktop)) = target.filter(|&(index, _)| index != current) else {
            // Where Windows is already: nothing to switch.
            self.hide(cx);
            return;
        };
        self.phase = Phase::Switching { to: desktop };
        desktops::switch_now(desktop);
        self.hide_after(GIVE_UP, cx);
    }

    /// Windows reports the desktop we slid to.
    fn arrived(&mut self, cx: &mut Context<Self>) {
        let Phase::Switching { to } = self.phase else {
            return;
        };
        let state = &self.desktop.read(cx).desktops;
        if state.desktops.get(state.current).map(|desktop| desktop.id) == Some(to) {
            self.hide_after(HOLD, cx);
        }
    }

    fn hide_after(&self, delay: Duration, cx: &mut Context<Self>) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.hide(cx);
                }
            });
        })
        .detach();
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Hidden) {
            return;
        }
        self.phase = Phase::Hidden;
        self.frames.finished("switcher");
        // Kept until the window is gone, so that it does not show empty.
        let pages = std::mem::take(&mut self.pages);
        let surface = self.surface;
        cx.foreground_executor()
            .spawn(async move {
                if let Some(surface) = surface {
                    surface.set_visible(false);
                }
                drop(pages);
            })
            .detach();
        cx.notify();
    }

    fn load_wallpapers(&mut self, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        let scale = surface.scale();
        let size = (
            (self.screen.0 * scale) as u32,
            (self.screen.1 * scale) as u32,
        );
        let wanted: Vec<PathBuf> = self
            .desktop
            .read(cx)
            .desktops
            .desktops
            .iter()
            .filter_map(|desktop| desktop.wallpaper.clone())
            .filter(|path| self.requested.insert(path.clone()))
            .collect();
        if wanted.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    wanted
                        .into_iter()
                        .filter_map(|path| {
                            let pixels = platform::icons::image_bgra(&path, size.0, size.1)
                                .inspect_err(|error| {
                                    tracing::warn!(%error, path = %path.display(), "no preview");
                                })
                                .ok()?;
                            let image = RenderImage::new(vec![image::Frame::new(pixels)]);
                            Some((path, Arc::new(image)))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.wallpapers.extend(loaded);
                cx.notify();
            });
        })
        .detach();
    }
}

/// The page of a desktop, its windows registered back to front.
fn page(
    offset: i32,
    info: &DesktopInfo,
    current: bool,
    windows: &[WindowInfo],
    surface: SurfaceHandle,
    scale: f32,
) -> Page {
    let here = |window: &&WindowInfo| on_desktop(window, info.id, current);
    let (left, top) = surface.monitor().map_or((0.0, 0.0), |monitor| {
        (monitor.left as f32, monitor.top as f32)
    });
    let windows = windows
        .iter()
        .rev()
        .filter(here)
        .filter_map(|window| {
            let frame = window_ops::frame(window.id)?;
            let frame = Frame {
                x: (frame.x - left) / scale,
                y: (frame.y - top) / scale,
                width: frame.width / scale,
                height: frame.height / scale,
            };
            let thumbnail = Thumbnail::register(surface, window.id).ok()?;
            Some((thumbnail, frame))
        })
        .collect();
    Page {
        offset,
        wallpaper: info.wallpaper.clone(),
        windows,
    }
}

impl Render for SwitcherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<ui::Theme>();
        let duration = theme.switcher_duration;
        let stride = self.screen.0 + f32::from(theme.switcher_gap);
        let background = theme.switcher_bg;

        if matches!(self.phase, Phase::Settling { .. }) {
            self.frames.drawn();
        } else {
            self.frames.finished("switcher");
        }
        if let Phase::Settling { start, from, to } = self.phase {
            let time = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
            self.position = from + (to as f32 - from) * ease_out_quint()(time);
            if time < 1.0 {
                window.request_animation_frame();
            } else {
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        if matches!(this.phase, Phase::Settling { .. }) {
                            this.settled(to, cx);
                        }
                    });
                });
            }
        }

        let mut children = Vec::new();
        for page in &self.pages {
            let left = (page.offset as f32 - self.position) * stride;
            for (thumbnail, frame) in &page.windows {
                thumbnail.show(
                    Frame {
                        x: frame.x + left,
                        ..*frame
                    },
                    1.0,
                );
            }
            let picture = page
                .wallpaper
                .as_ref()
                .and_then(|path| self.wallpapers.get(path))
                .map(|path| img(path.clone()).size_full().object_fit(ObjectFit::Cover));
            children.push(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(0.))
                    .w(px(self.screen.0))
                    .h(px(self.screen.1))
                    .overflow_hidden()
                    .children(picture),
            );
        }

        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(background)
            .children(children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_gives_way_only_a_little_past_the_last_desktop() {
        assert_eq!(resist(0.4, false, true, 0.2), 0.4);
        assert_eq!(resist(-0.5, false, true, 0.2), -0.1);
        assert_eq!(resist(1.7, true, true, 0.2), 1.0);
    }

    fn desktops_of(ids: &[u128], current: usize) -> desktops::State {
        desktops::State {
            desktops: ids
                .iter()
                .map(|&id| DesktopInfo {
                    id: DesktopId::from_raw(id),
                    name: String::new(),
                    wallpaper: None,
                })
                .collect(),
            current,
        }
    }

    #[test]
    fn a_new_slide_goes_on_from_where_the_last_one_was() {
        let state = desktops_of(&[1, 2, 3, 4], 1);
        // From rest it starts at the desktop on screen.
        assert_eq!(restart(Phase::Hidden, 0, 0.0, &state), Some((1, 0.0)));
        // Fingers already hold a slide.
        assert_eq!(restart(Phase::Following, 1, 0.3, &state), None);
        // Sliding one desktop on, 60 % there: the next slide starts from that
        // desktop with the picture 40 % short of it.
        let settling = Phase::Settling {
            start: Instant::now(),
            from: 0.0,
            to: 1,
        };
        let (base, position) = restart(settling, 1, 0.6, &state).unwrap();
        assert_eq!(base, 2);
        assert!((position + 0.4).abs() < 1e-6);
        // Windows still going to the desktop: counted from it.
        let waiting = Phase::Switching {
            to: DesktopId::from_raw(4),
        };
        assert_eq!(restart(waiting, 1, 1.0, &state), Some((3, 0.0)));
    }

    #[test]
    fn a_released_swipe_ends_on_one_side_or_stays() {
        assert_eq!(target(0.6, 0.0), 1);
        assert_eq!(target(-0.6, 0.0), -1);
        assert_eq!(target(0.1, 0.0), 0);
        assert_eq!(target(-0.1, -3.0), -1);
        assert_eq!(target(0.6, -3.0), 0);
    }
}
