//! 画圆角框和圆形按钮。GDI 画的曲线有锯齿，所以用 GDI+。

use std::{path::Path, ptr::null_mut};

use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::HANDLE,
        Graphics::{Gdi::HDC, GdiPlus::*},
    },
};

/// 进程里启动一次 GDI+。
pub fn start() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut token = 0;
    unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
}

/// 把一张位图存成 PNG。
pub fn save_png(bitmap: HANDLE, file: &Path) -> bool {
    /// GDI+ 自带的 PNG 编码器。
    const PNG: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
    let file: Vec<u16> = file.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let mut image = null_mut();
        if bitmap.is_null() || GdipCreateBitmapFromHBITMAP(bitmap, null_mut(), &mut image) != 0 {
            return false;
        }
        let done = GdipSaveImageToFile(image.cast(), file.as_ptr(), &PNG, null_mut()) == 0;
        GdipDisposeImage(image.cast());
        done
    }
}

/// `0xRRGGBB` 换成 GDI 的颜色。
pub fn gdi(rgb: u32) -> u32 {
    (rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16 & 0xff)
}

#[derive(Clone, Copy)]
pub struct Box {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub struct Canvas(*mut GpGraphics);

impl Canvas {
    pub fn new(dc: HDC) -> Self {
        let mut g = null_mut();
        unsafe {
            GdipCreateFromHDC(dc, &mut g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        }
        Self(g)
    }

    /// 圆角框。`line` 是边框的颜色和粗细。
    pub fn round(&self, b: Box, radius: f32, fill: u32, line: Option<(u32, f32)>) {
        // 边框画在线的两侧，往里收半个线宽才不会被裁掉。
        let half = line.map_or(0.0, |(_, w)| w / 2.0);
        let (x, y, w, h) = (b.x + half, b.y + half, b.w - 2.0 * half, b.h - 2.0 * half);
        let d = (radius * 2.0).min(w).min(h);
        unsafe {
            let mut path = null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            let mut brush = null_mut();
            GdipCreateSolidFill(0xff00_0000 | fill, &mut brush);
            GdipFillPath(self.0, brush.cast(), path);
            GdipDeleteBrush(brush.cast());
            if let Some((color, width)) = line {
                let mut pen = null_mut();
                GdipCreatePen1(0xff00_0000 | color, width, UnitPixel, &mut pen);
                GdipDrawPath(self.0, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    /// 实心圆，`alpha` 是不透明度。
    pub fn disc(&self, cx: f32, cy: f32, r: f32, fill: u32, alpha: u8) {
        unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill((alpha as u32) << 24 | fill, &mut brush);
            GdipFillEllipse(self.0, brush.cast(), cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeleteBrush(brush.cast());
        }
    }

    /// 圆圈。
    pub fn ring(&self, cx: f32, cy: f32, r: f32, color: u32, width: f32) {
        let r = r - width / 2.0;
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(0xff00_0000 | color, width, UnitPixel, &mut pen);
            GdipDrawEllipse(self.0, pen, cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeletePen(pen);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.0) };
    }
}
