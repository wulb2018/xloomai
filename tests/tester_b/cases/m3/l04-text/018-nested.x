// case: 插值写出嵌套的列表和 Option
// stage: lower
// expect: ok
fn f() {
    const xs: List[Option[String]] = [some("a"), none]
    log("\{xs}")
}
