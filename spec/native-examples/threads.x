record Packet {
    kind: U8
    size: CLong
    total: I64
}

fn double(value: I64) -> I64 {
    const local = tls_new(value)
    const n = tls_load(local)
    const lanes = splat(n)
    const both = vector_add(left: lanes, right: lanes)
    return lane(vector: both, index: 0)
}

fn increment(value: I64, counter: SharedAtomic) -> I64 {
    return atomic_add(cell: counter, value: value, order: acq_rel)
}

/// 线程只取得复制的数字，结果为两倍加一，按 64 位回绕。
pub fn measure(seed: I64) -> I64 {
    const raw = allocate(allocator: system_heap, bytes: 64, align: 16)
    const data = transfer(raw)
    const cell = borrow_mut(data)
    store(slice: cell, offset: 0, value: seed)
    release(cell)
    const slice = borrow(data)
    const value = load(slice: slice, offset: 0)
    release(slice)
    const worker = spawn(task: double, value: value)
    const answer = join(worker)
    const counter = atomic_new(0)
    atomic_store(cell: counter, value: answer, order: release_order)
    const pending = spawn_shared(task: increment, value: 1, shared: counter)
    const previous = join(pending)
    const result = atomic_load(cell: counter, order: acquire)
    const boxlock = mutex_new(result)
    const guard = lock(boxlock)
    const output = locked_load(guard)
    unlock(guard)
    machine(pause)
    return output
}

/// 独立入口返回目标结构的大小。
pub fn entry() -> I64 {
    return size_of(Packet)
}
