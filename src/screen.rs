//! Screenshot through GDI, scaled down to a width the model sees without further scaling.
use std::io::Cursor;

use image::{DynamicImage, ImageFormat, RgbImage, imageops::FilterType};
use windows::Win32::{Foundation::RECT, Graphics::Gdi::*};

use crate::uia::{Frame, Res, fail};

fn grab(rect: RECT) -> Res<RgbImage> {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w <= 0 || h <= 0 {
        return fail("The window has zero size, there is nothing to capture");
    }
    let mut bgra = vec![0u8; w as usize * h as usize * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let (copied, lines) = unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap.into());
        let copied = BitBlt(dc, 0, 0, w, h, Some(screen), rect.left, rect.top, SRCCOPY);
        SelectObject(dc, old);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        (copied, lines)
    };
    copied?;
    if lines != h {
        return fail("Could not read the screenshot");
    }
    let rgb = bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    Ok(RgbImage::from_raw(w as u32, h as u32, rgb).expect("the buffer size follows from w and h"))
}

/// Almost only black pixels; 1% margin, because a strip of another window can show at a maximized window's edge.
fn is_black(img: &RgbImage) -> bool {
    let luma = |p: &image::Rgb<u8>| (u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000;
    let dark = img.pixels().filter(|p| luma(p) <= 2).count();
    dark * 100 >= img.pixels().len() * 99
}

/// The PNG and whether the screenshot is black.
pub fn png(frame: &Frame) -> Res<(Vec<u8>, bool)> {
    let mut img = grab(frame.rect)?;
    if frame.scale > 1.0 {
        let size = |v: u32| (f64::from(v) / frame.scale).round_ties_even() as u32;
        img = image::imageops::resize(&img, size(img.width()), size(img.height()), FilterType::CatmullRom);
    }
    let black = is_black(&img);
    let mut buf = Cursor::new(Vec::new());
    match DynamicImage::from(img).write_to(&mut buf, ImageFormat::Png) {
        Ok(()) => Ok((buf.into_inner(), black)),
        Err(e) => fail(format!("Could not write the PNG: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_is_detected_but_dark_theme_is_not() {
        let mut img = RgbImage::new(400, 300);
        assert!(is_black(&img));
        (0..300).for_each(|y| img.put_pixel(399, y, image::Rgb([60; 3])));
        assert!(is_black(&img));
        assert!(!is_black(&RgbImage::from_pixel(400, 300, image::Rgb([24; 3]))));
    }
}
