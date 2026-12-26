/// 从启动器取得的分配器申请缓冲，返回前释放。
pub fn entry() -> I64 {
    const chunk = allocate(allocator: caller_heap, bytes: 64, align: 16)
    const output = borrow_mut(chunk)
    store(slice: output, offset: 56, value: 42)
    release(output)
    const input = borrow(chunk)
    return load(slice: input, offset: 56)
}
