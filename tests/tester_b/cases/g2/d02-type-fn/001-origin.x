// case: 类型上的函数写在文件顶层
// stage: syntax
// expect: ok
fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}
