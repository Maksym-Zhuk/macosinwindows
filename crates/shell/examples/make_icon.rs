//! Draws the program's icon: the mark of the launcher button, white on a blue
//! rounded tile. Writes `assets/app.ico` (PNG entries from 16 to 256 pixels).
//! `cargo run -p shell --example make_icon`

use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, Rgba, RgbaImage};

const SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];
/// Samples per pixel along each axis.
const SUPERSAMPLE: u32 = 4;

/// Whether the point is inside a rounded rectangle (all in unit-square space).
fn in_rounded(
    x: f32,
    y: f32,
    (left, top, right, bottom): (f32, f32, f32, f32),
    radius: f32,
) -> bool {
    if x < left || x > right || y < top || y > bottom {
        return false;
    }
    let cx = x.clamp(left + radius, right - radius);
    let cy = y.clamp(top + radius, bottom - radius);
    (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
}

/// The colour at a point of the unit square; transparent outside the tile.
fn shade(x: f32, y: f32) -> [f32; 4] {
    if !in_rounded(x, y, (0.04, 0.04, 0.96, 0.96), 0.22) {
        return [0.0; 4];
    }
    // A light gradient from the upper left to the lower right.
    let t = ((x + y) / 2.0).clamp(0.0, 1.0);
    let (from, to) = ([0.20, 0.55, 0.95], [0.04, 0.33, 0.76]);
    let mut rgb = [0.0; 3];
    for i in 0..3 {
        rgb[i] = from[i] + (to[i] - from[i]) * t;
    }
    // The mark: three tiles and a dot, like the launcher button.
    let (start, tile, gap) = (0.27, 0.205, 0.06);
    let second = start + tile + gap;
    let corner = 0.045;
    let on_tile =
        |left: f32, top: f32| in_rounded(x, y, (left, top, left + tile, top + tile), corner);
    let dot = {
        let (cx, cy) = (second + tile / 2.0, start + tile / 2.0);
        (x - cx).powi(2) + (y - cy).powi(2) <= (tile / 2.0).powi(2)
    };
    if on_tile(start, start) || dot || on_tile(start, second) || on_tile(second, second) {
        rgb = [1.0, 1.0, 1.0];
    }
    [rgb[0], rgb[1], rgb[2], 1.0]
}

fn render(size: u32) -> RgbaImage {
    let mut image = RgbaImage::new(size, size);
    let samples = (SUPERSAMPLE * SUPERSAMPLE) as f32;
    for py in 0..size {
        for px in 0..size {
            let mut sum = [0.0f32; 4];
            for sy in 0..SUPERSAMPLE {
                for sx in 0..SUPERSAMPLE {
                    let x = (px as f32 + (sx as f32 + 0.5) / SUPERSAMPLE as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SUPERSAMPLE as f32) / size as f32;
                    let [r, g, b, a] = shade(x, y);
                    // Colours are summed premultiplied.
                    sum[0] += r * a;
                    sum[1] += g * a;
                    sum[2] += b * a;
                    sum[3] += a;
                }
            }
            let alpha = sum[3] / samples;
            let channel = |value: f32| {
                if sum[3] == 0.0 {
                    0
                } else {
                    (value / sum[3] * 255.0).round() as u8
                }
            };
            image.put_pixel(
                px,
                py,
                Rgba([
                    channel(sum[0]),
                    channel(sum[1]),
                    channel(sum[2]),
                    (alpha * 255.0).round() as u8,
                ]),
            );
        }
    }
    image
}

fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("PNG encoding cannot fail in memory");
    bytes
}

fn main() -> std::io::Result<()> {
    let pictures: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&size| (size, png(&render(size))))
        .collect();
    let mut file = Vec::new();
    // ICONDIR: reserved, type 1 (icon), count.
    file.extend([0, 0, 1, 0]);
    file.extend((pictures.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pictures.len() as u32;
    for (size, data) in &pictures {
        // 256 is written as 0.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        file.extend([side, side, 0, 0]);
        file.extend(1u16.to_le_bytes()); // planes
        file.extend(32u16.to_le_bytes()); // bits per pixel
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &pictures {
        file.extend(data);
    }
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/app.ico");
    std::fs::create_dir_all(target.parent().expect("has a parent"))?;
    std::fs::write(&target, file)?;
    // A large preview to look at.
    render(256)
        .save(target.with_extension("png"))
        .map_err(std::io::Error::other)?;
    println!("wrote {}", target.display());
    Ok(())
}
