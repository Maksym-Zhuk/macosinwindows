//! A small note under the top bar while Windows' own gestures with several
//! fingers are still on: both it and the shell would answer them. The shell
//! only reads the system settings; the user changes them (`SPEC.md` §11.1).

use std::path::PathBuf;

use config::AppTarget;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    TaskExt as _, Window, div, point, size,
};
use platform::window_style::SurfaceHandle;

use crate::{screens, strings, surface_options};

const SETTINGS_PAGE: &str = "ms-settings:devices-touchpad";

/// Shows the note when there is something to warn about.
pub fn show_if_needed(config_path: PathBuf, cx: &mut App) {
    let conflicting = platform::touchpad::system_gestures()
        .is_some_and(|system| system.three_finger_swipes || system.four_finger_swipes);
    if !conflicting {
        return;
    }
    let Some(screen) = screens::at_cursor(cx) else {
        return;
    };
    let theme = cx.global::<ui::Theme>();
    let bounds: Bounds<Pixels> = Bounds::new(
        point(
            screen.origin.x + (screen.size.width - theme.hint_width) / 2.,
            screen.origin.y + theme.topbar_height + theme.menu_gap,
        ),
        size(theme.hint_width, theme.hint_height),
    );
    let theme = cx.global::<ui::Theme>().clone();
    let offset = (0.0, -f32::from(theme.motion_offset));
    cx.open_window(surface_options(bounds), move |window, cx| {
        crate::motion::remember(window.window_handle().window_id(), offset, cx);
        match SurfaceHandle::of(window) {
            Ok(surface) => cx
                .foreground_executor()
                .spawn(async move {
                    let applied = surface.apply(
                        bounds.origin.x.into(),
                        bounds.origin.y.into(),
                        bounds.size.width.into(),
                        bounds.size.height.into(),
                    );
                    if let Err(error) = applied {
                        tracing::warn!(%error, "cannot style the gesture note");
                    }
                    let at = (bounds.origin.x.into(), bounds.origin.y.into());
                    crate::motion::appear(surface, at, offset, &theme);
                })
                .detach(),
            Err(error) => tracing::warn!(%error, "cannot style the gesture note"),
        }
        cx.new(|_| Hint { config_path })
    })
    .detach_and_log_err(cx);
}

struct Hint {
    config_path: PathBuf,
}

impl Hint {
    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        primary: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let theme = cx.global::<ui::Theme>();
        let hover_bg = theme.hover_bg;
        let button = div()
            .id(id)
            .h(theme.menu_row_height)
            .px(theme.spacing * 3.)
            .flex()
            .items_center()
            .rounded(theme.radius_control)
            .border_1()
            .border_color(theme.panel_border)
            .hover(move |style| style.bg(hover_bg))
            .child(SharedString::from(label))
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)));
        if primary {
            button.bg(theme.selected_bg).into_any_element()
        } else {
            button.into_any_element()
        }
    }
}

impl Render for Hint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.button(
            "settings",
            strings::get().open_touchpad_settings,
            true,
            cx,
            |_, window, cx| {
                cx.background_executor()
                    .spawn(async move {
                        let page = AppTarget::Uri {
                            uri: SETTINGS_PAGE.into(),
                        };
                        if let Err(error) = platform::launch::launch(&page) {
                            tracing::warn!(%error, "cannot open the touchpad settings");
                        }
                    })
                    .detach();
                crate::motion::leave(window, cx);
            },
        );
        let never = self.button(
            "never",
            strings::get().do_not_show_again,
            false,
            cx,
            |this, window, cx| {
                let path = this.config_path.clone();
                cx.background_executor()
                    .spawn(async move {
                        if let Err(error) = config::hide_gesture_hint(&path) {
                            tracing::warn!(%error, "cannot save the choice");
                        }
                    })
                    .detach();
                crate::motion::leave(window, cx);
            },
        );
        let close = self.button("close", strings::get().close, false, cx, |_, window, cx| {
            crate::motion::leave(window, cx);
        });
        let theme = cx.global::<ui::Theme>();

        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .p(theme.spacing * 3.)
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .child(strings::get().gesture_hint)
            .child(
                div()
                    .flex()
                    .gap(theme.spacing * 2.)
                    .child(settings)
                    .child(never)
                    .child(close),
            )
    }
}
