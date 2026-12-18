// case: 函数里可以用 const、var 和 set
// stage: syntax
// expect: ok
fn f() {
    const name = "relight"
    var count: I64 = 0
    var bare = 0
    set count = count + 1
    set bare = bare + 1
}
