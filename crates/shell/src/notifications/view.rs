use std::time::Duration;

use config::AppTarget;
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    Window, div, px,
};
use platform::clock::{self, Date, Now};
use platform::notifications::{self, Access, Notification};
use platform::window_style::SurfaceHandle;

use super::calendar;
use crate::popup;
use crate::strings;

/// How often the list is read again while the panel is open.
const POLL: Duration = Duration::from_secs(2);
/// Positions of the slide into view.
const WINDOWS_CENTRE: &str = "ms-actioncenter:";

const GLYPH_BACK: &str = "\u{E76B}";
const GLYPH_FORWARD: &str = "\u{E76C}";
const GLYPH_CLOSE: &str = "\u{E711}";

/// The notifications of one program.
struct Group {
    app: String,
    items: Vec<Notification>,
}

/// Groups by program, in the order of each one's newest notification.
fn group(notifications: &[Notification]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for notification in notifications {
        match groups
            .iter_mut()
            .find(|group| group.app == notification.app)
        {
            Some(group) => group.items.push(notification.clone()),
            None => groups.push(Group {
                app: notification.app.clone(),
                items: vec![notification.clone()],
            }),
        }
    }
    groups
}

pub struct CentreView {
    now: Now,
    today: Date,
    /// The month on screen.
    year: u16,
    month: u8,
    month_title: String,
    weekdays: [String; 7],
    first_weekday: u8,
    access: Option<Access>,
    notifications: Vec<Notification>,
    focus: FocusHandle,
    _refresh: Task<()>,
    _subscriptions: [Subscription; 1],
}

fn in_background(cx: &gpui::App, work: impl FnOnce() + Send + 'static) {
    cx.background_executor()
        .spawn(async move { work() })
        .detach();
}

fn launch(target: AppTarget, cx: &gpui::App) {
    in_background(cx, move || {
        if let Err(error) = platform::launch::launch(&target) {
            tracing::warn!(%error, ?target, "cannot open");
        }
    });
}

impl CentreView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let left =
            popup::on_deactivate(window, cx, |_, window, cx| crate::motion::leave(window, cx));

        if let Ok(surface) = SurfaceHandle::of(window) {
            cx.spawn(async move |_, _| {
                // A gesture gives no input to this process: take the focus, so
                // that the panel can close when it moves elsewhere.
                surface.show_focused();
            })
            .detach();
        }

        let refresh = cx.spawn(async move |this, cx| {
            loop {
                let (access, list) = cx
                    .background_executor()
                    .spawn(async {
                        let access = notifications::access();
                        let list = (access == Access::Allowed)
                            .then(|| {
                                notifications::list()
                                    .inspect_err(|error| {
                                        tracing::warn!(%error, "cannot read notifications");
                                    })
                                    .ok()
                            })
                            .flatten()
                            .unwrap_or_default();
                        (access, list)
                    })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    let now = clock::now();
                    if this.access != Some(access) || this.notifications != list || this.now != now
                    {
                        this.access = Some(access);
                        this.notifications = list;
                        this.now = now;
                        this.today = clock::today();
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
                cx.background_executor().timer(POLL).await;
            }
        });

        let today = clock::today();
        Self {
            now: clock::now(),
            today,
            year: today.year,
            month: today.month,
            month_title: clock::month_title(today.year, today.month),
            weekdays: clock::weekday_names(),
            first_weekday: clock::first_weekday(),
            access: None,
            notifications: Vec::new(),
            focus,
            _refresh: refresh,
            _subscriptions: [left],
        }
    }

    fn show_month(&mut self, step: i32, cx: &mut Context<Self>) {
        (self.year, self.month) = calendar::shift(self.year, self.month, step);
        self.month_title = clock::month_title(self.year, self.month);
        cx.notify();
    }

    fn remove(&mut self, id: u32, cx: &mut Context<Self>) {
        // Taken off the list at once; the next reading confirms it.
        self.notifications
            .retain(|notification| notification.id != id);
        in_background(cx, move || {
            if let Err(error) = notifications::remove(id) {
                tracing::warn!(%error, "cannot remove a notification");
            }
        });
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.notifications.clear();
        in_background(cx, || {
            if let Err(error) = notifications::clear() {
                tracing::warn!(%error, "cannot clear the notifications");
            }
        });
        cx.notify();
    }

    fn icon_button(
        theme: &ui::Theme,
        id: impl Into<gpui::ElementId>,
        glyph: &'static str,
    ) -> gpui::Stateful<gpui::Div> {
        let hover_bg = theme.hover_bg;
        div()
            .id(id)
            .size(theme.menu_row_height)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_control)
            .hover(move |style| style.bg(hover_bg))
            .font_family(ui::ICON_FONT)
            .child(glyph)
    }

    fn text_button(
        theme: &ui::Theme,
        id: &'static str,
        label: &'static str,
    ) -> gpui::Stateful<gpui::Div> {
        let hover_bg = theme.hover_bg;
        div()
            .id(id)
            .h(theme.menu_row_height)
            .px(theme.spacing * 3.)
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_control)
            .border_1()
            .border_color(theme.panel_border)
            .hover(move |style| style.bg(hover_bg))
            .child(label)
    }

    fn calendar(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let back = Self::icon_button(theme, "previous-month", GLYPH_BACK)
            .on_click(cx.listener(|this, _, _, cx| this.show_month(-1, cx)));
        let forward = Self::icon_button(theme, "next-month", GLYPH_FORWARD)
            .on_click(cx.listener(|this, _, _, cx| this.show_month(1, cx)));
        let header = div()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.month_title.clone()),
            )
            .child(back)
            .child(forward);

        let cell = || {
            div()
                .flex_1()
                .h(theme.calendar_cell_height)
                .flex()
                .items_center()
                .justify_center()
        };
        let names = (0..7).map(|offset| {
            let day = (usize::from(self.first_weekday) + offset) % 7;
            cell()
                .text_color(theme.text_secondary)
                .child(self.weekdays[day].clone())
        });
        let this_month = (self.year, self.month) == (self.today.year, self.today.month);
        let weeks = calendar::weeks(self.year, self.month, self.first_weekday);
        let rows = weeks.into_iter().map(|week| {
            div().flex().children(week.map(|day| {
                let today = this_month && day == Some(self.today.day);
                let number = div()
                    .size(theme.calendar_cell_height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.calendar_cell_height / 2.)
                    .children(day.map(|day| day.to_string()));
                let number = if today {
                    number.bg(theme.accent).text_color(theme.on_accent)
                } else {
                    number
                };
                cell().child(number)
            }))
        });

        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(header)
            .child(div().flex().children(names))
            .children(rows)
            .into_any_element()
    }

    fn card(
        &self,
        theme: &ui::Theme,
        notification: &Notification,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = notification.id;
        let aumid = notification.aumid.clone();
        let hover_bg = theme.hover_bg;
        let close = Self::icon_button(theme, ("remove", id as usize), GLYPH_CLOSE)
            .text_color(theme.text_secondary)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.remove(id, cx);
            }));
        let body = (!notification.body.is_empty()).then(|| {
            div()
                .line_clamp(3)
                .text_ellipsis()
                .text_color(theme.text_secondary)
                .child(notification.body.clone())
        });

        div()
            .id(("notification", id as usize))
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme.spacing)
            .p(theme.spacing * 2.)
            .rounded(theme.radius_button)
            .bg(theme.placeholder_bg)
            .hover(move |style| style.bg(hover_bg))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.spacing * 2.)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(notification.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.text_secondary)
                            .child(clock::moment(notification.created)),
                    )
                    .child(close),
            )
            .children(body)
            .on_click(cx.listener(move |this, _, window, cx| {
                // Windows gives a program no way to run the toast's own action.
                if let Some(app) = aumid.clone() {
                    launch(AppTarget::Aumid { id: app }, cx);
                    this.remove(id, cx);
                    crate::motion::leave(window, cx);
                }
            }))
            .into_any_element()
    }

    fn notification_list(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut children: Vec<AnyElement> = Vec::new();
        let message = |text: &'static str| {
            div()
                .py(theme.spacing * 4.)
                .flex()
                .justify_center()
                .text_color(theme.text_secondary)
                .child(text)
                .into_any_element()
        };
        match self.access {
            None => {}
            Some(Access::Unasked) => {
                children.push(
                    Self::text_button(theme, "allow", strings::get().allow_notifications)
                        .on_click(|_, _, cx| {
                            in_background(cx, || {
                                notifications::request_access();
                            });
                        })
                        .into_any_element(),
                );
            }
            Some(Access::Denied) => {
                children.push(message(strings::get().notifications_denied));
                children.push(
                    Self::text_button(
                        theme,
                        "windows-centre",
                        strings::get().windows_notifications,
                    )
                    .on_click(|_, window, cx| {
                        launch(
                            AppTarget::Uri {
                                uri: WINDOWS_CENTRE.into(),
                            },
                            cx,
                        );
                        crate::motion::leave(window, cx);
                    })
                    .into_any_element(),
                );
            }
            Some(Access::Allowed) if self.notifications.is_empty() => {
                children.push(message(strings::get().no_notifications));
            }
            Some(Access::Allowed) => {
                for group in group(&self.notifications) {
                    let name = if group.app.is_empty() {
                        strings::get().unknown_app.to_owned()
                    } else {
                        group.app
                    };
                    children.push(
                        div()
                            .flex_none()
                            .pt(theme.spacing * 2.)
                            .text_color(theme.text_secondary)
                            .child(name)
                            .into_any_element(),
                    );
                    for notification in &group.items {
                        children.push(self.card(theme, notification, cx));
                    }
                }
            }
        }
        children
    }
}

impl Render for CentreView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>().clone();
        let calendar = self.calendar(&theme, cx);
        let list = self.notification_list(&theme, cx);
        let clear = (!self.notifications.is_empty()).then(|| {
            Self::text_button(&theme, "clear", strings::get().clear_all)
                .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(theme.spacing * 3.)
            .p(theme.spacing * 3.)
            .bg(theme.flyout_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    crate::motion::leave(window, cx);
                }
            }))
            .child(
                div()
                    .flex_none()
                    .child(
                        div()
                            .text_size(theme.clock_text_size)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.now.time.clone()),
                    )
                    .child(
                        div()
                            .text_color(theme.text_secondary)
                            .child(self.now.date.clone()),
                    ),
            )
            .child(calendar)
            .child(div().flex_none().h(px(1.)).w_full().bg(theme.separator))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(strings::get().notifications),
                    )
                    .children(clear),
            )
            .child(
                div()
                    .id("notifications")
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .gap(theme.spacing * 2.)
                    .overflow_y_scroll()
                    .children(list),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_are_grouped_by_their_program_newest_first() {
        let notification = |id, app: &str| Notification {
            id,
            app: app.into(),
            aumid: None,
            title: String::new(),
            body: String::new(),
            created: 0,
        };
        let groups = group(&[
            notification(1, "Mail"),
            notification(2, "Chat"),
            notification(3, "Mail"),
        ]);
        let shape: Vec<(&str, Vec<u32>)> = groups
            .iter()
            .map(|group| {
                (
                    group.app.as_str(),
                    group.items.iter().map(|n| n.id).collect(),
                )
            })
            .collect();
        assert_eq!(shape, [("Mail", vec![1, 3]), ("Chat", vec![2])]);
    }
}
