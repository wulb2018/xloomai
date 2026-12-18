// case: 所有上下文词都可以用作普通名字
// stage: syntax
// expect: ok
fn context_names(field: I64, at: I64, read: I64, write: I64) -> I64 {
    const layered = field + at
    const shared = read + write
    const len = layered + shared
    const quiet = len
    const none = quiet
    const replace = none
    const with = replace
    const retire = with
    const insert = retire
    const limit = insert
    return limit
}