// case: 插值写出错误并集里的实际类型
// stage: lower
// expect: ok
choice ReadErr {
    missing
}

choice ParseErr {
    bad(n: I64)
}

fn load() -> Result[I64, ReadErr | ParseErr] {
    return err(ParseErr.bad(n: 3))
}

fn f() {
    const n = load() else |e| {
        log("\{e}")
        return
    }
    log("\{n}")
}
