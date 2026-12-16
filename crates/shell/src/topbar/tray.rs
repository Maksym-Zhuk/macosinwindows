//! The icons of programs that run in the background, folded into one arrow in
//! the bar (`SPEC.md` §4). `platform::tray` collects them; this shows them.

use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Global,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, RenderImage,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, img, px,
};
use image::RgbaImage;
use platform::tray::{self, Click, Icon, Key};
use platform::window_style::SurfaceHandle;

use crate::strings;
use crate::surfaces::Resources;

/// The system's own icons, which the bar shows itself.
const OWN_PROGRAM: &str = "explorer.exe";

/// An icon with its picture ready to draw.
#[derive(Clone)]
pub struct Shown {
    pub icon: Icon,
    pub picture: Option<Arc<RenderImage>>,
}

#[derive(Default)]
pub struct TrayState {
    pub icons: Vec<Shown>,
}

struct Model(Entity<TrayState>);

impl Global for Model {}

fn render_image(image: &RgbaImage) -> Arc<RenderImage> {
    let mut bgra = image.clone();
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(bgra)]))
}

impl TrayState {
    fn set(&mut self, icons: Vec<Icon>, cx: &mut Context<Self>) {
        let old = std::mem::take(&mut self.icons);
        self.icons = icons
            .into_iter()
            .filter(|icon| icon.program != OWN_PROGRAM)
            .map(|icon| {
                // The picture of an icon that did not change is kept.
                let kept = old.iter().find(|shown| {
                    shown.icon.key == icon.key
                        && match (&shown.icon.image, &icon.image) {
                            (Some(before), Some(now)) => Arc::ptr_eq(before, now),
                            _ => false,
                        }
                });
                let picture = match (&icon.image, kept) {
                    (_, Some(kept)) => kept.picture.clone(),
                    (Some(image), None) => Some(render_image(image)),
                    (None, None) => None,
                };
                Shown { icon, picture }
            })
            .collect();
        cx.notify();
    }
}

/// Makes the model the bar and the popup read, and starts the tray if the
/// settings want it.
pub fn init(cx: &mut App) {
    let state = cx.new(|_| TrayState::default());
    cx.set_global(Model(state));
    follow_config(cx);
}

pub fn model(cx: &App) -> Option<Entity<TrayState>> {
    cx.try_global::<Model>().map(|model| model.0.clone())
}

/// Starts or stops the tray as the settings say.
pub fn follow_config(cx: &mut App) {
    let wanted = cx.global::<Resources>().config.topbar.tray;
    let Some(state) = model(cx) else {
        return;
    };
    if wanted && !tray::started() {
        let (sender, receiver) = async_channel::unbounded();
        tray::start(move |icons| sender.send_blocking(icons).is_ok());
        let updated = state.downgrade();
        cx.spawn(async move |cx| {
            while let Ok(icons) = receiver.recv().await {
                let alive = updated.update(cx, |state, cx| state.set(icons, cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    } else if !wanted && tray::started() {
        tray::stop();
        state.update(cx, |state, cx| {
            state.icons.clear();
            cx.notify();
        });
    }
}

/// Which icons stand in the bar and which are folded, as indices into `icons`.
pub fn split(programs: &[&str], shown: &[String]) -> (Vec<usize>, Vec<usize>) {
    (0..programs.len()).partition(|&index| shown.iter().any(|name| name == programs[index]))
}

/// The icons in the bar and the folded ones.
pub fn parts<'a>(state: &'a TrayState, shown: &[String]) -> (Vec<&'a Shown>, Vec<&'a Shown>) {
    let programs: Vec<&str> = state
        .icons
        .iter()
        .map(|shown| shown.icon.program.as_str())
        .collect();
    let (bar, folded) = split(&programs, shown);
    (
        bar.into_iter().map(|index| &state.icons[index]).collect(),
        folded
            .into_iter()
            .map(|index| &state.icons[index])
            .collect(),
    )
}

/// Tells the program of an icon about a click, where the pointer is.
pub fn click(key: Key, click: Click) {
    tray::click(key, click, tray::cursor());
}

/// Puts the icons of a program in the bar, or folds them.
pub fn set_shown(program: &str, shown: bool, cx: &mut App) {
    let resources = cx.global_mut::<Resources>();
    let list = &mut resources.config.topbar.tray_shown;
    list.retain(|name| name != program);
    if shown {
        list.push(program.to_owned());
    }
    let list = list.clone();
    let path = resources.config_path.clone();
    cx.background_executor()
        .spawn(async move {
            let saved = config::update(&path, |config| config.topbar.tray_shown = list);
            if let Err(error) = saved {
                tracing::warn!(%error, "cannot save the tray icons");
            }
        })
        .detach();
}

/// The name of an icon, shown when the pointer rests on it.
pub struct Tip(pub SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<ui::Theme>();
        div()
            .px(theme.spacing * 2.)
            .py(theme.spacing)
            .rounded(theme.radius_control)
            .bg(theme.flyout_bg)
            .border_1()
            .border_color(theme.panel_border)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .child(self.0.clone())
    }
}

/// The picture of an icon, or a plain square while it has none.
pub fn picture(shown: &Shown, theme: &ui::Theme) -> AnyElement {
    match &shown.picture {
        Some(image) => img(image.clone())
            .size(theme.tray_icon_size)
            .into_any_element(),
        None => div()
            .size(theme.tray_icon_size)
            .rounded(theme.radius_control)
            .bg(theme.placeholder_bg)
            .into_any_element(),
    }
}

/// The text of a tooltip for an icon.
pub fn tip_of(shown: &Shown) -> SharedString {
    if shown.icon.tip.is_empty() {
        shown.icon.program.clone().into()
    } else {
        shown.icon.tip.clone().into()
    }
}

/// An icon being dragged between the bar and the fold.
struct DraggedIcon {
    program: String,
    shown: bool,
}

struct IconGhost(Option<Arc<RenderImage>>);

impl Render for IconGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = cx.global::<ui::Theme>().tray_icon_size;
        div()
            .size(size)
            .children(self.0.clone().map(|image| img(image).size(size)))
    }
}

/// The popup under the arrow: the icons in the bar, and the folded ones.
pub struct TrayView {
    state: Entity<TrayState>,
    focus: FocusHandle,
    height: Pixels,
    surface: Option<SurfaceHandle>,
    _subscriptions: Vec<Subscription>,
}

impl TrayView {
    pub fn new(state: Entity<TrayState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe_global::<Resources>(|_, cx| cx.notify()),
            crate::popup::on_deactivate(window, cx, |_, window, cx| {
                crate::motion::leave(window, cx);
            }),
        ];
        Self {
            state,
            focus,
            height: px(0.),
            surface: SurfaceHandle::of(window).ok(),
            _subscriptions: subscriptions,
        }
    }

    fn rows(count: usize, columns: usize) -> usize {
        count.div_ceil(columns).max(1)
    }

    /// The width and height of the popup for the icons it holds now.
    pub fn size(state: &TrayState, shown: &[String], theme: &ui::Theme) -> (Pixels, Pixels) {
        let (bar, folded) = parts(state, shown);
        let pad = theme.spacing * 3.;
        let heading = theme.quick_row_height;
        let grid = |count: usize| theme.tray_cell * Self::rows(count, theme.tray_columns) as f32;
        let width = theme.tray_cell * theme.tray_columns as f32 + pad * 2. + px(2.);
        let height = heading * 2. + grid(bar.len()) + grid(folded.len()) + pad * 2. + px(2.);
        (width, height)
    }

    fn section(
        &self,
        title: &'static str,
        icons: Vec<Shown>,
        in_bar: bool,
        theme: &ui::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let columns = theme.tray_columns;
        let hover_bg = theme.hover_bg;
        let cells: Vec<AnyElement> = icons
            .into_iter()
            .enumerate()
            .map(|(index, shown)| {
                let shown = &shown;
                let key = shown.icon.key;
                let program = shown.icon.program.clone();
                let ghost = shown.picture.clone();
                let tip = tip_of(shown);
                let hover_bg = theme.hover_bg;
                div()
                    .id((if in_bar { "bar-icon" } else { "folded-icon" }, index))
                    .size(theme.tray_cell)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius_control)
                    .hover(move |style| style.bg(hover_bg))
                    .child(picture(shown, theme))
                    .tooltip(move |_, cx| {
                        let tip = tip.clone();
                        cx.new(|_| Tip(tip)).into()
                    })
                    .on_click(cx.listener(move |_, event: &gpui::ClickEvent, window, cx| {
                        let kind = if event.click_count() >= 2 {
                            Click::Double
                        } else {
                            Click::Left
                        };
                        click(key, kind);
                        crate::motion::leave(window, cx);
                    }))
                    .on_aux_click(cx.listener(move |_, event: &gpui::ClickEvent, window, cx| {
                        let kind = if event.is_middle_click() {
                            Click::Middle
                        } else {
                            Click::Right
                        };
                        click(key, kind);
                        crate::motion::leave(window, cx);
                    }))
                    .on_drag(
                        DraggedIcon {
                            program,
                            shown: in_bar,
                        },
                        move |_, _, _, cx| cx.new(|_| IconGhost(ghost.clone())),
                    )
                    .into_any_element()
            })
            .collect();
        let empty = cells.is_empty();
        let rows = Self::rows(cells.len(), columns);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(theme.quick_row_height)
                    .flex()
                    .items_center()
                    .text_color(theme.text_secondary)
                    .child(title),
            )
            .child(
                div()
                    .id(if in_bar { "tray-bar" } else { "tray-folded" })
                    .h(theme.tray_cell * rows as f32)
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .rounded(theme.radius_control)
                    .children(cells)
                    .children(empty.then(|| {
                        div()
                            .h(theme.tray_cell)
                            .flex()
                            .items_center()
                            .text_color(theme.text_secondary)
                            .child(strings::get().tray_drop_here)
                    }))
                    .drag_over::<DraggedIcon>(move |style, _, _, _| style.bg(hover_bg))
                    .on_drop(cx.listener(move |_, dragged: &DraggedIcon, _, cx| {
                        if dragged.shown != in_bar {
                            set_shown(&dragged.program, in_bar, cx);
                        }
                    })),
            )
            .into_any_element()
    }
}

impl Render for TrayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>().clone();
        let shown = cx.global::<Resources>().config.topbar.tray_shown.clone();
        let (width, height) = Self::size(self.state.read(cx), &shown, &theme);
        if height != self.height {
            self.height = height;
            if let Some(surface) = self.surface {
                // Window messages must not be sent from inside an update.
                cx.foreground_executor()
                    .spawn(async move { surface.resize(width.into(), height.into()) })
                    .detach();
            }
        }
        let (bar, folded) = {
            let (bar, folded) = parts(self.state.read(cx), &shown);
            (
                bar.into_iter().cloned().collect::<Vec<_>>(),
                folded.into_iter().cloned().collect::<Vec<_>>(),
            )
        };
        let (bar, folded) = (
            self.section(strings::get().tray_in_bar, bar, true, &theme, cx),
            self.section(strings::get().tray_folded, folded, false, &theme, cx),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .p(theme.spacing * 3.)
            .bg(theme.flyout_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    crate::motion::leave(window, cx);
                }
            }))
            .child(bar)
            .child(folded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_of_chosen_programs_stand_in_the_bar() {
        let programs = ["telegram.exe", "onedrive.exe", "telegram.exe", "zoom.exe"];
        let shown = vec!["telegram.exe".to_owned()];
        assert_eq!(split(&programs, &shown), (vec![0, 2], vec![1, 3]));
        assert_eq!(split(&programs, &[]), (vec![], vec![0, 1, 2, 3]));
        assert_eq!(split(&[], &shown), (vec![], vec![]));
    }
}
