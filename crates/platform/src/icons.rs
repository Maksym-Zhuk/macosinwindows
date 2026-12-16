//! Extracts icons and display names through the Windows shell and caches the
//! icons as PNG files. Every function here blocks: call it off the UI thread.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use config::AppTarget;
use image::RgbaImage;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_FileDescription;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName,
    SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONID, SHSTOCKICONINFO, SIGDN_NORMALDISPLAY,
    SIID_RECYCLER, SIID_RECYCLERFULL, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};
use windows::core::{HSTRING, Interface, PWSTR};

#[derive(Debug, thiserror::Error)]
pub enum IconError {
    #[error(transparent)]
    Windows(#[from] windows::core::Error),
    #[error(transparent)]
    Image(#[from] image::ImageError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("the shell returned an unreadable bitmap")]
    Bitmap,
}

/// Runs `work` with COM initialised on the current thread.
pub(crate) fn with_com<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: each successful initialisation is paired with `CoUninitialize`.
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = work();
    if initialized {
        // SAFETY: paired with the call above on the same thread.
        unsafe { CoUninitialize() };
    }
    result
}

/// The name the taskbar would show: an executable's description, otherwise the
/// shell's name for the item.
pub fn display_name(target: &AppTarget) -> Option<String> {
    with_com(|| {
        // SAFETY: the returned strings are read once and then freed by COM.
        unsafe {
            let item: IShellItem =
                SHCreateItemFromParsingName(&crate::parsing_name(target), None).ok()?;
            let take = |raw: PWSTR| {
                let text = raw.to_string().ok();
                windows::Win32::System::Com::CoTaskMemFree(Some(raw.0 as *const _));
                text.filter(|text| !text.trim().is_empty())
            };
            let is_exe = matches!(target, AppTarget::Path { path }
                if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")));
            let description = is_exe
                .then(|| item.cast::<IShellItem2>().ok())
                .flatten()
                .and_then(|item| item.GetString(&PKEY_FileDescription).ok())
                .and_then(take);
            description.or_else(|| {
                let name = item
                    .GetDisplayName(SIGDN_NORMALDISPLAY)
                    .ok()
                    .and_then(take)?;
                Some(name.trim_end_matches(".exe").to_owned())
            })
        }
    })
}

/// Path of a cached PNG with the target's icon, `size` pixels square.
pub fn app_icon(target: &AppTarget, size: u32) -> Result<PathBuf, IconError> {
    let mut hasher = DefaultHasher::new();
    target.hash(&mut hasher);
    size.hash(&mut hasher);
    // A program that is updated or reinstalled may come with another icon.
    if let AppTarget::Path { path } = target
        && let Ok(modified) = std::fs::metadata(path).and_then(|meta| meta.modified())
    {
        modified.hash(&mut hasher);
    }
    cached(&format!("app-{:016x}.png", hasher.finish()), || {
        with_com(|| shell_item_icon(target, size))
    })
}

/// Path of a cached PNG copy of a picture, such as a wallpaper, that fits into
/// `width` by `height` pixels.
pub fn image_preview(source: &Path, width: u32, height: u32) -> Result<PathBuf, IconError> {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    (width, height).hash(&mut hasher);
    // The wallpaper's file keeps its name when the picture changes.
    std::fs::metadata(source)?.modified()?.hash(&mut hasher);
    cached(&format!("preview-{:016x}.png", hasher.finish()), || {
        with_com(|| shell_thumbnail(source, width, height))
    })
}

/// The same copy as pixels in blue-green-red-alpha order, ready to be drawn
/// without reading a file.
pub fn image_bgra(source: &Path, width: u32, height: u32) -> Result<RgbaImage, IconError> {
    let mut image = with_com(|| shell_thumbnail(source, width, height))?;
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(image)
}

/// Path of the Recycle Bin icon for the given state.
pub fn recycle_bin_icon(empty: bool, size: u32) -> Result<PathBuf, IconError> {
    let (id, name) = if empty {
        (SIID_RECYCLER, "empty")
    } else {
        (SIID_RECYCLERFULL, "full")
    };
    cached(&format!("bin-{name}-{size}.png"), || stock_icon(id, size))
}

fn cached(
    file_name: &str,
    make: impl FnOnce() -> Result<RgbaImage, IconError>,
) -> Result<PathBuf, IconError> {
    let dir = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(r"macosinwindows\cache\icons");
    let path = dir.join(file_name);
    if !path.exists() {
        std::fs::create_dir_all(&dir)?;
        make()?.save(&path)?;
    }
    Ok(path)
}

fn shell_item_icon(target: &AppTarget, size: u32) -> Result<RgbaImage, IconError> {
    // SAFETY: the bitmap returned by `GetImage` is owned here and deleted below.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&crate::parsing_name(target), None)?;
        let factory: IShellItemImageFactory = item.cast()?;
        let side = size as i32;
        let bitmap = factory.GetImage(
            SIZE { cx: side, cy: side },
            SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        )?;
        let image = bitmap_to_image(bitmap);
        let _ = DeleteObject(bitmap.into());
        image
    }
}

fn shell_thumbnail(source: &Path, width: u32, height: u32) -> Result<RgbaImage, IconError> {
    // SAFETY: the bitmap returned by `GetImage` is owned here and deleted below.
    unsafe {
        let item: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(source.as_os_str()), None)?;
        let factory: IShellItemImageFactory = item.cast()?;
        let size = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        let bitmap = factory.GetImage(size, SIIGBF_THUMBNAILONLY)?;
        let image = bitmap_to_image(bitmap);
        let _ = DeleteObject(bitmap.into());
        image
    }
}

/// The picture of an icon that belongs to another program. The icon is left
/// alone; it is not ours to destroy.
pub(crate) fn hicon_image(icon: HICON) -> Option<RgbaImage> {
    let mut parts = ICONINFO::default();
    // SAFETY: the bitmaps the call hands over are released; a stale icon fails.
    unsafe {
        GetIconInfo(icon, &mut parts).ok()?;
        let image = if parts.hbmColor.is_invalid() {
            None
        } else {
            bitmap_to_image(parts.hbmColor).ok()
        };
        let _ = DeleteObject(parts.hbmColor.into());
        let _ = DeleteObject(parts.hbmMask.into());
        image
    }
}

fn stock_icon(id: SHSTOCKICONID, size: u32) -> Result<RgbaImage, IconError> {
    let mut info = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `cbSize` is set; the extracted icon and its bitmaps are released.
    unsafe {
        SHGetStockIconInfo(id, SHGSI_ICONLOCATION, &mut info)?;
        let mut icons = [HICON::default()];
        let count = PrivateExtractIconsW(
            &info.szPath,
            info.iIcon,
            size as i32,
            size as i32,
            Some(&mut icons),
            None,
            0,
        );
        if count == 0 || icons[0].is_invalid() {
            return Err(IconError::Bitmap);
        }
        let mut parts = ICONINFO::default();
        let result = GetIconInfo(icons[0], &mut parts)
            .map_err(IconError::from)
            .and_then(|()| bitmap_to_image(parts.hbmColor));
        let _ = DeleteObject(parts.hbmColor.into());
        let _ = DeleteObject(parts.hbmMask.into());
        let _ = DestroyIcon(icons[0]);
        result
    }
}

/// Reads a 32-bit bitmap into straight-alpha RGBA.
///
/// # Safety
/// `bitmap` must be a valid bitmap handle not selected into a device context.
unsafe fn bitmap_to_image(bitmap: HBITMAP) -> Result<RgbaImage, IconError> {
    // SAFETY: the buffer is sized for the top-down 32-bit DIB requested below.
    unsafe {
        let mut header = BITMAP::default();
        let read = GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut header).cast()),
        );
        if read == 0 || header.bmWidth <= 0 || header.bmHeight == 0 {
            return Err(IconError::Bitmap);
        }
        let (width, height) = (header.bmWidth as u32, header.bmHeight.unsigned_abs());

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            height,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        if lines == 0 {
            return Err(IconError::Bitmap);
        }
        bgra_to_rgba(&mut pixels);
        RgbaImage::from_raw(width, height, pixels).ok_or(IconError::Bitmap)
    }
}

/// Swaps to RGBA and undoes premultiplied alpha. A bitmap whose alpha channel
/// is entirely zero has no transparency information and becomes opaque.
fn bgra_to_rgba(pixels: &mut [u8]) {
    let (quads, _) = pixels.as_chunks_mut::<4>();
    let has_alpha = quads.iter().any(|pixel| pixel[3] != 0);
    // Premultiplied data never has a colour channel above its alpha.
    let premultiplied = has_alpha
        && quads
            .iter()
            .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
    for pixel in quads {
        pixel.swap(0, 2);
        if !has_alpha {
            pixel[3] = 255;
        } else if premultiplied && pixel[3] != 0 {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpremultiplies_and_swaps_channels() {
        let mut pixels = [0, 64, 128, 128];
        bgra_to_rgba(&mut pixels);
        assert_eq!(pixels, [255, 128, 0, 128]);
    }

    #[test]
    fn bitmap_without_alpha_becomes_opaque() {
        let mut pixels = [1, 2, 3, 0];
        bgra_to_rgba(&mut pixels);
        assert_eq!(pixels, [3, 2, 1, 255]);
    }

    #[test]
    fn extracts_a_real_icon() {
        let explorer = AppTarget::Path {
            path: PathBuf::from(r"C:\Windows\explorer.exe"),
        };
        let image = with_com(|| shell_item_icon(&explorer, 64)).unwrap();
        assert!(image.width() >= 64);
        assert!(image.pixels().any(|pixel| pixel[3] == 0));
        assert!(image.pixels().any(|pixel| pixel[3] == 255));
        assert!(!stock_icon(SIID_RECYCLER, 64).unwrap().is_empty());
    }
}
