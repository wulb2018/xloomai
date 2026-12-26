/// 框架在调用前检查两个非负数之和不超过 I64 上限。
pub fn accumulate(current: I64, delta: I64) -> I64 {
    return add(left: current, right: delta)
}
