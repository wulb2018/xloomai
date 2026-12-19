// case: 错误部分的每种选择都要写到
// stage: types
// expect: error X0310 @ 13
choice ReadErr {
    not_found
}

choice ParseErr {
    bad_line
}

fn f(r: Result[I64, ReadErr | ParseErr]) -> I64 {
    match r {
        ok(n) => {
            return n
        }
        err(not_found) => {
            return 0
        }
    }
}
