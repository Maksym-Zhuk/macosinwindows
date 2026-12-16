//! Folders of programs: what dragging an icon about does, and the small window
//! a folder opens as.

use std::path::PathBuf;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Pixels,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div, img,
};
use ui::TextInput;

use super::view::DockView;
use crate::popup::{self, Placement};
use crate::strings;

/// Where along an icon the pointer is, as a share of its length, that holds a
/// dragged icon over it instead of moving it past.
const HOLD_FROM: f32 = 0.35;
const HOLD_TO: f32 = 0.65;

/// What a dragged icon at `fraction` (0 to 1) of the icon number `over` makes
/// of the row, if it now stands at `from`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Stay,
    /// It goes to this place among the pinned things.
    Move(usize),
    /// It rests on the icon, which may take it in.
    Hold(usize),
}

/// Decides between moving past an icon and resting on it. Passing takes the
/// far side of an icon: dragging on, an icon is passed once the pointer is past
/// its middle part. `can_hold` tells whether a folder could be made there.
pub fn judge(from: usize, over: usize, fraction: f32, can_hold: bool) -> Verdict {
    if over == from {
        return Verdict::Stay;
    }
    if can_hold && (HOLD_FROM..=HOLD_TO).contains(&fraction) {
        return Verdict::Hold(over);
    }
    let place = if over > from {
        // Moving on: the icon is passed from its far side.
        if fraction > 0.5 { over } else { over - 1 }
    } else if fraction < 0.5 {
        over
    } else {
        over + 1
    };
    if place == from {
        Verdict::Stay
    } else {
        Verdict::Move(place)
    }
}

/// A program of a folder.
#[derive(Debug, Clone)]
pub struct Member {
    pub key: String,
    pub name: SharedString,
    pub icon: Option<PathBuf>,
    pub running: bool,
}

struct DraggedMember {
    index: usize,
    icon: Option<PathBuf>,
}

struct MemberPreview {
    icon: Option<PathBuf>,
}

impl Render for MemberPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = cx.global::<ui::Theme>().folder_icon_size;
        div()
            .size(size)
            .children(self.icon.clone().map(|path| img(path).size(size)))
    }
}

/// How big the window is for `count` programs.
pub fn window_size(count: usize, theme: &ui::Theme) -> (Pixels, Pixels) {
    let columns = count.clamp(1, theme.folder_columns);
    let rows = count.div_ceil(theme.folder_columns).max(1);
    let padding = theme.menu_padding * 2.;
    (
        theme.folder_cell_width * columns as f32 + padding + theme.spacing,
        theme.folder_title_height
            + theme.folder_cell_height * rows as f32
            + padding
            + theme.spacing,
    )
}

/// Opens the folder above (or beside) its icon.
pub fn open(
    id: u32,
    name: String,
    members: Vec<Member>,
    placement: Placement,
    screen: Bounds<Pixels>,
    dock: WeakEntity<DockView>,
    cx: &mut App,
) -> Task<anyhow::Result<AnyWindowHandle>> {
    let theme = cx.global::<ui::Theme>();
    let (width, height) = window_size(members.len(), theme);
    let bounds = popup::bounds(placement, width, height, theme.menu_gap, screen);
    popup::open(
        bounds,
        screen,
        placement.way(),
        move |window, cx| FolderView::new(id, name, members, dock, window, cx),
        cx,
    )
}

struct FolderView {
    id: u32,
    members: Vec<Member>,
    input: Entity<TextInput>,
    dock: WeakEntity<DockView>,
    focus: FocusHandle,
    closed: bool,
    _activation: Subscription,
}

impl FolderView {
    fn new(
        id: u32,
        name: String,
        members: Vec<Member>,
        dock: WeakEntity<DockView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextInput::new(strings::get().folder_name, cx);
            input.set_text(name, cx);
            input
        });
        window.focus(&input.focus_handle(cx), cx);
        let activation = popup::on_deactivate(window, cx, |this: &mut Self, window, cx| {
            this.finish(window, cx);
        });
        Self {
            id,
            members,
            input,
            dock,
            focus: cx.focus_handle(),
            closed: false,
            _activation: activation,
        }
    }

    /// Saves the name and goes.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        let name = self.input.read(cx).text().to_owned();
        let id = self.id;
        let _ = self
            .dock
            .update(cx, |dock, cx| dock.rename_folder(id, name, cx));
        crate::motion::leave(window, cx);
    }

    fn pick(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        self.finish(window, cx);
        let _ = self.dock.update(cx, |dock, cx| dock.open_member(&key, cx));
    }

    fn reorder(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.members.len() || to >= self.members.len() {
            return;
        }
        let member = self.members.remove(from);
        self.members.insert(to, member);
        let id = self.id;
        let _ = self
            .dock
            .update(cx, |dock, cx| dock.reorder_folder(id, from, to, cx));
        cx.notify();
    }
}

impl Render for FolderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>();
        let (icon_size, cell_width, cell_height) = (
            theme.folder_icon_size,
            theme.folder_cell_width,
            theme.folder_cell_height,
        );
        let cells: Vec<_> = self
            .members
            .iter()
            .enumerate()
            .map(|(index, member)| {
                let key = member.key.clone();
                let menu_key = member.key.clone();
                let icon = member.icon.clone();
                let hover_bg = theme.hover_bg;
                div()
                    .id(("member", index))
                    .w(cell_width)
                    .h(cell_height)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme.spacing)
                    .rounded(theme.radius_button)
                    .hover(move |style| style.bg(hover_bg))
                    .children(
                        icon.clone()
                            .map(|path| img(path).size(icon_size).flex_none()),
                    )
                    .child(
                        div()
                            .w(cell_width - theme.spacing * 4.)
                            .truncate()
                            .text_center()
                            .text_color(if member.running {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .child(member.name.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick(key.clone(), window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                            let at = window.bounds().origin + event.position;
                            this.finish(window, cx);
                            let key = menu_key.clone();
                            let _ = this
                                .dock
                                .update(cx, |dock, cx| dock.open_member_menu(&key, at, cx));
                        }),
                    )
                    .on_drag(
                        DraggedMember {
                            index,
                            icon: icon.clone(),
                        },
                        |dragged, _, _, cx| {
                            cx.new(|_| MemberPreview {
                                icon: dragged.icon.clone(),
                            })
                        },
                    )
                    .on_drop(cx.listener(move |this, dragged: &DraggedMember, _, cx| {
                        this.reorder(dragged.index, index, cx);
                    }))
            })
            .collect();

        div()
            .size_full()
            .flex()
            .flex_col()
            .p(theme.menu_padding)
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_button)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "escape" | "enter") {
                    this.finish(window, cx);
                }
            }))
            .child(
                div()
                    .h(theme.folder_title_height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.input.clone()),
            )
            .child(div().flex().flex_wrap().children(cells))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_over_itself_stays() {
        assert_eq!(judge(2, 2, 0.5, true), Verdict::Stay);
    }

    #[test]
    fn resting_in_the_middle_of_another_icon_holds_it() {
        assert_eq!(judge(0, 3, 0.5, true), Verdict::Hold(3));
        assert_eq!(judge(4, 1, 0.4, true), Verdict::Hold(1));
        // Where no folder can be made, the icon is passed instead.
        assert_eq!(judge(0, 3, 0.55, false), Verdict::Move(3));
    }

    #[test]
    fn moving_on_passes_an_icon_from_its_far_side() {
        // Dragged from the left: icons are passed once the pointer is past
        // their middle part.
        assert_eq!(judge(0, 1, 0.8, true), Verdict::Move(1));
        // Only its first part: not passed yet.
        assert_eq!(judge(0, 1, 0.2, true), Verdict::Stay);
        assert_eq!(judge(0, 3, 0.2, true), Verdict::Move(2));
        // From the right the far side is the left one.
        assert_eq!(judge(3, 2, 0.1, true), Verdict::Move(2));
        assert_eq!(judge(3, 2, 0.9, true), Verdict::Stay);
        assert_eq!(judge(4, 1, 0.9, true), Verdict::Move(2));
    }
}
