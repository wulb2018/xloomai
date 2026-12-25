use std.system

/// 线程归属由宿主维护，X 不持有线程或接口指针。
pub choice Apartment {
    single
    multi
}

/// 绑定的 COM 对象在本调用内的编号。
pub distinct ObjectId = I64

/// 只允许绑定清单里的类、接口与成员。参数和回答按该成员的固定模式编码。
pub interface Objects @1 resource {
    fn open(apartment: Apartment) -> Result[ObjectId, system.SystemErr] uses fire
    fn invoke(
        id: ObjectId,
        member: String,
        input: Bytes,
        timeout_ms: I64,
    ) -> Result[Bytes, system.SystemErr] uses fire
    fn close(id: ObjectId)
}

/// 对已审核的版本查询接口发出一次空参数调用。
strand Version @1 {
    need service: Objects@1

    /// 返回复制后的回答。
    tool query() -> Result[Bytes, system.SystemErr] uses fire {
        resource item = fire service.open(Apartment.single)?
            compensate none
        const answer = fire service.invoke(
            id: item,
            member: "Version",
            input: "".bytes(),
            timeout_ms: 1000,
        )
            compensate none
        service.close(item)
        return answer
    }
}
