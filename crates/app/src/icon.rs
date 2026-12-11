//! Decodes and prepares `image.png` from the repository root for both the OS
//! window/taskbar icon and an antialiased transparent emblem texture in the UI.

use egui::{ColorImage, Context, IconData, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use image::{GenericImageView, Rgba, RgbaImage};

static RAW_LOGO_PNG: &[u8] = include_bytes!("../../../image.png");

/// Crop `img` around the bright emblem with `pad_ratio` margin so the cat-piano
/// mark fills the icon cleanly instead of swimming in black padding.
fn crop_to_emblem(img: &image::DynamicImage, pad_ratio: f32) -> RgbaImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for (x, y, px) in rgba.enumerate_pixels() {
        let lum = (px[0] as u32 + px[1] as u32 + px[2] as u32) / 3;
        if lum > 40 && px[3] > 40 {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }

    if min_x >= max_x || min_y >= max_y {
        return rgba;
    }

    let content_w = max_x - min_x + 1;
    let content_h = max_y - min_y + 1;
    let side = content_w.max(content_h);
    let pad = (side as f32 * pad_ratio) as i32;
    let box_side = (side as i32 + pad * 2).max(1) as u32;

    let cx = (min_x + max_x) as i32 / 2;
    let cy = (min_y + max_y) as i32 / 2;
    let start_x = cx - (box_side as i32 / 2);
    let start_y = cy - (box_side as i32 / 2);

    let mut out = RgbaImage::from_pixel(box_side, box_side, Rgba([12, 12, 12, 255]));
    for dy in 0..box_side {
        for dx in 0..box_side {
            let sx = start_x + dx as i32;
            let sy = start_y + dy as i32;
            if sx >= 0 && sy >= 0 && (sx as u32) < w && (sy as u32) < h {
                out.put_pixel(dx, dy, *rgba.get_pixel(sx as u32, sy as u32));
            }
        }
    }
    out
}

/// Build the 64x64 RGBA OS window & taskbar icon from `image.png`.
pub fn load_window_icon() -> Option<IconData> {
    let decoded = image::load_from_memory(RAW_LOGO_PNG).ok()?;
    let cropped = crop_to_emblem(&decoded, 0.14);
    let mut resized = image::imageops::resize(&cropped, 64, 64, FilterType::Lanczos3);

    // Subtle rounded-square mask so taskbar/titlebar icon has clean silhouette
    let r = 11.0_f32;
    for (x, y, px) in resized.enumerate_pixels_mut() {
        let fx = x as f32 + 0.5;
        let fy = y as f32 + 0.5;
        let dx = if fx < r {
            r - fx
        } else if fx > 64.0 - r {
            fx - (64.0 - r)
        } else {
            0.0
        };
        let dy = if fy < r {
            r - fy
        } else if fy > 64.0 - r {
            fy - (64.0 - r)
        } else {
            0.0
        };
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > r {
            px[3] = 0;
        } else if dist > r - 1.2 {
            let cov = ((r - dist) / 1.2).clamp(0.0, 1.0);
            px[3] = (px[3] as f32 * cov) as u8;
        }
    }

    Some(IconData {
        rgba: resized.into_raw(),
        width: 64,
        height: 64,
    })
}

/// Build an antialiased transparent `TextureHandle` of the cream cat-piano emblem
/// for crisp rendering inside the DAW header bar.
pub fn load_emblem_texture(ctx: &Context) -> Option<TextureHandle> {
    let decoded = image::load_from_memory(RAW_LOGO_PNG).ok()?;
    let _ = decoded.dimensions();
    let cropped = crop_to_emblem(&decoded, 0.06);
    let mut resized = image::imageops::resize(&cropped, 96, 96, FilterType::Lanczos3);

    // Key out the pure black background using luminance as smooth antialiased alpha
    for px in resized.pixels_mut() {
        let lum = (px[0] as u16 + px[1] as u16 + px[2] as u16) / 3;
        let alpha = ((lum as i32 - 22) * 255 / 215).clamp(0, 255) as u8;
        px[0] = 244;
        px[1] = 240;
        px[2] = 232;
        px[3] = alpha;
    }

    let color_img = ColorImage::from_rgba_unmultiplied([96, 96], resized.as_raw());
    Some(ctx.load_texture("depeche_cat_emblem", color_img, TextureOptions::LINEAR))
}
