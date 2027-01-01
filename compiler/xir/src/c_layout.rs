//! OS2 第一批 C11 布局。只按目标计算，不使用编译器所在机器的 size_of 或 align_of。
//! 数据布局不能决定调用约定，也不能用来把线中的值直接转成指针。

use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    WindowsX64,
    LinuxX64,
}

impl FromStr for Target {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "x86_64-pc-windows-msvc" => Ok(Self::WindowsX64),
            "x86_64-unknown-linux-gnu" => Ok(Self::LinuxX64),
            _ => Err(format!("unsupported C target {s}")),
        }
    }
}

impl Target {
    pub fn triple(self) -> &'static str {
        match self {
            Self::WindowsX64 => "x86_64-pc-windows-msvc",
            Self::LinuxX64 => "x86_64-unknown-linux-gnu",
        }
    }

    /// 只支持默认对齐的定宽数字与指定的 C 标量。返回可保留其值域的 X 类型。
    pub fn scalar(self, name: &str) -> Option<(Layout, &'static str)> {
        let (bytes, x) = match name {
            "int8_t" | "signed char" => (1, "I8"),
            "uint8_t" | "unsigned char" => (1, "U8"),
            "int16_t" | "short" => (2, "I16"),
            "uint16_t" | "unsigned short" => (2, "U16"),
            "int32_t" | "int" => (4, "I32"),
            "uint32_t" | "unsigned int" => (4, "U32"),
            "long" if self == Self::WindowsX64 => (4, "I32"),
            "unsigned long" if self == Self::WindowsX64 => (4, "U32"),
            "int64_t" | "long" | "long long" | "ptrdiff_t" | "intptr_t" => (8, "I64"),
            "uint64_t" | "unsigned long" | "unsigned long long" | "size_t" | "uintptr_t" => (8, "U64"),
            "float" => (4, "F32"),
            "double" => (8, "F64"),
            _ => return None,
        };
        Some((
            Layout {
                size: bytes,
                align: bytes,
            },
            x,
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
}

const TOO_LARGE: &str = "the C object is too large; its size must fit in a signed 64-bit integer";

impl Layout {
    fn validate(self) -> Result<(), &'static str> {
        if self.size == 0 || !self.align.is_power_of_two() || self.align > 8 || !self.size.is_multiple_of(self.align) {
            return Err("not a supported C type layout");
        }
        Ok(())
    }

    /// 元素大小已经包含尾部填充。数组本身沿用元素的对齐。
    pub fn array(self, count: u64) -> Result<Self, &'static str> {
        self.validate()?;
        if count == 0 {
            return Err("the length of a fixed array must be greater than zero");
        }
        let size = self
            .size
            .checked_mul(count)
            .filter(|&v| v <= i64::MAX as u64)
            .ok_or(TOO_LARGE)?;
        Ok(Self { size, ..self })
    }
}

fn padded(n: u64, align: u64) -> Result<u64, &'static str> {
    let mask = align - 1;
    n.checked_add(mask)
        .map(|x| x & !mask)
        .filter(|&x| x <= i64::MAX as u64)
        .ok_or(TOO_LARGE)
}

/// 字段偏移相对直接包含它的结构体，按声明顺序返回。
pub fn record(fields: &[Layout]) -> Result<(Layout, Vec<u64>), &'static str> {
    let mut size = 0;
    let mut align = 1;
    if fields.is_empty() {
        return Err("a C struct needs at least one field");
    }
    let mut offsets = Vec::with_capacity(fields.len());
    for &field in fields {
        field.validate()?;
        align = align.max(field.align);
        let start = padded(size, field.align)?;
        offsets.push(start);
        size = start
            .checked_add(field.size)
            .filter(|&v| v <= i64::MAX as u64)
            .ok_or(TOO_LARGE)?;
    }
    Ok((
        Layout {
            size: padded(size, align)?,
            align,
        },
        offsets,
    ))
}
