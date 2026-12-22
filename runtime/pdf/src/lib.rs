//! 看 PDF，给 IDE 的智能体用。用 Windows 自带的组件，别的系统上能编译，用的时候报错。
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "other.rs")]
mod system;

use std::path::Path;

/// 有几页。
pub fn pages(file: &Path) -> Result<u32, String> {
    system::pages(file)
}

/// 每一页的文字，一页一项。空白页、扫描的图片是空的，要用 [`draw`] 画出来看。
/// 不分行，表格的每一格用空格隔开。
pub fn text(file: &Path) -> Result<Vec<String>, String> {
    system::text(file)
}

/// 把一页画成 PNG。页数从 1 开始，`width` 是宽多少像素，高按这一页的比例。
/// 宽和高最多 8000，超过时一起缩小。
pub fn draw(file: &Path, page: u32, width: u32) -> Result<Vec<u8>, String> {
    system::draw(file, page, width)
}
