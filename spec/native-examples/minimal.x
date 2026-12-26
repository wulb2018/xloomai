record Header {
    kind: U8
    flags: U16
    length: U32
    stamp: U64
}

/// 计算四个固定布局记录在首地址对齐后的最小连续长度。
pub fn entry() -> I64 {
    const size = size_of(Header)
    return mul(left: size, right: 4)
}
