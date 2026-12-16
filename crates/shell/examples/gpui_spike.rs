//! Checks what GPUI can do on Windows.
//! `cargo run -p shell --example gpui_spike -- [blurred|transparent|mica]`

use gpui::{
    App, AppContext as _, Bounds, Context, ExternalPaths, IntoElement, Render, TaskExt as _,
    Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point,
    prelude::*, px, rgba, size,
};
use gpui_platform::application;

struct Spike {
    mode: String,
    status: String,
    clicks: u32,
}

impl Render for Spike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = format!(
            "{} | clicks {} | scale {} | {}",
            self.mode,
            self.clicks,
            window.scale_factor(),
            self.status
        );
        div()
            .id("spike")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x20202080))
            .text_color(rgba(0xffffffff))
            .hover(|style| style.bg(rgba(0x303030a0)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.clicks += 1;
                cx.notify();
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.status = format!("dropped {:?}", paths.paths());
                cx.notify();
            }))
            .child(label)
    }
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "blurred".into());
    let background = match mode.as_str() {
        "transparent" => WindowBackgroundAppearance::Transparent,
        "mica" => WindowBackgroundAppearance::MicaAltBackdrop,
        _ => WindowBackgroundAppearance::Blurred,
    };

    application().run(move |cx: &mut App| {
        let display = cx.primary_display().expect("no display");
        let area = display.visible_bounds();
        println!("display {:?} visible {:?}", display.bounds(), area);

        let window_size = size(px(520.), px(72.));
        let origin = point(
            area.center().x - window_size.width / 2.,
            area.bottom() - window_size.height - px(8.),
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, window_size))),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: background,
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let surface = platform::window_style::SurfaceHandle::of(&*window);
            cx.foreground_executor()
                .spawn(async move {
                    let result = surface.and_then(|surface| surface.apply(600., 890., 520., 72.));
                    if let Err(error) = result {
                        eprintln!("surface: {error}");
                    }
                })
                .detach();
            cx.new(|_| Spike {
                mode,
                status: "drop a file here".into(),
                clicks: 0,
            })
        })
        .detach_and_log_err(cx);
    });
}
