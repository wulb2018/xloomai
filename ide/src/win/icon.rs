//! 给应用的 exe 画一个图标：圆角的色块，中间是名字的第一个字。

use std::{path::Path, ptr::null_mut};

use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::*,
    System::LibraryLoader::{BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW},
};

use super::wide;

const SIZES: [i32; 7] = [16, 24, 32, 48, 64, 128, 256];
/// 配白字都看得清的几种颜色。
const COLORS: [u32; 8] =
    [0x2f6fde, 0x0f8a6d, 0xc2571a, 0x8a4fd0, 0xc23b5e, 0x1f7fa8, 0x5c7a1f, 0x9a5b2c];
const RT_ICON: usize = 3;
const RT_GROUP_ICON: usize = 14;

/// 换掉 exe 里的图标。要在附上应用以前做，改资源会丢掉尾部的东西。
pub fn set(exe: &Path, title: &str) -> Result<(), String> {
    let first: String = title.chars().take(1).collect::<String>().to_uppercase();
    let color = COLORS[title.chars().map(|c| c as usize).sum::<usize>() % COLORS.len()];
    let path = wide(&exe.to_string_lossy());
    unsafe {
        let update = BeginUpdateResourceW(path.as_ptr(), 0);
        if update.is_null() {
            return Err("改不了应用的图标".into());
        }
        let put = |kind: usize, id: usize, data: &[u8]| {
            UpdateResourceW(update, kind as _, id as _, 0, data.as_ptr().cast(), data.len() as u32)
        };
        let mut group = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
        let mut good = true;
        for (i, size) in SIZES.into_iter().enumerate() {
            let image = draw(size, color, &first);
            let side = if size == 256 { 0 } else { size as u8 };
            group.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
            group.extend_from_slice(&(image.len() as u32).to_le_bytes());
            group.extend_from_slice(&(i as u16 + 1).to_le_bytes());
            good &= put(RT_ICON, i + 1, &image) != 0;
        }
        good &= put(RT_GROUP_ICON, 1, &group) != 0;
        if EndUpdateResourceW(update, !good as i32) == 0 || !good {
            return Err("改不了应用的图标".into());
        }
    }
    Ok(())
}

/// 一个大小的图标：位图的头、从下往上的像素、全空的遮罩。
unsafe fn draw(size: i32, color: u32, text: &str) -> Vec<u8> {
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: size,
        biHeight: size,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let dc = CreateCompatibleDC(null_mut());
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let old = SelectObject(dc, bitmap);
    let mut r = RECT { left: 0, top: 0, right: size, bottom: size };
    let brush = CreateSolidBrush(super::draw::gdi(color));
    FillRect(dc, &r, brush);
    DeleteObject(brush);
    let face = wide("Microsoft YaHei UI");
    let font = CreateFontW(-size * 6 / 10, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr());
    let old_font = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, 0xffffff);
    let text = wide(text);
    DrawTextW(dc, text.as_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    GdiFlush();
    let count = (size * size) as usize;
    let mut pixels = std::slice::from_raw_parts(bits.cast::<u8>(), count * 4).to_vec();
    SelectObject(dc, old_font);
    SelectObject(dc, old);
    DeleteObject(font);
    DeleteObject(bitmap);
    DeleteDC(dc);
    for i in 0..count {
        let (x, y) = ((i as i32 % size) as f32, (i as i32 / size) as f32);
        pixels[i * 4 + 3] = cover(x, y, size as f32);
    }
    info.bmiHeader.biHeight = size * 2;
    let head = std::slice::from_raw_parts((&raw const info.bmiHeader).cast::<u8>(), 40);
    let mask = ((size + 31) / 32 * 4 * size) as usize;
    [head, &pixels, &vec![0; mask]].concat()
}

/// 圆角方块盖住这个像素多少。
fn cover(x: f32, y: f32, size: f32) -> u8 {
    let radius = size * 0.22;
    let mut hit = 0;
    for i in 0..16 {
        let (px, py) = (x + (i % 4) as f32 / 4.0 + 0.125, y + (i / 4) as f32 / 4.0 + 0.125);
        let dx = (radius - px).max(px - (size - radius)).max(0.0);
        let dy = (radius - py).max(py - (size - radius)).max(0.0);
        hit += (dx * dx + dy * dy <= radius * radius) as i32;
    }
    (hit * 255 / 16) as u8
}
