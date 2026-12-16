//! Live pictures of other windows, drawn by the compositor on top of a shell
//! window (`DwmRegisterThumbnail`). They lie above everything the window paints
//! itself, and above the thumbnails registered before them.

use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

use crate::window_ops::{self, Frame};
use crate::window_style::SurfaceHandle;
use crate::windows_tracker::WindowId;

/// A registered picture; dropping it takes it off the screen.
#[derive(Debug)]
pub struct Thumbnail {
    id: isize,
    source: WindowId,
    destination: SurfaceHandle,
}

impl Thumbnail {
    /// Nothing is shown until [`Thumbnail::show`] is called.
    pub fn register(
        destination: SurfaceHandle,
        source: WindowId,
    ) -> windows::core::Result<Thumbnail> {
        // SAFETY: a stale window yields an error.
        let id = unsafe { DwmRegisterThumbnail(destination.hwnd(), source.hwnd()) }?;
        Ok(Self {
            id,
            source,
            destination,
        })
    }

    /// Draws the picture inside `target`, given in logical pixels of the
    /// destination window.
    pub fn show(&self, target: Frame, opacity: f32) {
        self.show_part(target, target, opacity);
    }

    /// Like [`Thumbnail::show`], but only `part` of `target` is drawn: what
    /// something laid over the rest hides is cut off.
    pub fn show_part(&self, target: Frame, part: Frame, opacity: f32) {
        if part.width < 0.5 || part.height < 0.5 {
            self.hide();
            return;
        }
        let scale = self.destination.scale();
        let edge = |value: f32| (value * scale).round() as i32;
        let mut flags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY;
        let mut source = self.visible_part();
        if part != target {
            // SAFETY: the id is registered.
            let whole = unsafe { DwmQueryThumbnailSourceSize(self.id) }.ok();
            let base = source.or_else(|| {
                whole.map(|size| RECT {
                    left: 0,
                    top: 0,
                    right: size.cx,
                    bottom: size.cy,
                })
            });
            source = base.map(|base| cut(base, target, part));
        }
        if source.is_some() {
            flags |= DWM_TNP_RECTSOURCE;
        }
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: flags,
            rcDestination: RECT {
                left: edge(part.x),
                top: edge(part.y),
                right: edge(part.x + part.width),
                bottom: edge(part.y + part.height),
            },
            rcSource: source.unwrap_or_default(),
            opacity: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            fVisible: true.into(),
            ..Default::default()
        };
        self.update(&properties);
    }

    pub fn hide(&self) {
        self.update(&DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE,
            fVisible: false.into(),
            ..Default::default()
        });
    }

    fn update(&self, properties: &DWM_THUMBNAIL_PROPERTIES) {
        // SAFETY: the structure is initialised and the id is registered.
        if let Err(error) = unsafe { DwmUpdateThumbnailProperties(self.id, properties) } {
            tracing::debug!(%error, window = ?self.source, "cannot update a thumbnail");
        }
    }

    /// The part of the source without the invisible resize borders, when the
    /// picture includes them.
    fn visible_part(&self) -> Option<RECT> {
        let frame = window_ops::frame(self.source)?;
        let mut outer = RECT::default();
        // SAFETY: valid out pointer; a stale window yields an error.
        unsafe { GetWindowRect(self.source.hwnd(), &mut outer) }.ok()?;
        // SAFETY: the id is registered.
        let size: SIZE = unsafe { DwmQueryThumbnailSourceSize(self.id) }.ok()?;
        crop(size, outer, frame)
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: the id is unregistered once. Fails harmlessly when a window is
        // already gone.
        unsafe {
            let _ = DwmUnregisterThumbnail(self.id);
        }
    }
}

/// The piece of the source `base` that lands in `part` when all of it is drawn
/// in `target`.
fn cut(base: RECT, target: Frame, part: Frame) -> RECT {
    let (width, height) = (
        (base.right - base.left) as f32,
        (base.bottom - base.top) as f32,
    );
    let along = |value: f32, from: f32, length: f32, total: f32| {
        ((value - from) / length * total).round() as i32
    };
    RECT {
        left: base.left + along(part.x, target.x, target.width, width),
        top: base.top + along(part.y, target.y, target.height, height),
        right: base.left + along(part.x + part.width, target.x, target.width, width),
        bottom: base.top + along(part.y + part.height, target.y, target.height, height),
    }
}

/// `None` when the whole picture is to be shown.
fn crop(source: SIZE, outer: RECT, frame: Frame) -> Option<RECT> {
    if source.cx != outer.right - outer.left || source.cy != outer.bottom - outer.top {
        return None;
    }
    let left = frame.x.round() as i32 - outer.left;
    let top = frame.y.round() as i32 - outer.top;
    Some(RECT {
        left,
        top,
        right: left + frame.width.round() as i32,
        bottom: top + frame.height.round() as i32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_covered_part_is_left_out_of_the_source_too() {
        let base = RECT {
            left: 10,
            top: 0,
            right: 410,
            bottom: 300,
        };
        let target = Frame {
            x: 100.0,
            y: 50.0,
            width: 200.0,
            height: 150.0,
        };
        // The right half of the picture is the right half of the source.
        let part = Frame {
            x: 200.0,
            width: 100.0,
            ..target
        };
        let piece = cut(base, target, part);
        assert_eq!((piece.left, piece.right), (210, 410));
        assert_eq!((piece.top, piece.bottom), (0, 300));
    }

    #[test]
    fn invisible_borders_are_cut_off() {
        let outer = RECT {
            left: 93,
            top: 100,
            right: 507,
            bottom: 407,
        };
        let frame = Frame {
            x: 100.0,
            y: 100.0,
            width: 400.0,
            height: 300.0,
        };
        let whole = SIZE { cx: 414, cy: 307 };
        assert_eq!(
            crop(whole, outer, frame),
            Some(RECT {
                left: 7,
                top: 0,
                right: 407,
                bottom: 300
            })
        );
        assert_eq!(crop(SIZE { cx: 400, cy: 300 }, outer, frame), None);
    }
}
