//! 还不支持的系统。
use std::path::Path;

fn unsupported<T>() -> Result<T, String> {
    Err("这个系统上还不能看 PDF".into())
}
pub fn pages(_file: &Path) -> Result<u32, String> {
    unsupported()
}
pub fn text(_file: &Path) -> Result<Vec<String>, String> {
    unsupported()
}
pub fn draw(_file: &Path, _page: u32, _width: u32) -> Result<Vec<u8>, String> {
    unsupported()
}
