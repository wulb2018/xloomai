// case: 几种错误的问号汇入并集
// stage: lower
// expect: ok
choice ReadErr {
    missing
}

choice ParseErr {
    bad
}

fn read() -> Result[I64, ReadErr] {
    return err(ReadErr.missing)
}

fn parse(n: I64) -> Result[I64, ParseErr] {
    if n < 0 {
        return err(ParseErr.bad)
    }
    return ok(n)
}

fn f() -> Result[I64, ReadErr | ParseErr] {
    const a = read()?
    const b = parse(n: a)?
    return ok(b)
}
