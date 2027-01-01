//! 从已确定布局的线头部构造 ABI v4 / v5 描述符，将 COFF 目标文件链接为 .xs。
#![forbid(unsafe_code)]

#[cfg(not(target_pointer_width = "64"))]
compile_error!("x_link needs a 64-bit build host");

#[cfg(feature = "descriptor")]
mod descriptor;
mod image;
mod pe;
#[cfg(feature = "descriptor")]
pub use descriptor::{Extension, Field, Interface, Port, Row, Strand};
pub use image::{link, validate_image};

pub fn entry_symbol() -> &'static str {
    std::ffi::CStr::from_bytes_with_nul(x_abi::ENTRY_SYMBOL)
        .unwrap()
        .to_str()
        .unwrap()
}
